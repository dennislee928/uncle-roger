//! Node storage. Patient data is encrypted with keys the node only holds during
//! a session; contact details are sealed to a separate escrow key. Keys are
//! files (a software key store), so a fully compromised node can forge unseals.

use crate::{
    cbt::Profile,
    policy::{self, Policy, Signed},
};
use anyhow::{bail, Context};
use crypto_box::{PublicKey, SecretKey};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use rand::{rngs::OsRng, RngCore};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use uncle_contracts::{
    admin::Alert,
    app::staff_digest,
    pake::{self, opaque_ke::ServerSetup, Suite},
};
use zeroize::Zeroizing;

/// Failed or abandoned logins before a code is locked.
pub const MAX_ATTEMPTS: u32 = 5;
pub const LOCK_SECS: u64 = 900;

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub fn random_id() -> String {
    let mut b = [0u8; 8];
    OsRng.fill_bytes(&mut b);
    hex::encode(b)
}

/// Ids become file names, so nothing but our own hex format is accepted.
pub fn valid_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn write_private(path: &Path, data: &[u8]) -> anyhow::Result<()> {
    let tmp = path.with_extension(format!("tmp-{}", random_id()));
    let mut o = fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(&tmp)?.write_all(data)?;
    fs::rename(tmp, path)?;
    Ok(())
}

#[derive(Serialize, Deserialize)]
pub struct Account {
    pub password_file: Vec<u8>,
    pub wrapped_key: Vec<u8>,
    pub contract_version: String,
    pub sealed_contact: Vec<u8>,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default)]
    pub locked_until: u64,
    /// Deactivated, but kept because crisis records still refer to it.
    #[serde(default)]
    pub retired: bool,
    /// Shown to the patient at the next login.
    #[serde(default)]
    pub notices: Vec<String>,
}

/// Suspected risk that got no answer; a staff member decides.
#[derive(Debug, Serialize, Deserialize)]
pub struct Review {
    pub id: String,
    pub patient_code: String,
    pub occurred_at: String,
    sealed_summary: Vec<u8>,
}

/// Matches `contracts/schemas/crisis_event.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    #[serde(rename = "type")]
    pub kind: String,
    pub event_id: String,
    pub node_id: String,
    pub patient_code: String,
    pub occurred_at: String,
    /// Encrypted with the node's crisis key, hex.
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gateway_signature: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub staff_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub staff_signature: Option<String>,
}

impl Event {
    fn digest(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        for f in [
            &self.kind,
            &self.event_id,
            &self.node_id,
            &self.patient_code,
            &self.occurred_at,
            &self.summary,
        ] {
            h.update((f.len() as u64).to_be_bytes());
            h.update(f.as_bytes());
        }
        h.finalize().into()
    }
}

#[derive(Serialize, Deserialize)]
struct Grant {
    expires: u64,
    sealed: Vec<u8>,
}

pub struct Vault {
    dir: PathBuf,
    pub node_id: String,
    pub identity: SigningKey,
    gateway: SigningKey,
    escrow: SecretKey,
    crisis_key: Zeroizing<[u8; 32]>,
    pub opaque: ServerSetup<Suite>,
    /// Serialises read-modify-write of accounts and the audit chain.
    lock: Mutex<()>,
}

fn key32(path: &Path) -> anyhow::Result<Zeroizing<[u8; 32]>> {
    let mut k = Zeroizing::new([0u8; 32]);
    let data = Zeroizing::new(fs::read(path)?);
    anyhow::ensure!(data.len() == 32, "bad key file");
    k.copy_from_slice(&data);
    Ok(k)
}

impl Vault {
    /// Create a new data directory and return the node's public identity key.
    pub fn init(dir: &Path, node_id: &str) -> anyhow::Result<String> {
        anyhow::ensure!(uncle_contracts::valid_node_id(node_id), "invalid node id");
        anyhow::ensure!(!dir.join("node-id").exists(), "already initialised");
        for d in ["patients", "profiles", "grants", "reviews", "events"] {
            fs::create_dir_all(dir.join(d))?;
        }
        for name in ["identity.key", "gateway.key", "escrow.key", "crisis.key"] {
            let mut k = Zeroizing::new([0u8; 32]);
            OsRng.fill_bytes(k.as_mut());
            write_private(&dir.join(name), k.as_ref())?;
        }
        let setup = ServerSetup::<Suite>::new(&mut OsRng);
        write_private(&dir.join("opaque.setup"), &setup.serialize())?;
        write_private(&dir.join("node-id"), node_id.as_bytes())?;
        Ok(hex::encode(
            Self::open(dir)?.identity.verifying_key().to_bytes(),
        ))
    }

    pub fn open(dir: &Path) -> anyhow::Result<Self> {
        let signing = |n: &str| anyhow::Ok(SigningKey::from_bytes(&*key32(&dir.join(n))?));
        let setup = Zeroizing::new(fs::read(dir.join("opaque.setup"))?);
        Ok(Self {
            node_id: fs::read_to_string(dir.join("node-id"))?,
            identity: signing("identity.key")?,
            gateway: signing("gateway.key")?,
            escrow: SecretKey::from(*key32(&dir.join("escrow.key"))?),
            crisis_key: key32(&dir.join("crisis.key"))?,
            opaque: ServerSetup::<Suite>::deserialize(&setup)
                .map_err(|_| anyhow::anyhow!("bad opaque setup"))?,
            lock: Mutex::new(()),
            dir: dir.to_owned(),
        })
    }

    pub fn escrow_public(&self) -> [u8; 32] {
        *self.escrow.public_key().as_bytes()
    }

    fn file(&self, sub: &str, id: &str, ext: &str) -> anyhow::Result<PathBuf> {
        anyhow::ensure!(valid_id(id), "invalid id");
        Ok(self.dir.join(sub).join(format!("{id}.{ext}")))
    }

    fn read_json<T: DeserializeOwned>(path: &Path) -> anyhow::Result<T> {
        Ok(serde_json::from_slice(&fs::read(path)?)?)
    }

    fn write_json<T: Serialize>(path: &Path, value: &T) -> anyhow::Result<()> {
        write_private(path, &serde_json::to_vec(value)?)
    }

    pub fn create_account(&self, code: &str, account: &Account) -> anyhow::Result<()> {
        let path = self.file("patients", code, "json")?;
        let _g = self.lock.lock().expect("lock");
        anyhow::ensure!(!path.exists(), "code already registered");
        Self::write_json(&path, account)
    }

    pub fn account(&self, code: &str) -> Option<Account> {
        Self::read_json(&self.file("patients", code, "json").ok()?).ok()
    }

    pub fn update_account(&self, code: &str, f: impl FnOnce(&mut Account)) -> anyhow::Result<()> {
        let path = self.file("patients", code, "json")?;
        let _g = self.lock.lock().expect("lock");
        let mut a: Account = Self::read_json(&path)?;
        f(&mut a);
        Self::write_json(&path, &a)
    }

    /// Count an attempt before answering: a client can test a guess from the
    /// server's reply alone. `None` means locked or unknown.
    pub fn begin_login(&self, code: &str) -> Option<Account> {
        let path = self.file("patients", code, "json").ok()?;
        let _g = self.lock.lock().expect("lock");
        let mut a: Account = Self::read_json(&path).ok()?;
        if a.retired || now() < a.locked_until {
            return None;
        }
        a.attempts += 1;
        if a.attempts > MAX_ATTEMPTS {
            a.attempts = 0;
            a.locked_until = now() + LOCK_SECS;
        }
        let locked = now() < a.locked_until;
        Self::write_json(&path, &a).ok()?;
        (!locked).then_some(a)
    }

    pub fn save_profile(&self, code: &str, key: &[u8; 32], p: &Profile) -> anyhow::Result<()> {
        let plain = Zeroizing::new(serde_json::to_vec(p)?);
        write_private(
            &self.file("profiles", code, "bin")?,
            &pake::seal(key, code.as_bytes(), &plain),
        )
    }

    pub fn load_profile(&self, code: &str, key: &[u8; 32]) -> anyhow::Result<Profile> {
        let path = self.file("profiles", code, "bin")?;
        if !path.exists() {
            return Ok(Profile::default());
        }
        let plain = pake::open(key, code.as_bytes(), &fs::read(path)?).context("wrong file key")?;
        Ok(serde_json::from_slice(&plain)?)
    }

    fn has_crisis_record(&self, code: &str) -> anyhow::Result<bool> {
        Ok(self.events()?.iter().any(|e| e.patient_code == code)
            || self
                .list_dir::<Review>("reviews")?
                .iter()
                .any(|r| r.patient_code == code))
    }

    /// Remove the profile and grants, and the account too unless a crisis
    /// record needs it: then only the sealed contact is left, with no login.
    pub fn delete_patient(&self, code: &str) -> anyhow::Result<()> {
        let account = self.file("patients", code, "json")?;
        if self.has_crisis_record(code)? {
            self.update_account(code, |a| {
                a.retired = true;
                a.password_file.clear();
                a.wrapped_key.clear();
            })?;
        } else {
            fs::remove_file(account)?;
        }
        let _g = self.lock.lock().expect("lock");
        let profile = self.file("profiles", code, "bin")?;
        if profile.exists() {
            fs::remove_file(profile)?;
        }
        for entry in fs::read_dir(self.dir.join("grants"))? {
            let p = entry?.path();
            if p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(code))
            {
                fs::remove_file(p)?;
            }
        }
        Ok(())
    }

    // ---- public-key registries -------------------------------------------

    fn registry(&self, name: &str) -> BTreeMap<String, String> {
        Self::read_json(&self.dir.join(name)).unwrap_or_default()
    }

    /// `kind` is `staff`, `management` (ed25519) or `doctors` (X25519).
    pub fn register_key(&self, kind: &str, id: &str, public_hex: &str) -> anyhow::Result<()> {
        anyhow::ensure!(
            matches!(kind, "staff" | "doctors" | "management")
                && uncle_contracts::valid_node_id(id),
            "invalid id"
        );
        hex::decode_to_slice(public_hex, &mut [0u8; 32])?;
        let name = format!("{kind}.json");
        let mut r = self.registry(&name);
        r.insert(id.into(), public_hex.into());
        Self::write_json(&self.dir.join(name), &r)
    }

    fn public_key(&self, kind: &str, id: &str) -> anyhow::Result<[u8; 32]> {
        let mut k = [0u8; 32];
        let r = self.registry(&format!("{kind}.json"));
        hex::decode_to_slice(r.get(id).context("unknown id")?, &mut k)?;
        Ok(k)
    }

    // ---- doctor grants ----------------------------------------------------

    fn grant_path(&self, code: &str, doctor: &str) -> anyhow::Result<PathBuf> {
        anyhow::ensure!(
            valid_id(code) && uncle_contracts::valid_node_id(doctor),
            "invalid id"
        );
        Ok(self
            .dir
            .join("grants")
            .join(format!("{code}.{doctor}.json")))
    }

    pub fn grant(
        &self,
        code: &str,
        doctor: &str,
        days: u16,
        snapshot: &[u8],
    ) -> anyhow::Result<()> {
        anyhow::ensure!((1..=90).contains(&days), "days must be 1-90");
        let pk = PublicKey::from(self.public_key("doctors", doctor)?);
        let sealed = pk
            .seal(&mut OsRng, snapshot)
            .map_err(|_| anyhow::anyhow!("seal"))?;
        let grant = Grant {
            expires: now() + u64::from(days) * 86_400,
            sealed,
        };
        Self::write_json(&self.grant_path(code, doctor)?, &grant)?;
        self.audit("grant", &format!("{code} {doctor}"))
    }

    pub fn revoke(&self, code: &str, doctor: &str) -> anyhow::Result<()> {
        let path = self.grant_path(code, doctor)?;
        if path.exists() {
            fs::remove_file(path)?;
        }
        self.audit("revoke", &format!("{code} {doctor}"))
    }

    pub fn doctor_read(&self, code: &str, doctor: &str, key: &[u8; 32]) -> anyhow::Result<Vec<u8>> {
        let path = self.grant_path(code, doctor)?;
        let grant: Grant = Self::read_json(&path).context("no grant")?;
        if now() >= grant.expires {
            fs::remove_file(path)?;
            bail!("grant expired");
        }
        let plain = SecretKey::from(*key)
            .unseal(&grant.sealed)
            .map_err(|_| anyhow::anyhow!("not the authorised doctor"))?;
        self.audit("doctor_read", &format!("{code} {doctor}"))?;
        Ok(plain)
    }

    // ---- crisis -----------------------------------------------------------

    fn seal_summary(&self, id: &str, summary: &str) -> Vec<u8> {
        pake::seal(&self.crisis_key, id.as_bytes(), summary.as_bytes())
    }

    pub fn summary(&self, id: &str, sealed: &[u8]) -> anyhow::Result<String> {
        let plain = pake::open(&self.crisis_key, id.as_bytes(), sealed).context("summary")?;
        Ok(String::from_utf8(plain.to_vec())?)
    }

    fn event(&self, kind: &str, code: &str, summary: &str) -> Event {
        let event_id = random_id();
        Event {
            kind: kind.into(),
            summary: hex::encode(self.seal_summary(&event_id, summary)),
            event_id,
            node_id: self.node_id.clone(),
            patient_code: code.into(),
            occurred_at: now().to_string(),
            gateway_signature: None,
            staff_reason: None,
            staff_signature: None,
        }
    }

    fn store_event(&self, e: &Event) -> anyhow::Result<()> {
        Self::write_json(&self.file("events", &e.event_id, "json")?, e)?;
        self.audit(&e.kind, &format!("{} {}", e.event_id, e.patient_code))?;
        self.alert(&e.kind, &e.event_id)?;
        Ok(())
    }

    /// Clear risk: a signed event, raised at once.
    pub fn raise_confirmed(&self, code: &str, summary: &str) -> anyhow::Result<String> {
        let mut e = self.event("risk_confirmed", code, summary);
        e.gateway_signature = Some(hex::encode(self.gateway.sign(&e.digest()).to_bytes()));
        self.store_event(&e)?;
        Ok(e.event_id)
    }

    pub fn open_review(&self, code: &str, summary: &str) -> anyhow::Result<String> {
        let id = random_id();
        let review = Review {
            sealed_summary: self.seal_summary(&id, summary),
            id: id.clone(),
            patient_code: code.into(),
            occurred_at: now().to_string(),
        };
        Self::write_json(&self.file("reviews", &id, "json")?, &review)?;
        self.audit("review_opened", &format!("{id} {code}"))?;
        self.alert("review", &id)?;
        Ok(id)
    }

    fn list_dir<T: DeserializeOwned>(&self, sub: &str) -> anyhow::Result<Vec<T>> {
        fs::read_dir(self.dir.join(sub))?
            .map(|e| Self::read_json(&e?.path()))
            .collect()
    }

    pub fn reviews(&self) -> anyhow::Result<Vec<(Review, String)>> {
        self.list_dir::<Review>("reviews")?
            .into_iter()
            .map(|r| {
                let s = self.summary(&r.id, &r.sealed_summary)?;
                Ok((r, s))
            })
            .collect()
    }

    pub fn events(&self) -> anyhow::Result<Vec<Event>> {
        self.list_dir("events")
    }

    pub(crate) fn check_staff(
        &self,
        staff: &str,
        digest: &[u8; 32],
        signature: &[u8],
    ) -> anyhow::Result<()> {
        let key = VerifyingKey::from_bytes(&self.public_key("staff", staff)?)?;
        key.verify(digest, &Signature::from_slice(signature)?)
            .context("staff authentication failed")
    }

    /// Turn an unanswered review into a `risk_unresponsive` event.
    pub fn escalate(
        &self,
        review_id: &str,
        staff: &str,
        reason: &str,
        signature: &[u8],
    ) -> anyhow::Result<String> {
        anyhow::ensure!(!reason.trim().is_empty(), "a reason is required");
        let digest = staff_digest("escalate", review_id, staff, reason);
        self.check_staff(staff, &digest, signature)?;
        let path = self.file("reviews", review_id, "json")?;
        let review: Review = Self::read_json(&path).context("no such review")?;
        let summary = self.summary(&review.id, &review.sealed_summary)?;
        let mut e = self.event("risk_unresponsive", &review.patient_code, &summary);
        e.event_id = review.id.clone();
        e.summary = hex::encode(self.seal_summary(&e.event_id, &summary));
        e.staff_reason = Some(reason.into());
        e.staff_signature = Some(format!("{staff}:{}", hex::encode(signature)));
        self.store_event(&e)?;
        fs::remove_file(path)?;
        Ok(e.event_id)
    }

    fn check_event(&self, e: &Event) -> anyhow::Result<()> {
        match (e.kind.as_str(), &e.gateway_signature, &e.staff_signature) {
            ("risk_confirmed", Some(sig), None) => self
                .gateway
                .verifying_key()
                .verify(&e.digest(), &Signature::from_slice(&hex::decode(sig)?)?)
                .context("bad gateway signature"),
            ("risk_unresponsive", None, Some(sig)) => {
                let (staff, sig) = sig.split_once(':').context("bad staff signature")?;
                let reason = e.staff_reason.as_deref().context("missing reason")?;
                let digest = staff_digest("escalate", &e.event_id, staff, reason);
                self.check_staff(staff, &digest, &hex::decode(sig)?)
            }
            _ => bail!("event carries the wrong evidence"),
        }
    }

    /// Contact details only, for a valid event and an authenticated staff
    /// member. Every release is audited and the patient is told.
    pub fn unseal(
        &self,
        event_id: &str,
        staff: &str,
        reason: &str,
        signature: &[u8],
    ) -> anyhow::Result<String> {
        anyhow::ensure!(!reason.trim().is_empty(), "a reason is required");
        let digest = staff_digest("unseal", event_id, staff, reason);
        self.check_staff(staff, &digest, signature)?;
        let e: Event =
            Self::read_json(&self.file("events", event_id, "json")?).context("no such event")?;
        anyhow::ensure!(e.event_id == event_id, "event id mismatch");
        self.check_event(&e)?;
        let account = self.account(&e.patient_code).context("no such patient")?;
        let contact = self
            .escrow
            .unseal(&account.sealed_contact)
            .map_err(|_| anyhow::anyhow!("cannot unseal"))?;
        // Audit first: no release without a record.
        self.audit("unseal", &format!("{event_id} {} {staff}", e.patient_code))?;
        self.update_account(&e.patient_code, |a| {
            a.notices.push(format!(
                "值班人員 {staff} 於 {} 解開了你的聯絡方式（{}）。",
                now(),
                e.kind
            ));
        })?;
        Ok(String::from_utf8(contact)?)
    }

    // ---- alerts, follow-up review and policy ------------------------------

    /// Outbox a site integration can watch; also written to stderr.
    fn alert(&self, kind: &str, id: &str) -> anyhow::Result<()> {
        eprintln!("staff_alert {kind} {id}");
        let mut f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("alerts.log"))?;
        writeln!(f, "{}\t{kind}\t{id}", now())?;
        Ok(())
    }

    fn alerts(&self) -> Vec<(u64, Alert)> {
        fs::read_to_string(self.dir.join("alerts.log"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let mut f = l.split('\t');
                let at = f.next()?.parse().ok()?;
                let kind = f.next()?.to_owned();
                let id = f.next()?.to_owned();
                Some((at, Alert { kind, id }))
            })
            .collect()
    }

    pub fn alerted_at(&self, id: &str, kind: &str) -> Option<u64> {
        self.alerts()
            .into_iter()
            .find(|(_, a)| a.id == id && a.kind == kind)
            .map(|(at, _)| at)
    }

    pub fn unacknowledged(&self) -> anyhow::Result<Vec<Alert>> {
        let rows = self.audit_rows();
        Ok(self
            .alerts()
            .into_iter()
            .map(|(_, a)| a)
            .filter(|a| {
                let key = format!("{} {} ", a.id, a.kind);
                !rows
                    .iter()
                    .any(|(action, d)| action == "ack" && d.starts_with(&key))
            })
            .collect())
    }

    pub fn was_notified(&self, key: &str) -> bool {
        self.audit_rows()
            .iter()
            .any(|(a, d)| a == "notified" && d == key)
    }

    /// A staff member says the alert has reached a person.
    pub fn acknowledge(
        &self,
        id: &str,
        kind: &str,
        staff: &str,
        signature: &[u8],
    ) -> anyhow::Result<()> {
        let digest = staff_digest("ack", id, staff, kind);
        self.check_staff(staff, &digest, signature)?;
        anyhow::ensure!(
            self.unacknowledged()?
                .iter()
                .any(|a| a.id == id && a.kind == kind),
            "nothing to acknowledge"
        );
        self.audit("ack", &format!("{id} {kind} {staff}"))
    }

    fn audit_rows(&self) -> Vec<(String, String)> {
        fs::read_to_string(self.dir.join("audit.log"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let mut f = l.split('\t').skip(1);
                Some((f.next()?.to_owned(), f.next()?.to_owned()))
            })
            .collect()
    }

    /// Releases nobody has followed up on yet.
    pub fn pending_followups(&self) -> Vec<String> {
        let rows = self.audit_rows();
        let first = |d: &str| d.split(' ').next().unwrap_or("").to_owned();
        let done: Vec<String> = rows
            .iter()
            .filter(|(a, _)| a == "unseal_reviewed")
            .map(|(_, d)| first(d))
            .collect();
        let mut pending: Vec<String> = rows
            .iter()
            .filter(|(a, _)| a == "unseal")
            .map(|(_, d)| first(d))
            .filter(|e| !done.contains(e))
            .collect();
        pending.dedup();
        pending
    }

    /// Follow-up of a release, by someone other than whoever released it.
    pub fn follow_up(
        &self,
        event_id: &str,
        staff: &str,
        note: &str,
        signature: &[u8],
    ) -> anyhow::Result<()> {
        anyhow::ensure!(!note.trim().is_empty(), "a note is required");
        let digest = staff_digest("followup", event_id, staff, note);
        self.check_staff(staff, &digest, signature)?;
        anyhow::ensure!(
            self.pending_followups().iter().any(|e| e == event_id),
            "nothing to follow up"
        );
        let own = self.audit_rows().iter().any(|(a, d)| {
            a == "unseal" && d.starts_with(event_id) && d.ends_with(&format!(" {staff}"))
        });
        anyhow::ensure!(!own, "another staff member must follow up");
        self.audit("unseal_reviewed", &format!("{event_id} {staff}"))
    }

    pub fn policy(&self) -> Option<Policy> {
        Self::read_json::<Signed>(&self.dir.join("policy.json"))
            .ok()
            .map(|s| s.policy)
    }

    pub fn apply_policy(&self, signed: &Signed, max_stop: u8) -> anyhow::Result<()> {
        let key = VerifyingKey::from_bytes(&self.public_key("management", "management")?)?;
        let current = self.policy().map_or(0, |p| p.version);
        policy::verify(signed, &key, &self.node_id, current, max_stop)?;
        Self::write_json(&self.dir.join("policy.json"), signed)?;
        self.audit("policy", &signed.policy.version.to_string())
    }

    // ---- audit ------------------------------------------------------------

    fn chain(prev: &str, at: &str, action: &str, detail: &str) -> String {
        let mut h = Sha256::new();
        for f in [prev, at, action, detail] {
            h.update((f.len() as u64).to_be_bytes());
            h.update(f.as_bytes());
        }
        hex::encode(h.finalize())
    }

    /// Append to a hash-chained log. `detail` holds ids only, never content.
    pub fn audit(&self, action: &str, detail: &str) -> anyhow::Result<()> {
        let _g = self.lock.lock().expect("lock");
        let path = self.dir.join("audit.log");
        let text = fs::read_to_string(&path).unwrap_or_default();
        let prev = text
            .lines()
            .last()
            .and_then(|l| l.split('\t').next_back())
            .unwrap_or("");
        let at = now().to_string();
        let hash = Self::chain(prev, &at, action, detail);
        let mut f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        writeln!(f, "{at}\t{action}\t{detail}\t{hash}")?;
        Ok(())
    }

    /// Returns the number of entries. Detects edits, not truncation of the tail.
    pub fn verify_audit(&self) -> anyhow::Result<usize> {
        let text = fs::read_to_string(self.dir.join("audit.log")).unwrap_or_default();
        let mut prev = String::new();
        for (i, line) in text.lines().enumerate() {
            let f: Vec<&str> = line.split('\t').collect();
            anyhow::ensure!(
                f.len() == 4 && f[3] == Self::chain(&prev, f[0], f[1], f[2]),
                "audit chain broken at line {}",
                i + 1
            );
            prev = f[3].to_owned();
        }
        Ok(text.lines().count())
    }
}

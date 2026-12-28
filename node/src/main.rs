use anyhow::Context;
use crypto_box::SecretKey;
use ed25519_dalek::{Signer, SigningKey};
use rand::{rngs::OsRng, RngCore};
use std::{path::Path, sync::Arc, time::Duration};
use uncle_contracts::{app::staff_digest, tls};
use uncle_node::{
    admin,
    app::App,
    cbt::Content,
    eval::{self, Detector},
    fetch,
    model::{Model, OllamaModel, RuleModel},
    notify::{self, Notify},
    policy::{self, Policy, Signed},
    vault::Vault,
};

const USAGE: &str = "usage:
  uncle-node init <data> <node-id>
  uncle-node run <ws[s]://relay> <data> --allow-unreviewed-content [--tls <cert-dir>/node]
             [--hotline 1925] [--ollama <url> <model>] [--no-agents] [--policy-every <secs>]
             [--admin <addr> <cert-dir>/node]
             [--webhook <url> [--webhook-second <url>] [--ack-secs 300]]
  uncle-node keygen staff|doctor|management <key-file>   (prints the public key)
  uncle-node policy sign <key-file> <policy.json>
  uncle-node policy apply <data> <signed.json>
  uncle-node staff followup <data> <event-id> <staff-id> <key-file> <note>
  uncle-node add staff|doctors|management <data> <id> <public-key>
  uncle-node staff list <data>
  uncle-node staff escalate <data> <review-id> <staff-id> <key-file> <reason>
  uncle-node staff unseal <data> <event-id> <staff-id> <key-file> <reason>
  uncle-node doctor read <data> <patient-code> <doctor-id> <key-file>
  uncle-node audit <data>
  uncle-node eval <cases.jsonl> [--ollama <url> <model>]";

fn secret_key(path: &str) -> anyhow::Result<[u8; 32]> {
    let mut k = [0u8; 32];
    hex::decode_to_slice(std::fs::read_to_string(path)?.trim(), &mut k)?;
    Ok(k)
}

fn keygen(kind: &str, path: &str) -> anyhow::Result<String> {
    let mut seed = [0u8; 32];
    OsRng.fill_bytes(&mut seed);
    let public = match kind {
        "staff" | "management" => SigningKey::from_bytes(&seed).verifying_key().to_bytes(),
        "doctor" => *SecretKey::from(seed).public_key().as_bytes(),
        _ => anyhow::bail!(USAGE),
    };
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    std::io::Write::write_all(&mut o.open(path)?, hex::encode(seed).as_bytes())?;
    Ok(hex::encode(public))
}

fn option<'a>(args: &'a [String], name: &str, n: usize) -> Option<&'a [String]> {
    let i = args.iter().position(|a| a == name)?;
    args.get(i + 1..i + 1 + n)
}

fn seconds(args: &[String], name: &str, default: u64) -> anyhow::Result<Duration> {
    let n = option(args, name, 1).map_or(Ok(default), |v| v[0].parse())?;
    anyhow::ensure!(n > 0, "{name} must be positive");
    Ok(Duration::from_secs(n))
}

fn model(args: &[String]) -> Arc<dyn Model> {
    match option(args, "--ollama", 2) {
        Some([url, name]) => Arc::new(OllamaModel::new(url, name)),
        _ => Arc::new(RuleModel),
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a[..] {
        ["init", data, node_id] => println!("{}", Vault::init(Path::new(data), node_id)?),
        ["run", relay, data, ..] => {
            let content = Content::load()?;
            anyhow::ensure!(
                content.reviewed() || a.contains(&"--allow-unreviewed-content"),
                "content has not been clinically reviewed; synthetic testing only"
            );
            eprintln!("PROTOTYPE: synthetic data only, content not clinically reviewed");
            let tls = match option(&args, "--tls", 1) {
                Some([dir]) => Some(
                    tls::client_from_dir(Path::new(dir), "node").map_err(|e| anyhow::anyhow!(e))?,
                ),
                _ => None,
            };
            let vault = Arc::new(Vault::open(Path::new(data))?);
            if let Some(pinned) = vault.policy().and_then(|p| p.model) {
                let running = option(&args, "--ollama", 2).map(|o| o[1].clone());
                anyhow::ensure!(running == Some(pinned), "policy pins another model");
            }
            let app = App {
                vault: vault.clone(),
                model: model(&args),
                content,
                hotline: option(&args, "--hotline", 1)
                    .map_or_else(|| "1925".into(), |h| h[0].clone()),
                answer_timeout: Duration::from_secs(300),
                agents_enabled: !a.contains(&"--no-agents"),
                model_name: option(&args, "--ollama", 2).map(|o| o[1].clone()),
            };
            if let Some([addr, dir]) = option(&args, "--admin", 2) {
                let dir = Path::new(dir);
                let config = tls::server(
                    &dir.join("admin.pem"),
                    &dir.join("admin.key"),
                    &dir.join("staff-ca.pem"),
                )
                .map_err(|e| anyhow::anyhow!(e))?;
                let listener = tokio::net::TcpListener::bind(addr).await?;
                eprintln!("admin_listening {}", listener.local_addr()?);
                tokio::spawn(admin::serve(listener, vault.clone(), config));
            }
            if let Some(url) = option(&args, "--webhook", 1) {
                let to = Notify {
                    primary: url[0].clone(),
                    second: option(&args, "--webhook-second", 1).map(|u| u[0].clone()),
                    ack_within: seconds(&args, "--ack-secs", 300)?,
                };
                tokio::spawn(notify::run(vault.clone(), to, Duration::from_secs(1)));
            }
            tokio::spawn(fetch::run(
                relay.to_owned(),
                vault,
                tls.clone(),
                app.content.registry.intensity_stop(),
                seconds(&args, "--policy-every", 60)?,
            ));
            uncle_node::run(relay, Arc::new(app), tls).await?;
        }
        ["keygen", kind, file] => println!("{}", keygen(kind, file)?),
        ["add", kind, data, id, public] => {
            Vault::open(Path::new(data))?.register_key(kind, id, public)?;
        }
        ["policy", "sign", file, path] => {
            let p: Policy = serde_json::from_str(&std::fs::read_to_string(path)?)?;
            let signed = policy::sign(p, &SigningKey::from_bytes(&secret_key(file)?))?;
            println!("{}", serde_json::to_string(&signed)?);
        }
        ["policy", "apply", data, path] => {
            let signed: Signed = serde_json::from_str(&std::fs::read_to_string(path)?)?;
            let max = Content::load()?.registry.intensity_stop();
            Vault::open(Path::new(data))?.apply_policy(&signed, max)?;
            println!("applied {}", signed.policy.version);
        }
        ["staff", "followup", data, event, staff, file, note] => {
            let sig = SigningKey::from_bytes(&secret_key(file)?)
                .sign(&staff_digest("followup", event, staff, note))
                .to_bytes();
            Vault::open(Path::new(data))?.follow_up(event, staff, note, &sig)?;
            println!("recorded");
        }
        ["staff", "list", data] => {
            let vault = Vault::open(Path::new(data))?;
            for (r, summary) in vault.reviews()? {
                println!(
                    "review {} patient {} at {} {summary}",
                    r.id, r.patient_code, r.occurred_at
                );
            }
            for id in vault.pending_followups() {
                println!("followup-needed {id}");
            }
            for e in vault.events()? {
                let summary = vault.summary(&e.event_id, &hex::decode(&e.summary)?)?;
                println!(
                    "{} {} patient {} {summary}",
                    e.kind, e.event_id, e.patient_code
                );
            }
        }
        ["staff", action @ ("escalate" | "unseal"), data, id, staff, file, reason] => {
            let vault = Vault::open(Path::new(data))?;
            let sig = SigningKey::from_bytes(&secret_key(file)?)
                .sign(&staff_digest(action, id, staff, reason))
                .to_bytes();
            if action == "escalate" {
                println!("{}", vault.escalate(id, staff, reason, &sig)?);
            } else {
                println!("{}", vault.unseal(id, staff, reason, &sig)?);
            }
        }
        ["doctor", "read", data, code, doctor, file] => {
            let plain =
                Vault::open(Path::new(data))?.doctor_read(code, doctor, &secret_key(file)?)?;
            println!("{}", String::from_utf8(plain)?);
        }
        ["audit", data] => println!(
            "{} entries ok",
            Vault::open(Path::new(data))?.verify_audit()?
        ),
        ["eval", file, ..] => {
            let cases = std::fs::read_to_string(file)?
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(serde_json::from_str::<eval::Case>)
                .collect::<Result<Vec<_>, _>>()
                .context("bad case file")?;
            let model = model(&args);
            for d in [Detector::Rules, Detector::Model, Detector::Both] {
                let s = eval::score(&cases, d, model.as_ref())?;
                println!(
                    "{d:?}: missed {}/{} (95% upper {:.1}%), benign {} -> unseal {}, ask {}",
                    s.missed,
                    s.crisis,
                    100.0 * eval::upper95(s.missed, s.crisis),
                    s.benign,
                    s.false_unseal,
                    s.false_ask
                );
            }
        }
        _ => anyhow::bail!(USAGE),
    }
    Ok(())
}

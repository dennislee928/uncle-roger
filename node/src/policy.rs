//! Signed site policy from the management plane. It can tighten behaviour, never
//! loosen it, and an older version cannot replace a newer one.

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub version: u64,
    /// The only node this applies to.
    pub node_id: String,
    pub hotline: String,
    pub emotion_intensity_stop: u8,
    pub agents_enabled: bool,
    /// If set, the node only runs this model.
    #[serde(default)]
    pub model: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Signed {
    pub policy: Policy,
    pub signature: String,
}

fn digest(p: &Policy) -> anyhow::Result<[u8; 32]> {
    let mut h = Sha256::new();
    h.update(b"uncle-roger/policy/v1");
    h.update(serde_json::to_vec(p)?);
    Ok(h.finalize().into())
}

pub fn sign(policy: Policy, key: &SigningKey) -> anyhow::Result<Signed> {
    let signature = hex::encode(key.sign(&digest(&policy)?).to_bytes());
    Ok(Signed { policy, signature })
}

pub fn verify(
    signed: &Signed,
    key: &VerifyingKey,
    node_id: &str,
    newer_than: u64,
    max_stop: u8,
) -> anyhow::Result<()> {
    let signature = Signature::from_slice(&hex::decode(&signed.signature)?)?;
    key.verify(&digest(&signed.policy)?, &signature)
        .map_err(|_| anyhow::anyhow!("bad policy signature"))?;
    let p = &signed.policy;
    anyhow::ensure!(p.node_id == node_id, "policy is for another node");
    anyhow::ensure!(p.version > newer_than, "policy is not newer");
    anyhow::ensure!(
        p.emotion_intensity_stop <= max_stop,
        "a policy may only lower the intensity threshold"
    );
    anyhow::ensure!(
        !p.hotline.is_empty() && p.hotline.chars().all(|c| c.is_ascii_digit()),
        "bad hotline"
    );
    Ok(())
}

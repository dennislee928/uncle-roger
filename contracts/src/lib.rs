//! Shared wire contract between `client`, `gateway` (relay) and `node`.
//! The human-readable version is `contracts/PROTOCOL.md`.
#![forbid(unsafe_code)]

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use sha2::{Digest, Sha256};
use snow_proto::{decode_frame, encode_frame, FrameError, Handshake};

pub mod admin;
pub mod app;
pub mod pake;
pub mod tls;

pub use snow_crypto;
pub use snow_proto;

/// `Inner::Ext` kind carrying the node's signature over the handshake.
pub const EXT_NODE_AUTH: u16 = 0x5552;
const AUTH_DOMAIN: &[u8] = b"uncle-roger/node-auth/v1";
/// Longest accepted node id.
pub const MAX_NODE_ID: usize = 64;

pub fn patient_path(node_id: &str) -> String {
    format!("/v1/patient/{node_id}")
}

pub fn node_path(node_id: &str) -> String {
    format!("/v1/node/{node_id}")
}

pub fn valid_node_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_NODE_ID
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub fn to_frame<T: serde::Serialize>(msg: &T) -> Result<Vec<u8>, FrameError> {
    encode_frame(msg, &mut rand::rngs::OsRng)
}

pub fn from_frame<T: serde::de::DeserializeOwned>(frame: &[u8]) -> Result<T, FrameError> {
    decode_frame(frame)
}

/// The four handshake messages, ordered by role so both ends hash the same bytes.
pub struct HandshakeTranscript<'a> {
    pub patient_commit: &'a Handshake,
    pub node_commit: &'a Handshake,
    pub patient_reveal: &'a Handshake,
    pub node_reveal: &'a Handshake,
}

impl HandshakeTranscript<'_> {
    pub fn digest(&self, node_id: &str) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(AUTH_DOMAIN);
        h.update([node_id.len() as u8]);
        h.update(node_id.as_bytes());
        for m in [
            self.patient_commit,
            self.node_commit,
            self.patient_reveal,
            self.node_reveal,
        ] {
            let b = postcard::to_allocvec(m).expect("handshake messages always serialize");
            h.update((b.len() as u16).to_be_bytes());
            h.update(&b);
        }
        h.finalize().into()
    }
}

pub fn sign_node_auth(key: &SigningKey, digest: &[u8; 32]) -> Vec<u8> {
    key.sign(digest).to_bytes().to_vec()
}

pub fn verify_node_auth(key: &VerifyingKey, digest: &[u8; 32], signature: &[u8]) -> bool {
    Signature::from_slice(signature).is_ok_and(|s| key.verify(digest, &s).is_ok())
}

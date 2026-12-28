//! OPAQUE cipher suite, the patient secret, and symmetric sealing.

use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    ChaCha20Poly1305, Nonce,
};
use opaque_ke::{CipherSuite, Ristretto255, TripleDh};
use rand::RngCore;
use zeroize::Zeroizing;

pub use opaque_ke;

pub struct Suite;

impl CipherSuite for Suite {
    type OprfCs = Ristretto255;
    type KeyExchange = TripleDh<Ristretto255, sha2::Sha512>;
    /// Argon2id with the library defaults, run on the patient's device.
    type Ksf = argon2::Argon2<'static>;
}

pub const MIN_PASSPHRASE_CHARS: usize = 8;

/// The patient's own text plus the last three phone digits. It stays on the
/// device; only OPAQUE messages derived from it are sent.
pub fn patient_secret(text: &str, last3: &str) -> Result<Zeroizing<Vec<u8>>, &'static str> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() < MIN_PASSPHRASE_CHARS {
        return Err("passphrase needs at least 8 characters");
    }
    let mut distinct = chars.clone();
    distinct.sort_unstable();
    distinct.dedup();
    if distinct.len() < 4 {
        return Err("passphrase repeats too few characters");
    }
    if last3.len() != 3 || !last3.bytes().all(|b| b.is_ascii_digit()) {
        return Err("expected the last three phone digits");
    }
    let mut out = Zeroizing::new(Vec::new());
    out.extend_from_slice(&(text.len() as u32).to_be_bytes());
    out.extend_from_slice(text.as_bytes());
    out.extend_from_slice(last3.as_bytes());
    Ok(out)
}

/// `nonce || ciphertext` under ChaCha20-Poly1305.
pub fn seal(key: &[u8; 32], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut out);
    let ct = ChaCha20Poly1305::new(key.into())
        .encrypt(
            Nonce::from_slice(&out),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .expect("encryption of a small buffer cannot fail");
    out.extend(ct);
    out
}

pub fn open(key: &[u8; 32], aad: &[u8], sealed: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let (nonce, ct) = sealed.split_at_checked(12)?;
    ChaCha20Poly1305::new(key.into())
        .decrypt(Nonce::from_slice(nonce), Payload { msg: ct, aad })
        .ok()
        .map(Zeroizing::new)
}

//! Application protocol carried inside the E2EE session as
//! `Inner::Ext { kind: EXT_APP, data: postcard(Request | Response) }`.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const EXT_APP: u16 = 0x5553;
/// Service agreement the patient must accept before registering.
pub const CONTRACT_VERSION: &str = "prototype-0.1";
/// Longest reply or patient message, in UTF-8 bytes.
pub const MAX_APP_TEXT: usize = 1500;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Request {
    RegisterStart {
        message: Vec<u8>,
    },
    RegisterFinish {
        upload: Vec<u8>,
        /// File key wrapped under the OPAQUE export key.
        wrapped_key: Vec<u8>,
        file_key: [u8; 32],
        contract_version: String,
        /// Contact details sealed to the node's escrow key.
        sealed_contact: Vec<u8>,
    },
    LoginStart {
        code: String,
        message: Vec<u8>,
    },
    LoginFinish {
        message: Vec<u8>,
        /// Unwrapped file key; the node keeps it for this session only.
        file_key: [u8; 32],
    },
    Say {
        text: String,
    },
    /// Draft of the latest saved record, shown to the patient only.
    Summary,
    Habits,
    DeleteHabit {
        id: String,
    },
    /// Let a doctor read a snapshot of the chosen items for `days`.
    Grant {
        doctor: String,
        days: u16,
        habits: bool,
        cycles: bool,
    },
    Revoke {
        doctor: String,
    },
    /// Retire this code and delete its data.
    Deactivate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Habit {
    pub id: String,
    pub category: String,
    pub statement: String,
    pub source: String,
    pub confidence: String,
    pub updated_at: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Response {
    RegisterStarted {
        code: String,
        message: Vec<u8>,
        escrow_public: [u8; 32],
    },
    LoginChallenge {
        message: Vec<u8>,
        wrapped_key: Vec<u8>,
    },
    LoggedIn {
        greeting: String,
        notices: Vec<String>,
    },
    Reply {
        text: String,
        /// Set while a crisis step is active; the UI keeps the hotline visible.
        hotline: Option<String>,
    },
    Habits(Vec<Habit>),
    Done,
    Error(String),
}

/// Bytes a staff member signs to unseal (and, for an unanswered suspected risk,
/// to declare the event).
pub fn staff_digest(purpose: &str, subject_id: &str, staff_id: &str, reason: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    for part in [
        "uncle-roger/staff/v1",
        purpose,
        subject_id,
        staff_id,
        reason,
    ] {
        h.update((part.len() as u64).to_be_bytes());
        h.update(part.as_bytes());
    }
    h.finalize().into()
}

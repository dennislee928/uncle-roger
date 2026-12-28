//! Ward-internal staff interface: one JSON line each way over mutual TLS. The
//! node greets with a nonce; every action is signed on the staff machine.

use serde::{Deserialize, Serialize};

pub const MAX_LINE: usize = 8 * 1024;

#[derive(Debug, Serialize, Deserialize)]
pub struct Hello {
    pub node_id: String,
    pub nonce: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Act {
    Ack,
    Escalate,
    Unseal,
    Followup,
}

impl Act {
    pub fn name(self) -> &'static str {
        match self {
            Self::Ack => "ack",
            Self::Escalate => "escalate",
            Self::Unseal => "unseal",
            Self::Followup => "followup",
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum Request {
    List,
    Do {
        act: Act,
        id: String,
        staff: String,
        /// Reason or note; for `ack`, the alert kind.
        note: String,
        /// Over `staff_digest(act, id, staff, note)`.
        signature: String,
        /// Over `session_digest`, so a captured request cannot be replayed.
        session: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Item {
    pub kind: String,
    pub id: String,
    pub patient_code: String,
    pub occurred_at: String,
    pub summary: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Alert {
    pub kind: String,
    pub id: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reply {
    Lists {
        unacknowledged: Vec<Alert>,
        reviews: Vec<Item>,
        events: Vec<Item>,
        followups: Vec<String>,
    },
    Done(String),
    Error(String),
}

pub fn session_digest(nonce: &str, act: Act, id: &str, staff: &str) -> [u8; 32] {
    crate::app::staff_digest("session", nonce, staff, &format!("{} {id}", act.name()))
}

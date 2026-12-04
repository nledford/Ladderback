//! The payloads of the hub's reads of a machine and of the machine's
//! answers (§7.2; §16, decision 204, points 4 to 6). A read changes nothing
//! on the machine, and its answer fits one frame. A field a later release
//! adds is read past.

use serde::{Deserialize, Serialize};

use super::{UnreadableFrame, written};

/// The payload of the hub's `Read`: the read's ID (a UUID, used once), its
/// `kind` (`op-log`), the operation whose log it reads, and the number of
/// the line it reads below, absent for the newest page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadPayload {
    pub read_id: String,
    pub kind: String,
    pub op_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<u64>,
}

/// The payload of the machine's `ReadResult`: the read it answers, and
/// either the `lines` it read, newest first, with `next`, the `before` that
/// reads the older lines when there are any, and the run's counts as its
/// own page shows them (`let_go`, `lost` and `written`), or the `code` of
/// why it read nothing, by its wire name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadResultPayload {
    pub read_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<Vec<ReadLinePayload>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u64>,
    /// How many of the run's numbered lines the machine let go.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub let_go: Option<u64>,
    /// How many more lines the run wrote that were lost, never numbered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lost: Option<u64>,
    /// How many lines the run numbered, kept or let go.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

/// One line of a run's log in a `ReadResult`: its number within the run,
/// when it was written (RFC 3339, as the log writes it), its level by its
/// wire name, its source and its message, masked on the machine (I4).
/// `cut` says the machine cut its message, at a character boundary, so the
/// answer fits one frame. Keys are short so more lines fit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadLinePayload {
    #[serde(rename = "n")]
    pub number: u64,
    pub at: String,
    pub level: String,
    #[serde(rename = "src")]
    pub source: String,
    #[serde(rename = "msg")]
    pub message: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
}

macro_rules! payload_bytes {
    ($($payload:ty),+) => {$(
        impl $payload {
            /// The payload `bytes` hold.
            pub fn from_bytes(bytes: &[u8]) -> Result<Self, UnreadableFrame> {
                serde_json::from_slice(bytes).map_err(|_| UnreadableFrame)
            }

            /// The payload's bytes, which its sender signs.
            pub fn to_bytes(&self) -> Vec<u8> {
                written(self).into_bytes()
            }
        }
    )+};
}

payload_bytes!(ReadPayload, ReadResultPayload);

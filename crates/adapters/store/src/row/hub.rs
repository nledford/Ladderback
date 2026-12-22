//! Rows of the hub's registry, `pairing_tokens` and `agents` (§16, decision
//! 120). A key, an ID, a kind, a counter or a machine zone this version
//! couldn't have written is [`StoreError::Corrupt`], never a record that
//! lets anyone pair or prove more than it was given.

use app::ports::StoreError;
use domain::fleet::{
    AgentRecord, AgentStatus, BindingKind, Hostname, IntakeEntry, IntakeFrom, KEY_BYTES,
    MachineFingerprint, MachineVersion, MachineZone, PairingSummary, PublicKey, SecondMachine,
    TokenRecord, TokenUse, Tombstone,
};
use domain::maintenance::{HeardOldHubGone, OldHubGone};
use domain::{AgentId, Uuid};
use sqlx::sqlite::SqliteRow;

use super::Reader;
use crate::report::shown;

/// How many digits the `counter` column keeps: the most a `u64` has.
pub(crate) const COUNTER_DIGITS: usize = 20;

/// A counter as the `counter` column keeps it: zero-padded, so the column
/// compares in order as text.
pub(crate) fn counter_text(counter: u64) -> String {
    format!("{counter:0COUNTER_DIGITS$}")
}

/// An agent ID as the store writes it: lower-case and hyphenated.
pub(crate) fn agent_id_text(id: AgentId) -> String {
    let mut buffer = Uuid::encode_buffer();
    id.as_uuid()
        .hyphenated()
        .encode_lower(&mut buffer)
        .to_owned()
}

impl Reader<'_> {
    /// A row's `summary_json` column: the pairing summary the machine's
    /// `Hello` gave (#2218), or none.
    fn pairing_summary(&self, column: &str) -> Result<Option<PairingSummary>, StoreError> {
        let Some(text) = self.text(column)? else {
            return Ok(None);
        };
        crate::pairing_summary::decode(&text)
            .map(Some)
            .map_err(|why| self.corrupt(column, why))
    }
    fn key(&self, column: &str) -> Result<Option<PublicKey>, StoreError> {
        let Some(bytes) = self.blob(column)? else {
            return Ok(None);
        };
        let bytes = <[u8; KEY_BYTES]>::try_from(bytes.as_slice()).map_err(|_| {
            self.corrupt(column, format!("is {} bytes, not {KEY_BYTES}", bytes.len()))
        })?;
        PublicKey::from_bytes(bytes)
            .map(Some)
            .map_err(|_| self.corrupt(column, "is not a key a pairing accepts"))
    }

    fn required_key(&self, column: &str) -> Result<PublicKey, StoreError> {
        self.key(column)?
            .ok_or_else(|| self.corrupt(column, "is NULL"))
    }

    /// An agent ID, which must be the exact text the store writes: a row
    /// under another spelling of it could never be found by its ID.
    fn agent_id(&self, column: &str) -> Result<Option<AgentId>, StoreError> {
        let Some(text) = self.text(column)? else {
            return Ok(None);
        };
        let id = Uuid::parse_str(&text)
            .map(AgentId::from_uuid)
            .map_err(|_| self.corrupt(column, format!("{} is not an agent ID", shown(&text))))?;
        if agent_id_text(id) != text {
            return Err(self.corrupt(column, "is not in lowercase hyphenated form"));
        }
        Ok(Some(id))
    }

    /// The `hostname` column, which must be a hostname a pairing accepts.
    fn hostname(&self) -> Result<Hostname, StoreError> {
        let text = self.required_text("hostname")?;
        Hostname::parse(&text)
            .map_err(|_| self.corrupt("hostname", format!("{} is not a hostname", shown(&text))))
    }

    /// The `kind` column, a binding kind byte this build knows.
    fn kind(&self) -> Result<BindingKind, StoreError> {
        let kind = self
            .integer("kind")?
            .ok_or_else(|| self.corrupt("kind", "is NULL"))?;
        u8::try_from(kind)
            .ok()
            .and_then(BindingKind::from_byte)
            .ok_or_else(|| self.corrupt("kind", format!("{kind} is not a binding kind")))
    }

    /// The `counter` column, [`COUNTER_DIGITS`] decimal digits.
    fn counter(&self) -> Result<u64, StoreError> {
        let text = self.required_text("counter")?;
        (text.len() == COUNTER_DIGITS && text.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| text.parse::<u64>().ok())
            .flatten()
            .ok_or_else(|| self.corrupt("counter", format!("{} is not a counter", shown(&text))))
    }

    /// The `machine` column: a machine fingerprint, or none (decision 150).
    fn machine(&self) -> Result<Option<MachineFingerprint>, StoreError> {
        self.text("machine")?
            .map(|text| {
                MachineFingerprint::from_hex(&text).map_err(|_| {
                    self.corrupt(
                        "machine",
                        format!("{} is not a machine fingerprint", shown(&text)),
                    )
                })
            })
            .transpose()
    }
}

/// A row of `pairing_tokens`.
pub(crate) fn pairing_token(row: &SqliteRow) -> Result<TokenRecord, StoreError> {
    let mut reader = Reader {
        row,
        scope: "a pairing token".to_owned(),
    };
    let pairing_key = reader.required_key("pairing_key")?;
    reader.scope = format!("pairing token {}", pairing_key.to_hex());
    let kind = reader.kind()?;
    let state_text = reader.required_text("state")?;
    let agent_id = reader.agent_id("used_machine_id")?;
    let agent_key = reader.key("used_machine_key")?;
    let state = match (state_text.as_str(), agent_id, agent_key) {
        ("unused", None, None) => TokenUse::Unused,
        ("revoked", None, None) => TokenUse::Revoked,
        ("used", Some(agent_id), Some(agent_key)) => TokenUse::Used {
            agent_id,
            agent_key,
        },
        ("unused" | "revoked" | "used", _, _) => {
            return Err(reader.corrupt(
                "state",
                format!(
                    "{} doesn't agree with used_machine_id and used_machine_key",
                    shown(&state_text)
                ),
            ));
        }
        _ => {
            return Err(reader.corrupt(
                "state",
                format!("{} is not a token's state", shown(&state_text)),
            ));
        }
    };
    Ok(TokenRecord {
        pairing_key,
        hub_key: reader.required_key("hub_key")?,
        kind,
        made_at: reader.required_time("made_at")?,
        expires_at: reader.required_time("expires_at")?,
        state,
    })
}

/// A row of `agent_tombstones`.
pub(crate) fn tombstone(row: &SqliteRow) -> Result<Tombstone, StoreError> {
    let mut reader = Reader {
        row,
        scope: "a removed agent".to_owned(),
    };
    let agent_id = reader
        .agent_id("id")?
        .ok_or_else(|| reader.corrupt("id", "is NULL"))?;
    reader.scope = format!("removed agent {}", agent_id_text(agent_id));
    Ok(Tombstone {
        agent_id,
        hostname: reader.hostname()?,
        key: reader.required_key("pubkey")?,
        removed_at: reader.required_time("removed_at")?,
    })
}

/// A row of `agents`.
pub(crate) fn agent(row: &SqliteRow) -> Result<AgentRecord, StoreError> {
    let mut reader = Reader {
        row,
        scope: "an agent".to_owned(),
    };
    let agent_id = reader
        .agent_id("id")?
        .ok_or_else(|| reader.corrupt("id", "is NULL"))?;
    reader.scope = format!("agent {}", agent_id_text(agent_id));
    let hostname = reader.hostname()?;
    let status_at = reader.required_time("status_at")?;
    let status_text = reader.required_text("status")?;
    let status = match status_text.as_str() {
        "pending" => AgentStatus::Pending { since: status_at },
        "approved" => AgentStatus::Approved { at: status_at },
        _ => {
            return Err(reader.corrupt(
                "status",
                format!("{} is not an agent's status", shown(&status_text)),
            ));
        }
    };
    let counter = reader.counter()?;
    let zone = reader
        .text("zone")?
        .map(|text| {
            MachineZone::parse(&text)
                .map_err(|_| reader.corrupt("zone", format!("{} is not a zone name", shown(&text))))
        })
        .transpose()?;
    let version = reader
        .text("version")?
        .map(|text| {
            MachineVersion::parse(&text).map_err(|_| {
                reader.corrupt("version", format!("{} is not a version", shown(&text)))
            })
        })
        .transpose()?;
    Ok(AgentRecord {
        agent_id,
        key: reader.required_key("pubkey")?,
        hostname,
        status,
        counter,
        last_seen: reader.required_time("last_seen")?,
        zone,
        version,
    })
}

/// The `machine` column of a row of `agents`: the fingerprint the hub took
/// under the agent's ID, or none (decision 150).
pub(crate) fn held_machine(row: &SqliteRow) -> Result<Option<MachineFingerprint>, StoreError> {
    Reader {
        row,
        scope: "an agent's machine".to_owned(),
    }
    .machine()
}

/// The `kind` column of a row of `machine_bindings`: the binding kind a
/// machine approved from the intake came on (decision 185).
pub(crate) fn machine_binding(row: &SqliteRow) -> Result<BindingKind, StoreError> {
    Reader {
        row,
        scope: "a machine's binding kind".to_owned(),
    }
    .kind()
}

/// A row of `hub_intake`: a machine waiting after a recovery (decision
/// 185). The intake skips and counts a row this fails on, rather than
/// failing on it.
pub(crate) fn intake_entry(row: &SqliteRow) -> Result<IntakeEntry, StoreError> {
    let mut reader = Reader {
        row,
        scope: "a waiting machine".to_owned(),
    };
    let agent_id = reader
        .agent_id("machine_id")?
        .ok_or_else(|| reader.corrupt("machine_id", "is NULL"))?;
    reader.scope = format!("waiting machine {}", agent_id_text(agent_id));
    let address = reader.required_text("address")?;
    let from = IntakeFrom::parse(&address)
        .map_err(|_| reader.corrupt("address", format!("{} is not an address", shown(&address))))?;
    Ok(IntakeEntry {
        agent_id,
        key: reader.required_key("pubkey")?,
        hostname: reader.hostname()?,
        kind: reader.kind()?,
        from,
        counter: reader.counter()?,
        entered_at: reader.required_time("entered_at")?,
        last_seen: reader.required_time("last_seen")?,
        machine: reader.machine()?,
    })
}

/// A row of `machines` or `hub_intake` with a pairing summary (#2218): the
/// machine's ID, key and what its `Hello` said pairing changes on it.
pub(crate) fn pairing_summary(
    row: &SqliteRow,
) -> Result<(AgentId, PublicKey, PairingSummary), StoreError> {
    let mut reader = Reader {
        row,
        scope: "a pairing summary".to_owned(),
    };
    let agent_id = reader
        .agent_id("machine_id")?
        .ok_or_else(|| reader.corrupt("machine_id", "is NULL"))?;
    reader.scope = format!("the pairing summary of {}", agent_id_text(agent_id));
    let key = reader.required_key("pubkey")?;
    let summary = reader
        .pairing_summary("summary_json")?
        .ok_or_else(|| reader.corrupt("summary_json", "is NULL"))?;
    Ok((agent_id, key, summary))
}

/// A row of `agents` under whose ID a second computer was refused: its ID
/// and `second_machine_at`.
pub(crate) fn second_machine(row: &SqliteRow) -> Result<SecondMachine, StoreError> {
    let mut reader = Reader {
        row,
        scope: "an agent".to_owned(),
    };
    let agent_id = reader
        .agent_id("id")?
        .ok_or_else(|| reader.corrupt("id", "is NULL"))?;
    reader.scope = format!("agent {}", agent_id_text(agent_id));
    Ok(SecondMachine {
        agent_id,
        at: reader.required_time("second_machine_at")?,
    })
}

/// A row of `hub_old_hubs_gone`, joined to its agent's ID as `id`: what the
/// machine said of the hub it left (#2078), and when the hub stops showing
/// it.
pub(crate) fn old_hub_gone(row: &SqliteRow) -> Result<HeardOldHubGone, StoreError> {
    let mut reader = Reader {
        row,
        scope: "a statement that a hub is gone".to_owned(),
    };
    let agent_id = reader
        .agent_id("id")?
        .ok_or_else(|| reader.corrupt("id", "is NULL"))?;
    reader.scope = format!("agent {}'s statement", agent_id_text(agent_id));
    Ok(HeardOldHubGone {
        agent_id,
        statement: OldHubGone {
            hub: reader.key("hub_key")?,
            stated_at: reader.required_time("stated_at")?,
            hold_until: reader.time("hold_until")?,
        },
        shown_until: reader.required_time("shown_until")?,
    })
}

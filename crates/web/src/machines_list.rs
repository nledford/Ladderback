//! The Machines tab's lists on a hub (§16, decisions 121 and 65): the
//! machines as the page last read them, or the copy taken when the reader
//! paused live updates, how many changes wait, and what the resume says.
//! Decided here, on the host; `settings/machines.rs` reads the list and
//! draws it.
//!
//! As on the Operations page (`pause.rs`), the page goes on reading the list
//! while it is paused, and shows the copy: the rows and how long each machine
//! has waited stay as they were at the press. Resuming drops the copy, so the
//! latest list shows at once.

use std::time::Duration;

use api::{AgentStatusDto, HubAgentDto, IanaZone, LookalikeDto, MsgArg, OldHubGoneDto, UiEvent};
use l10n::msg;
use leptos::prelude::*;

use crate::components::{State, fingerprint};
use crate::wording::Words;

/// The lists as they were when the reader paused them.
#[derive(Clone)]
struct Held {
    agents: Vec<HubAgentDto>,
    state: State,
}

/// The list as the hub last answered it, whether a read has answered, and
/// the copy the page shows while the reader has paused it. Reading the rows
/// while paused reads only the copy, so a read reaches nothing the page
/// shows.
#[derive(Clone, Copy)]
pub(crate) struct Listed {
    /// The machines as the hub last listed them.
    pub(crate) agents: RwSignal<Vec<HubAgentDto>>,
    /// Whether a read has answered.
    pub(crate) state: RwSignal<State>,
    held: RwSignal<Option<Held>>,
    /// The machines, by machine ID and key, whose approval or rejection the
    /// hub refused, or that the hub dropped with an approval, each shown as
    /// the read asked for finds it.
    refusals: StoredValue<Vec<(String, String)>>,
    /// Asks the Machines tab's reader, which every read of the list goes
    /// through, for a read.
    asked: Trigger,
}

impl Listed {
    pub(crate) fn new() -> Self {
        Self {
            agents: RwSignal::new(Vec::new()),
            state: RwSignal::new(State::Loading),
            held: RwSignal::new(None),
            refusals: StoredValue::new(Vec::new()),
            asked: Trigger::new(),
        }
    }

    /// Lands a read, keeping the last rows when the hub did not answer.
    /// Returns whether the tab still waits for its first answer.
    pub(crate) fn land(self, read: Option<Vec<HubAgentDto>>) -> bool {
        let state = if read.is_none() {
            self.state.try_get_untracked()
        } else {
            None
        };
        let (next, waiting) = read_state(state, read.is_some());
        if let Some(agents) = read {
            let _ = self.agents.try_set(agents);
        }
        if let Some(next) = next {
            let _ = self.state.try_set(next);
        }
        waiting
    }

    /// Holds the lists as they are now. Lists already paused keep the copy
    /// they took then.
    pub(crate) fn pause(self) {
        if self.held.with_untracked(Option::is_some) {
            return;
        }
        self.held.set(Some(Held {
            agents: self.agents.get_untracked(),
            state: self.state.get_untracked(),
        }));
    }

    /// Shows the latest list again, and what is said of it: how many
    /// machines started to wait while the lists were paused, or no count
    /// when the copy listed no machine yet (a pause before a read answered),
    /// since none of them can then be told apart as new.
    pub(crate) fn resume(self) -> Words {
        let came = self.held.with_untracked(|held| {
            held.as_ref()
                .filter(|held| held.state == State::Ready)
                .map(|held| {
                    self.agents
                        .with_untracked(|agents| started_waiting(&held.agents, agents))
                })
        });
        self.held.set(None);
        match came {
            Some(came) => Words {
                id: msg::UI_MACHINES_RESUMED,
                args: vec![(
                    "count",
                    MsgArg::Count(u64::try_from(came).unwrap_or(u64::MAX)),
                )],
            },
            None => Words {
                id: msg::UI_MACHINES_RESUMED_UNLISTED,
                args: Vec::new(),
            },
        }
    }

    /// Whether the reader has paused the lists.
    pub(crate) fn paused(self) -> bool {
        self.held.with(Option::is_some)
    }

    /// Whether the reader has paused the lists, without following it.
    pub(crate) fn paused_untracked(self) -> bool {
        self.held.with_untracked(Option::is_some)
    }

    /// Whether a read has answered, as the page shows it.
    pub(crate) fn shown_state(self) -> Signal<State> {
        Signal::derive(move || {
            self.held
                .with(|held| held.as_ref().map(|held| held.state))
                .unwrap_or_else(|| self.state.get())
        })
    }

    /// The machines of `status` the page shows, oldest first.
    pub(crate) fn of(self, status: AgentStatusDto) -> Signal<Vec<HubAgentDto>> {
        Signal::derive(move || {
            self.held.with(|held| match held {
                Some(held) => of_status(&held.agents, status),
                None => self.agents.with(|agents| of_status(agents, status)),
            })
        })
    }

    /// How many changes wait for the resume: each machine whose row will
    /// read otherwise, came or went, and whether a read has answered when
    /// that changed. None when the lists are not paused.
    pub(crate) fn pending(self) -> usize {
        self.held.with(|held| {
            held.as_ref().map_or(0, |held| {
                self.agents
                    .with(|agents| changes_since(held, agents, self.state.get()))
            })
        })
    }

    /// Shows the machine `agent_id` under `key` approved at once, in the
    /// copy too: the approval answers the reader's own press, so its row
    /// leaves the waiting table before the review closes, paused or not,
    /// and focus goes to the heading, not the page. Another row under the
    /// same machine ID, as two machines waiting after a recovery may be,
    /// stays as it was; the rows the hub drops with an approval of one
    /// waiting after a recovery show as the read it asks for finds them.
    pub(crate) fn approved(self, agent_id: &str, key: &str) {
        let dropped = self.held.with_untracked(|held| match held {
            Some(held) => dropped_with(&held.agents, agent_id, key),
            None => self
                .agents
                .with_untracked(|agents| dropped_with(agents, agent_id, key)),
        });
        self.agents
            .update(|agents| mark_approved(agents, agent_id, key));
        if self.held.with_untracked(Option::is_some) {
            self.held.update(|held| {
                if let Some(held) = held {
                    mark_approved(&mut held.agents, agent_id, key);
                }
            });
        }
        if let Some(dropped) = dropped {
            for (id, key) in dropped {
                self.ask_for(id, key);
            }
            self.asked.notify();
        }
    }

    /// Drops the machine `agent_id` under `key` at once, from the copy
    /// too: the rejection or the removal answers the reader's own press, so
    /// its row leaves its table before the review closes, paused or not.
    /// Another row under the same machine ID stays.
    pub(crate) fn removed(self, agent_id: &str, key: &str) {
        let keep = |agent: &HubAgentDto| agent.machine_id != agent_id || agent.key != key;
        self.agents.update(|agents| agents.retain(keep));
        if self.held.with_untracked(Option::is_some) {
            self.held.update(|held| {
                if let Some(held) = held {
                    held.agents.retain(keep);
                }
            });
        }
    }

    /// The hub refused the page's approval or rejection of the machine
    /// `agent_id` under `key`: the reader is asked for a read, and the read
    /// that answers it shows that row as it finds it ([`Self::refused`]).
    /// Every read goes through the reader, one at a time, so no answer read
    /// before a removal lands after it and brings the machine back.
    pub(crate) fn read_after_refusal(self, agent_id: &str, key: &str) {
        self.ask_for(agent_id.to_owned(), key.to_owned());
        self.asked.notify();
    }

    /// Shows the machine `agent_id` under `key` as the next read that
    /// answers finds it, once.
    fn ask_for(self, agent_id: String, key: String) {
        self.refusals.try_update_value(|rows| {
            if !rows.iter().any(|(id, k)| *id == agent_id && *k == key) {
                rows.push((agent_id, key));
            }
        });
    }

    /// Asks the reader for a read, as a refusal does, with no row to show
    /// as it finds it: a note of an old hub ended (#2078).
    pub(crate) fn read_again(self) {
        self.asked.notify();
    }

    /// Tracks the reads refusals ask for, for the reader.
    pub(crate) fn track_asked(self) {
        self.asked.track();
    }

    /// A read answered and landed: the rows refusals wait on show as it
    /// found them. While another read is `owed`, this one may have been
    /// asked before a refusal, so the refusal waits for that one too.
    pub(crate) fn answered(self, owed: bool) {
        if owed {
            return;
        }
        let rows = self
            .refusals
            .try_update_value(std::mem::take)
            .unwrap_or_default();
        for (id, key) in rows {
            self.refused(&id, &key);
        }
    }

    /// Shows the machine `agent_id` under `key` as the hub last listed it,
    /// in the copy too, once its approval was refused and the list read
    /// again: the refusal answers the reader's own press, so the row they
    /// compare and approve next is the hub's, not the one taken at the
    /// pause. A registered machine the hub lists under another key since
    /// (paired again) shows as the hub lists it, as the registry holds one
    /// machine per ID; a machine waiting after a recovery is only ever the
    /// row under its own ID and key. Gone from the list, it leaves the copy
    /// too. Another row under the same machine ID stays as the copy holds
    /// it. Settings gone, nothing is left to show it.
    fn refused(self, agent_id: &str, key: &str) {
        let this = |row: &HubAgentDto| row.machine_id == agent_id && row.key == key;
        let Some(Some(recovered)) = self.held.try_with_untracked(|held| {
            held.as_ref()
                .map(|held| held.agents.iter().any(|row| this(row) && row.recovered))
        }) else {
            return;
        };
        let Some(now) = self.agents.try_with_untracked(|agents| {
            agents
                .iter()
                .find(|agent| this(agent))
                .cloned()
                .or_else(|| {
                    agents
                        .iter()
                        .find(|agent| {
                            !recovered && agent.machine_id == agent_id && !agent.recovered
                        })
                        .cloned()
                })
        }) else {
            return;
        };
        self.held.try_update(|held| {
            if let Some(held) = held {
                match now {
                    Some(now) => {
                        for row in held.agents.iter_mut().filter(|row| this(row)) {
                            row.clone_from(&now);
                        }
                    }
                    None => held.agents.retain(|row| !this(row)),
                }
            }
        });
    }

    /// The hostnames of the machines a read that answered while the lists
    /// were paused flagged for a refused second computer, which the copy
    /// didn't: what the resume says, beside how many started waiting. None
    /// when the lists aren't paused or the copy listed no machine yet.
    pub(crate) fn refused_while_paused(self) -> Vec<String> {
        self.held.with_untracked(|held| {
            held.as_ref()
                .filter(|held| held.state == State::Ready)
                .map(|held| {
                    self.agents
                        .with_untracked(|agents| newly_refused(&held.agents, agents))
                })
                .unwrap_or_default()
        })
    }

    /// What the resume says of the notes a read that answered while the
    /// lists were paused brought that the copy didn't show (#2078), as
    /// [`newly_noted`] says them. None when the lists aren't paused or the
    /// copy listed no machine yet.
    pub(crate) fn noted_while_paused(self, viewer: Option<&IanaZone>) -> Vec<Words> {
        self.held.with_untracked(|held| {
            held.as_ref()
                .filter(|held| held.state == State::Ready)
                .map(|held| {
                    self.agents
                        .with_untracked(|agents| newly_noted(&held.agents, agents, viewer))
                })
                .unwrap_or_default()
        })
    }
}

/// The state to set after a read, if any, and whether to keep waiting for
/// the first answer. A disposed state is left alone.
fn read_state(state: Option<State>, answered: bool) -> (Option<State>, bool) {
    if answered {
        (Some(State::Ready), false)
    } else if matches!(state, Some(State::Loading | State::Unreachable)) {
        (Some(State::Unreachable), true)
    } else {
        (None, false)
    }
}

/// The machines of `agents` whose status is `status`, in their order.
fn of_status(agents: &[HubAgentDto], status: AgentStatusDto) -> Vec<HubAgentDto> {
    agents
        .iter()
        .filter(|agent| agent.status == status)
        .cloned()
        .collect()
}

/// How long `seconds` reads, in milliseconds: the hub counts whole seconds,
/// so a status that began under a second ago reads as one second, never as
/// "0 ms".
pub(crate) fn shown_ms(seconds: u64) -> u64 {
    seconds.max(1).saturating_mul(1000)
}

/// The other rows of `agents` the hub drops when it approves the machine
/// `agent_id` under `key`, by machine ID and key, when that machine waits
/// after a recovery: every other row under its machine ID, and every row
/// flagged as sharing a name that bears its hostname, compared as the hub
/// keys names, without case (decision 120; the hub's NFC step is left out,
/// as a name it reads otherwise only stays in a paused copy until the
/// resume). `None` when the row isn't listed or doesn't wait after a
/// recovery, which drops nothing else.
fn dropped_with(
    agents: &[HubAgentDto],
    agent_id: &str,
    key: &str,
) -> Option<Vec<(String, String)>> {
    let approved = agents
        .iter()
        .find(|row| row.machine_id == agent_id && row.key == key)
        .filter(|row| row.recovered)?;
    let name = approved.hostname.to_lowercase();
    Some(
        agents
            .iter()
            .filter(|row| row.machine_id != agent_id || row.key != key)
            .filter(|row| {
                row.machine_id == agent_id
                    || (row.shares_name && row.hostname.to_lowercase() == name)
            })
            .map(|row| (row.machine_id.clone(), row.key.clone()))
            .collect(),
    )
}

/// Marks the machine `agent_id` under `key` approved just now, by the
/// hub's clock as the row read it: its status begins at the row's now
/// (when it began and `seconds_ago` after), so how long ago the hub refused
/// a second computer still reads right. A `since` the page can't read is
/// kept as it is. Approved, it waits after a recovery no more, so its
/// flags go, as the hub lists it.
fn mark_approved(agents: &mut [HubAgentDto], agent_id: &str, key: &str) {
    for agent in agents
        .iter_mut()
        .filter(|agent| agent.machine_id == agent_id && agent.key == key)
    {
        let now = agent
            .since
            .parse::<jiff::Timestamp>()
            .ok()
            .and_then(|since| {
                let ago = i64::try_from(agent.seconds_ago).ok()?;
                since.checked_add(jiff::SignedDuration::from_secs(ago)).ok()
            });
        if let Some(now) = now {
            agent.since = now.to_string();
        }
        agent.status = AgentStatusDto::Approved;
        agent.seconds_ago = 0;
        agent.recovered = false;
        agent.shares_name = false;
        agent.shares_id = false;
        // The hub lists an approved machine with no lookalike.
        agent.looks_like = None;
    }
}

/// Whether the rows `a` and `b` read the same but for how long ago their
/// status began, which every read changes: `seconds_ago`, and `since`,
/// which the page doesn't show and an approval made on the page moves. When
/// the hub last refused a second computer reads as a time too, as a wait
/// does, so only whether it refused one counts. What a machine's person
/// said of the hub it left counts whole: it moves only when said again. A
/// hold after leaving counts by its end, not by how long it still runs.
fn reads_the_same(a: &HubAgentDto, b: &HubAgentDto) -> bool {
    let HubAgentDto {
        machine_id: agent_id,
        hostname,
        name_key: _,
        key,
        fingerprint,
        status,
        since: _,
        seconds_ago: _,
        looks_like,
        second_machine_at,
        old_hub_gone,
        held_after_leaving,
        refused_connection,
        recovered,
        shares_name,
        shares_id,
    } = a;
    *agent_id == b.machine_id
        && *hostname == b.hostname
        && *key == b.key
        && *fingerprint == b.fingerprint
        && *status == b.status
        && notes_the_same(looks_like.as_ref(), b.looks_like.as_ref())
        && second_machine_at.is_some() == b.second_machine_at.is_some()
        && said_the_same(old_hub_gone.as_ref(), b.old_hub_gone.as_ref())
        && held_after_leaving.as_ref().map(|held| &held.until)
            == b.held_after_leaving.as_ref().map(|held| &held.until)
        && *refused_connection == b.refused_connection
        && *recovered == b.recovered
        && *shares_name == b.shares_name
        && *shares_id == b.shares_id
}

/// Whether two rows say the same of a machine's old hub: how long the hub
/// still shows it moves at each read (#2078).
fn said_the_same(a: Option<&OldHubGoneDto>, b: Option<&OldHubGoneDto>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => {
            let OldHubGoneDto {
                fingerprint,
                stated_at,
                hold_until,
                shown_for: _,
            } = a;
            *fingerprint == b.fingerprint
                && *stated_at == b.stated_at
                && *hold_until == b.hold_until
        }
        (a, b) => a.is_none() && b.is_none(),
    }
}

/// How long until the first note that `agents` show ends, an old hub's or
/// a hold after leaving, when the page reads the list again to drop it;
/// none while none shows (#2078).
pub(crate) fn read_again_in(agents: &[HubAgentDto]) -> Option<Duration> {
    agents
        .iter()
        .flat_map(|row| {
            let said = row.old_hub_gone.as_ref().map(|said| said.shown_for);
            let held = row.held_after_leaving.as_ref().map(|held| held.held_for);
            said.into_iter().chain(held)
        })
        .min()
        .map(Duration::from_secs)
}

/// Whether two rows' notes name the same machine: the page shows only its
/// hostname, and when the other machine was last seen moves each time it
/// connects.
fn notes_the_same(a: Option<&LookalikeDto>, b: Option<&LookalikeDto>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            let LookalikeDto {
                machine_id: agent_id,
                hostname,
                last_seen: _,
            } = a;
            *agent_id == b.machine_id && *hostname == b.hostname
        }
        _ => false,
    }
}

/// What the review of approving `row` says first. A machine waiting after
/// a recovery (decision 185) wasn't paired here and never ran
/// `ladderback pair`, so its review names what it does show: its Pair with
/// a hub tab and `ladderback hub-status`.
pub(crate) fn review_body(row: &HubAgentDto) -> l10n::MessageId {
    if row.recovered {
        msg::UI_MACHINES_REVIEW_BODY_RECOVERED
    } else {
        msg::UI_MACHINES_REVIEW_BODY
    }
}

/// What the review of rejecting `row` while it waits says first. A machine
/// waiting after a recovery leaves no record when rejected, so it may wait
/// again while the recovery hold runs (decision 185).
pub(crate) fn reject_body(row: &HubAgentDto) -> l10n::MessageId {
    if row.recovered {
        msg::UI_MACHINES_REJECT_BODY_RECOVERED
    } else {
        msg::UI_MACHINES_REJECT_BODY
    }
}

/// The id of `row`'s button that does `action`, where focus returns when
/// its review is dismissed. Two machines may wait under one machine ID with
/// two keys, so the id takes both: each review returns to its own row's
/// button, and no id repeats on the page.
pub(crate) fn row_control_id(action: &str, row: &HubAgentDto) -> String {
    format!("machines-{action}-{}-{}", row.machine_id, row.key)
}

/// What a row's button does, which its name says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowAction {
    Approve,
    Reject,
    Remove,
}

/// The name of `row`'s button that does `action`, which its review's button
/// shares, beside the other `rows` of its table. A machine whose name or
/// machine ID another waiting machine shares is told apart by its key
/// fingerprint's first groups, as its Key cell shows them: as few as make
/// its name differ from every other row's of its hostname, at least one, so
/// no two controls in the Tab order share a name. A fingerprint the page
/// can't read gives no group, and the name is the hostname's alone.
pub(crate) fn action_words(row: &HubAgentDto, action: RowAction, rows: &[HubAgentDto]) -> Words {
    let hostname = ("hostname", MsgArg::Text(row.hostname.clone()));
    let (plain, keyed) = match action {
        RowAction::Approve => (
            msg::UI_MACHINES_APPROVE,
            Some((
                msg::UI_MACHINES_APPROVE_KEYED,
                msg::UI_MACHINES_APPROVE_KEYED_ID,
            )),
        ),
        RowAction::Reject => (
            msg::UI_MACHINES_REJECT,
            Some((
                msg::UI_MACHINES_REJECT_KEYED,
                msg::UI_MACHINES_REJECT_KEYED_ID,
            )),
        ),
        // An approved row shares nothing: its approval dropped the others.
        RowAction::Remove => (msg::UI_MACHINES_REMOVE, None),
    };
    let keyed = keyed
        .filter(|_| row.shares_name || row.shares_id)
        .and_then(|ids| told_apart(row, rows).map(|told| (ids, told)));
    match keyed {
        Some((
            (id, _),
            ToldApart {
                key,
                id_groups: None,
            },
        )) => Words {
            id,
            args: vec![hostname, ("key", MsgArg::Text(key))],
        },
        Some((
            (_, with_id),
            ToldApart {
                key,
                id_groups: Some(groups),
            },
        )) => Words {
            id: with_id,
            args: vec![
                hostname,
                ("key", MsgArg::Text(key)),
                ("id", MsgArg::Text(groups)),
            ],
        },
        None => Words {
            id: plain,
            args: vec![hostname],
        },
    }
}

/// What tells a flagged row's buttons apart from every other row's of its
/// name, by the hub's name key: the first groups of its key fingerprint,
/// and, when another row
/// has the very fingerprint, as a copy under another machine ID has, the
/// first groups of its machine ID too.
#[derive(Debug, PartialEq, Eq)]
struct ToldApart {
    key: String,
    id_groups: Option<String>,
}

/// The fewest first groups of `row`'s fingerprint, at least one, that no
/// other of `rows` under its name key begins with, joined as the
/// fingerprint writes them. Two rows that take as many groups each differ
/// in them, and two that take a different number differ in length, so no
/// two keyed names of one hostname are the same. Rows under one fingerprint
/// take it whole, and as few first groups of the machine ID as differ. None
/// when the fingerprint gives no group.
fn told_apart(row: &HubAgentDto, rows: &[HubAgentDto]) -> Option<ToldApart> {
    let groups = fingerprint::rules::groups(&row.fingerprint);
    if groups.is_empty() {
        return None;
    }
    let others: Vec<(&HubAgentDto, Vec<String>)> = rows
        .iter()
        .filter(|other| other.name_key == row.name_key)
        .filter(|other| !(other.machine_id == row.machine_id && other.key == row.key))
        .map(|other| (other, fingerprint::rules::groups(&other.fingerprint)))
        .collect();
    let (key, twins) = match fewest_apart(&groups, others.iter().map(|(_, theirs)| theirs)) {
        Some(key) => (key, None),
        None => {
            let twins = others
                .iter()
                .filter(|(_, theirs)| *theirs == groups)
                .map(|(other, _)| split_id(&other.machine_id));
            (groups.join("-"), Some(twins.collect::<Vec<_>>()))
        }
    };
    let id_groups = twins.map(|twins| {
        let own = split_id(&row.machine_id);
        fewest_apart(&own, twins.iter()).unwrap_or_else(|| own.join("-"))
    });
    Some(ToldApart { key, id_groups })
}

/// The groups of a machine ID, as its hyphens part them.
fn split_id(machine_id: &str) -> Vec<String> {
    machine_id.split('-').map(str::to_owned).collect()
}

/// The fewest first of `own` groups, at least one, that none of `others`
/// begins with, joined by hyphens; none when every group of `own` is
/// another's too.
fn fewest_apart<'a>(
    own: &[String],
    others: impl Iterator<Item = &'a Vec<String>> + Clone,
) -> Option<String> {
    (1..=own.len())
        .find(|n| {
            others
                .clone()
                .all(|theirs| theirs.get(..*n) != own.get(..*n))
        })
        .and_then(|n| own.get(..n))
        .map(|taken| taken.join("-"))
}

/// The notes in `row`'s Note column, in order: that it came back after the
/// recovery, that it shares its machine ID or its name, the machine its
/// hostname looks like, the second computer the hub refused under its ID
/// (decision 150), and the builds that don't read each other's messages
/// (#2031).
pub(crate) fn row_notes(row: &HubAgentDto) -> Vec<Words> {
    let bare = |id| Words { id, args: vec![] };
    [
        row.recovered.then(|| bare(msg::UI_MACHINES_RECOVERED)),
        row.shares_id.then(|| bare(msg::UI_MACHINES_SHARES_ID)),
        row.shares_name.then(|| bare(msg::UI_MACHINES_SHARES_NAME)),
        row.looks_like.as_ref().map(|like| Words {
            id: msg::UI_MACHINES_LOOKS_LIKE,
            args: vec![("hostname", MsgArg::Text(like.hostname.clone()))],
        }),
        second_computer(row),
        row.refused_connection
            .as_ref()
            .map(|refused| crate::dashboard::refused_connection_words(&row.hostname, refused)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The warnings the review of approving `row` shows after its fingerprint,
/// in order: that another machine waits under its machine ID, that another
/// has its name, and the machine its hostname looks like.
pub(crate) fn review_warnings(row: &HubAgentDto) -> Vec<Words> {
    [
        row.shares_id.then(|| Words {
            id: msg::UI_MACHINES_REVIEW_SHARES_ID,
            args: vec![("hostname", MsgArg::Text(row.hostname.clone()))],
        }),
        row.shares_name.then(|| Words {
            id: msg::UI_MACHINES_REVIEW_SHARES_NAME,
            args: vec![],
        }),
        // A machine back after the recovery was never paired here, so its
        // warning doesn't say to check the pairing.
        row.looks_like.as_ref().map(|like| Words {
            id: if row.recovered {
                msg::UI_MACHINES_REVIEW_LOOKALIKE_RECOVERED
            } else {
                msg::UI_MACHINES_REVIEW_LOOKALIKE
            },
            args: vec![("hostname", MsgArg::Text(like.hostname.clone()))],
        }),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// What the row's note says of the second computer the hub last refused
/// under its machine ID (decision 150): that the hub refused it, how long
/// ago, and that the ways back are in the warning about the machine above
/// the tables. `None` when the hub refused none. A time the page can't read
/// still flags the machine, without how long ago: the flag is what the
/// person mustn't miss.
pub(crate) fn second_computer(row: &HubAgentDto) -> Option<Words> {
    let at = row.second_machine_at.as_deref()?;
    let hostname = ("hostname", MsgArg::Text(row.hostname.clone()));
    Some(match refused_seconds_ago(row, at) {
        Some(seconds) => Words {
            id: msg::UI_MACHINES_SECOND_COMPUTER,
            args: vec![
                hostname,
                ("duration", MsgArg::DurationMs(shown_ms(seconds))),
            ],
        },
        None => Words {
            id: msg::UI_MACHINES_SECOND_COMPUTER_UNTIMED,
            args: vec![hostname],
        },
    })
}

/// The arguments of a refusal the hub sent of a machine on the tab, each
/// instant the hub sent without a zone read in the `viewer`'s zone, as the
/// tab writes its other times: the hub can't know the zone of the browser
/// that asked. An approval refused `waiting-name-taken` names when the
/// machine holding the name was last seen.
pub(crate) fn in_viewer_zone(
    args: Vec<(String, MsgArg)>,
    viewer: Option<&IanaZone>,
) -> Vec<(String, MsgArg)> {
    args.into_iter()
        .map(|(name, arg)| match arg {
            MsgArg::Timestamp { utc_ms, zone: None } => (
                name,
                MsgArg::Timestamp {
                    utc_ms,
                    zone: viewer.cloned(),
                },
            ),
            arg => (name, arg),
        })
        .collect()
}

/// What the row's note says of the hub its machine left, while the hub
/// shows it (#2078): that the machine's person said that hub, named by its
/// fingerprint when the machine could say it, is gone for good and that no
/// other machine still maintains under its leases, when they said so and
/// when the hold it ended would have run out, both by the machine's clock,
/// in the `viewer`'s zone. A hold whose end the page can't read reads as one
/// that couldn't be read. `None` when the machine said nothing, or the hub's
/// time of the statement can't be read, which no hub sends.
pub(crate) fn old_hub_gone(row: &HubAgentDto, viewer: Option<&IanaZone>) -> Option<Words> {
    let said = row.old_hub_gone.as_ref()?;
    let instant = |at: &str| {
        let utc_ms = at.parse::<jiff::Timestamp>().ok()?.as_millisecond();
        Some(MsgArg::Timestamp {
            utc_ms,
            zone: viewer.cloned(),
        })
    };
    let at = instant(&said.stated_at)?;
    let until = said.hold_until.as_deref().and_then(instant);
    let case = match (&said.fingerprint, &until) {
        (Some(_), Some(_)) => "named-ended",
        (Some(_), None) => "named",
        (None, Some(_)) => "ended",
        (None, None) => "neither",
    };
    let mut args = vec![
        ("hostname", MsgArg::Text(row.hostname.clone())),
        ("case", MsgArg::Text(case.to_owned())),
        ("at", at),
    ];
    if let Some(hub) = &said.fingerprint {
        args.push(("hub", MsgArg::Text(hub.clone())));
    }
    if let Some(until) = until {
        args.push(("until", until));
    }
    Some(Words {
        id: msg::UI_MACHINES_OLD_HUB_GONE,
        args,
    })
}

/// What the row's note says of the hold after leaving its machine told the
/// hub of, while it runs (#2078): that the machine left its previous hub
/// and is held until when, by the hub's clock in the `viewer`'s zone, and
/// what the hub doesn't maintain until then. `None` when no hold runs, or
/// its end can't be read, which no hub sends.
pub(crate) fn held_after_leaving(row: &HubAgentDto, viewer: Option<&IanaZone>) -> Option<Words> {
    let held = row.held_after_leaving.as_ref()?;
    let utc_ms = held.until.parse::<jiff::Timestamp>().ok()?.as_millisecond();
    Some(Words {
        id: msg::UI_MACHINES_HELD_AFTER_LEAVING,
        args: vec![
            ("hostname", MsgArg::Text(row.hostname.clone())),
            (
                "until",
                MsgArg::Timestamp {
                    utc_ms,
                    zone: viewer.cloned(),
                },
            ),
        ],
    })
}

/// The warning above the tables for one machine the hub refused a second
/// computer for: its words, which name the machine and end where the
/// command is to be typed, and that command's words, each kept whole on a
/// line (decision 150).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WaysBack {
    pub(crate) words: Words,
    pub(crate) command: Vec<String>,
}

/// The warnings for the machines of `rows` the hub refused a second
/// computer for, in their order: the page gives the waiting machines', then
/// the approved ones', as its tables stand.
pub(crate) fn ways_back<'a>(rows: impl IntoIterator<Item = &'a HubAgentDto>) -> Vec<WaysBack> {
    rows.into_iter()
        .filter(|row| row.second_machine_at.is_some())
        .map(|row| WaysBack {
            words: Words {
                id: msg::UI_MACHINES_SECOND_COMPUTER_WAYS_BACK,
                args: vec![("hostname", MsgArg::Text(row.hostname.clone()))],
            },
            command: forget_command(&row.hostname),
        })
        .collect()
}

/// The command that forgets the computer the hub took as `hostname`, word
/// by word, as a POSIX shell reads it: a hostname of anything but ASCII
/// letters, digits, dots, hyphens and underscores (a Mac's "Demo's MacBook
/// Pro") is quoted, and one that starts with a hyphen is joined to the
/// option, so it isn't read as an option itself. Quoted here rather than
/// by `shell_words`, as the daemon quotes, since the web UI doesn't depend
/// on it for one rule.
fn forget_command(hostname: &str) -> Vec<String> {
    let plain = hostname
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    let quoted = if plain {
        hostname.to_owned()
    } else {
        format!("'{}'", hostname.replace('\'', r"'\''"))
    };
    let mut command = vec!["ladderback".to_owned(), "pairing-token".to_owned()];
    if hostname.starts_with('-') {
        command.push(format!("--forget-computer={quoted}"));
    } else {
        command.extend(["--forget-computer".to_owned(), quoted]);
    }
    command
}

/// How many whole seconds before the hub's latest read of `row` the hub
/// refused a second computer, `at` (RFC 3339), by the hub's clock, as the
/// row's other times: its now is when the row's status began and
/// `seconds_ago` after, so a browser whose clock is wrong reads it right. A
/// refusal after that now, by a clock set back, was none ago. `None` when
/// either time can't be read or the hub's now is out of range.
fn refused_seconds_ago(row: &HubAgentDto, at: &str) -> Option<u64> {
    let at = at.parse::<jiff::Timestamp>().ok()?.as_millisecond();
    let since = row.since.parse::<jiff::Timestamp>().ok()?.as_millisecond();
    let now = i64::try_from(row.seconds_ago)
        .ok()?
        .checked_mul(1000)?
        .checked_add(since)?;
    Some(u64::try_from(now.saturating_sub(at) / 1000).unwrap_or(0))
}

/// The hostnames of the machines in `now` the hub refused a second computer
/// for that `before` didn't flag, in `now`'s order: what the page says when
/// a read brings in a warning (the warning is no live region). A later
/// refusal for a machine already flagged brings no new warning, so isn't
/// said again.
pub(crate) fn newly_refused(before: &[HubAgentDto], now: &[HubAgentDto]) -> Vec<String> {
    now.iter()
        .filter(|row| row.second_machine_at.is_some())
        .filter(|row| {
            !before
                .iter()
                .any(|was| was.machine_id == row.machine_id && was.second_machine_at.is_some())
        })
        .map(|row| row.hostname.clone())
        .collect()
}

/// What a read says of the notes of `now` that `before` didn't show
/// (#2078, A3): for each machine in its order, its old hub's note when its
/// person's statement is new to the page, then its hold after leaving when
/// the machine newly is held, each as the row's note says it, its times in
/// the `viewer`'s zone. A note that only ran on, or a hold whose end only
/// moved, says nothing.
pub(crate) fn newly_noted(
    before: &[HubAgentDto],
    now: &[HubAgentDto],
    viewer: Option<&IanaZone>,
) -> Vec<Words> {
    let mut said = Vec::new();
    for row in now {
        let was = before.iter().find(|was| was.machine_id == row.machine_id);
        let statement = was.and_then(|was| was.old_hub_gone.as_ref());
        if row.old_hub_gone.is_some()
            && !said_the_same(statement, row.old_hub_gone.as_ref())
            && let Some(words) = old_hub_gone(row, viewer)
        {
            said.push(words);
        }
        if row.held_after_leaving.is_some()
            && was.is_none_or(|was| was.held_after_leaving.is_none())
            && let Some(words) = held_after_leaving(row, viewer)
        {
            said.push(words);
        }
    }
    said
}

/// How many changes `agents` and `state` hold that `held` doesn't: each
/// machine whose row reads otherwise or went, each that came, and one when
/// whether a read has answered changed.
fn changes_since(held: &Held, agents: &[HubAgentDto], state: State) -> usize {
    let changed_or_gone = held
        .agents
        .iter()
        .filter(|before| !agents.iter().any(|now| reads_the_same(before, now)))
        .count();
    let came = agents
        .iter()
        .filter(|now| {
            !held
                .agents
                .iter()
                .any(|before| before.machine_id == now.machine_id)
        })
        .count();
    changed_or_gone
        .saturating_add(came)
        .saturating_add(usize::from(state != held.state))
}

/// How many machines of `agents` wait for approval that didn't in `held`.
fn started_waiting(held: &[HubAgentDto], agents: &[HubAgentDto]) -> usize {
    let waiting = |agent: &HubAgentDto| agent.status == AgentStatusDto::Pending;
    agents
        .iter()
        .filter(|now| waiting(now))
        .filter(|now| {
            !held
                .iter()
                .any(|before| before.machine_id == now.machine_id && waiting(before))
        })
        .count()
}

/// What the Machines tab does on hearing an event of the hub's (#569).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    /// Nothing its lists show changed.
    Nothing,
    /// A machine was approved or removed, the hub kept something it said
    /// that its note shows, or its refused connection changed (#2031): the
    /// lists are read again.
    ReadAgain,
    /// The machine named here started waiting for approval: the lists are
    /// read again, and the page says so politely while it isn't paused.
    Waiting(String),
}

/// What the Machines tab does on hearing `event`.
pub(crate) fn heard(event: &UiEvent) -> Heard {
    match event {
        UiEvent::MachinePending { hostname, .. } => Heard::Waiting(hostname.clone()),
        UiEvent::MachineApproved { .. }
        | UiEvent::MachineRemoved { .. }
        | UiEvent::MachineNoted { .. }
        | UiEvent::MachineRefused { .. } => Heard::ReadAgain,
        _ => Heard::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use l10n::Localizer;

    use super::*;
    use crate::routes::text_with;

    fn agent(hostname: &str, status: AgentStatusDto, seconds_ago: u64) -> HubAgentDto {
        HubAgentDto {
            machine_id: format!("agent-{hostname}"),
            hostname: hostname.to_owned(),
            name_key: hostname.to_lowercase(),
            key: format!("key-{hostname}"),
            fingerprint: format!("fingerprint-{hostname}"),
            status,
            since: "2026-11-21T10:00:00Z".to_owned(),
            seconds_ago,
            looks_like: None,
            second_machine_at: None,
            old_hub_gone: None,
            held_after_leaving: None,
            refused_connection: None,
            recovered: false,
            shares_name: false,
            shares_id: false,
        }
    }

    /// Lists that answered with `agents`.
    fn listed(agents: Vec<HubAgentDto>) -> Listed {
        let listed = Listed::new();
        listed.agents.set(agents);
        listed.state.set(State::Ready);
        listed
    }

    fn hostnames(listed: Listed, status: AgentStatusDto) -> Vec<String> {
        listed
            .of(status)
            .get_untracked()
            .into_iter()
            .map(|agent| agent.hostname)
            .collect()
    }

    /// A machine that starts waiting is read and said by its hostname, an
    /// approval is read, and nothing else changes the lists: a report, a
    /// machine's connection or an operation's events.
    #[test]
    fn a_machine_starting_to_wait_is_read_and_said_and_an_approval_is_read() {
        let at = || "2026-11-21T10:00:00Z".to_owned();
        let pending = UiEvent::MachinePending {
            machine: "agent-demo-laptop".to_owned(),
            hostname: "demo-laptop".to_owned(),
            token: Some("3F9A8B21".to_owned()),
            at: at(),
        };
        assert_eq!(heard(&pending), Heard::Waiting("demo-laptop".to_owned()));
        let approved = UiEvent::MachineApproved {
            machine: "agent-demo-laptop".to_owned(),
            hostname: "demo-laptop".to_owned(),
            at: at(),
        };
        assert_eq!(heard(&approved), Heard::ReadAgain);
        let removed = UiEvent::MachineRemoved {
            machine: "agent-demo-laptop".to_owned(),
            hostname: "demo-laptop".to_owned(),
            at: at(),
        };
        assert_eq!(heard(&removed), Heard::ReadAgain);
        // #2031: a refusal that starts, changes or clears shows on the row.
        let refused = UiEvent::MachineRefused {
            machine: "agent-demo-laptop".to_owned(),
        };
        assert_eq!(heard(&refused), Heard::ReadAgain);
        for other in [
            UiEvent::MachineReported {
                machine: "agent-demo-laptop".to_owned(),
                operation: "op-1".to_owned(),
                outcome: api::MachineOutcomeDto::Running,
            },
            UiEvent::MachineOnline {
                machine: "agent-demo-laptop".to_owned(),
                at: at(),
            },
            UiEvent::MachineOffline {
                machine: "agent-demo-laptop".to_owned(),
                at: at(),
            },
        ] {
            assert_eq!(heard(&other), Heard::Nothing, "{other:?}");
        }
    }

    /// The words' text, isolation marks aside.
    fn said(words: &Words) -> String {
        text_with(&Localizer::new(&[]), words.id, &words.args).replace(['\u{2066}', '\u{2069}'], "")
    }

    #[test]
    fn unanswered_reads_wait_only_until_a_first_answer() {
        for state in [State::Loading, State::Unreachable, State::Ready] {
            let old = agent("old", AgentStatusDto::Pending, 5);
            let listed = listed(vec![old.clone()]);
            listed.state.set(state);
            let waiting = listed.land(None);
            assert_eq!(waiting, state != State::Ready);
            assert_eq!(
                listed.state.get_untracked(),
                if state == State::Ready {
                    State::Ready
                } else {
                    State::Unreachable
                }
            );
            assert_eq!(listed.agents.get_untracked(), vec![old]);
        }
    }

    #[test]
    fn answered_reads_replace_rows_and_stop_waiting_in_every_state() {
        for state in [State::Loading, State::Unreachable, State::Ready] {
            let listed = listed(vec![agent("old", AgentStatusDto::Pending, 5)]);
            listed.state.set(state);
            let new = agent("new", AgentStatusDto::Approved, 1);
            assert!(!listed.land(Some(vec![new.clone()])));
            assert_eq!(listed.state.get_untracked(), State::Ready);
            assert_eq!(listed.agents.get_untracked(), vec![new]);
        }
    }

    #[test]
    fn reads_after_the_list_is_disposed_do_not_wait() {
        let owner = Owner::new();
        let listed = owner.with(Listed::new);
        owner.cleanup();
        assert!(!listed.land(None));
        assert!(!listed.land(Some(vec![agent("new", AgentStatusDto::Pending, 1)])));
    }

    #[test]
    fn lists_not_paused_show_each_read_by_status() {
        let listed = listed(vec![
            agent("demo-laptop", AgentStatusDto::Pending, 5),
            agent("demo-macbook", AgentStatusDto::Approved, 60),
        ]);
        assert!(!listed.paused());
        assert!(!listed.paused_untracked());
        assert_eq!(hostnames(listed, AgentStatusDto::Pending), ["demo-laptop"]);
        assert_eq!(
            hostnames(listed, AgentStatusDto::Approved),
            ["demo-macbook"]
        );
        listed
            .agents
            .set(vec![agent("demo-desktop", AgentStatusDto::Pending, 1)]);
        listed.state.set(State::Unreachable);
        assert_eq!(hostnames(listed, AgentStatusDto::Pending), ["demo-desktop"]);
        assert_eq!(listed.shown_state().get_untracked(), State::Unreachable);
        assert_eq!(listed.pending(), 0);
    }

    #[test]
    fn paused_lists_show_the_rows_and_waits_of_the_press() {
        let listed = listed(vec![agent("demo-laptop", AgentStatusDto::Pending, 5)]);
        listed.pause();
        assert!(listed.paused());
        assert!(listed.paused_untracked());
        listed.agents.set(vec![
            agent("demo-laptop", AgentStatusDto::Pending, 10),
            agent("demo-desktop", AgentStatusDto::Pending, 1),
        ]);
        listed.state.set(State::Unreachable);
        let shown = listed.of(AgentStatusDto::Pending).get_untracked();
        assert_eq!(shown, [agent("demo-laptop", AgentStatusDto::Pending, 5)]);
        assert_eq!(listed.shown_state().get_untracked(), State::Ready);
    }

    #[test]
    fn a_second_pause_keeps_the_first_copy() {
        let listed = listed(vec![agent("demo-laptop", AgentStatusDto::Pending, 5)]);
        listed.pause();
        listed.agents.set(Vec::new());
        listed.pause();
        assert_eq!(hostnames(listed, AgentStatusDto::Pending), ["demo-laptop"]);
    }

    #[test]
    fn resuming_shows_the_latest_list_at_once_and_counts_who_started_waiting() {
        let listed = listed(vec![agent("demo-laptop", AgentStatusDto::Pending, 5)]);
        listed.pause();
        listed.agents.set(vec![
            agent("demo-laptop", AgentStatusDto::Pending, 10),
            agent("demo-desktop", AgentStatusDto::Pending, 1),
        ]);
        let words = listed.resume();
        assert!(!listed.paused());
        assert_eq!(
            hostnames(listed, AgentStatusDto::Pending),
            ["demo-laptop", "demo-desktop"]
        );
        assert_eq!(
            said(&words),
            "Live updates are on again. One machine started waiting while they were paused."
        );
    }

    #[test]
    fn a_resume_with_nobody_new_says_so() {
        let listed = listed(vec![agent("demo-laptop", AgentStatusDto::Pending, 5)]);
        listed.pause();
        listed.agents.set(Vec::new());
        assert_eq!(
            said(&listed.resume()),
            "Live updates are on again. No machine started waiting while they were paused."
        );
    }

    #[test]
    fn only_a_machine_newly_waiting_counts_as_started() {
        let laptop = agent("demo-laptop", AgentStatusDto::Pending, 5);
        let desktop = agent("demo-desktop", AgentStatusDto::Approved, 5);
        let held = [laptop.clone(), desktop.clone()];
        // Still waiting, waiting again after its approval, newly approved,
        // and newly waiting.
        let mut again = desktop;
        again.status = AgentStatusDto::Pending;
        let now = [
            laptop,
            again,
            agent("demo-tower", AgentStatusDto::Approved, 1),
            agent("demo-mini", AgentStatusDto::Pending, 1),
            agent("demo-nas", AgentStatusDto::Pending, 1),
        ];
        assert_eq!(started_waiting(&held, &now), 3);
        assert_eq!(started_waiting(&now, &now), 0);
    }

    #[test]
    fn the_banner_counts_rows_that_came_went_or_changed_not_ones_that_only_aged() {
        let laptop = agent("demo-laptop", AgentStatusDto::Pending, 5);
        let macbook = agent("demo-macbook", AgentStatusDto::Approved, 60);
        let held = Held {
            agents: vec![laptop.clone(), macbook.clone()],
            state: State::Ready,
        };
        let mut aged = laptop.clone();
        aged.seconds_ago = 30;
        aged.since = "2026-11-21T10:00:05Z".to_owned();
        assert_eq!(
            changes_since(&held, &[aged, macbook.clone()], State::Ready),
            0
        );
        assert_eq!(
            changes_since(
                &held,
                &[laptop.clone(), macbook.clone()],
                State::Unreachable
            ),
            1
        );
        assert_eq!(
            changes_since(&held, std::slice::from_ref(&laptop), State::Ready),
            1
        );
        let desktop = agent("demo-desktop", AgentStatusDto::Pending, 1);
        assert_eq!(
            changes_since(
                &held,
                &[laptop.clone(), macbook.clone(), desktop],
                State::Ready
            ),
            1
        );
        let changes: [fn(&mut HubAgentDto); 7] = [
            |row| row.hostname = "demo-laptop-2".to_owned(),
            |row| row.key = "key-other".to_owned(),
            |row| row.fingerprint = "fingerprint-other".to_owned(),
            |row| row.status = AgentStatusDto::Approved,
            |row| {
                row.looks_like = Some(LookalikeDto {
                    machine_id: "agent-demo-macbook".to_owned(),
                    hostname: "demo-macbook".to_owned(),
                    last_seen: "2026-11-21T09:00:00Z".to_owned(),
                });
            },
            |row| row.second_machine_at = Some("2026-11-21T09:00:00Z".to_owned()),
            |row| {
                row.old_hub_gone = Some(api::OldHubGoneDto {
                    fingerprint: None,
                    stated_at: "2026-11-01T12:00:00Z".to_owned(),
                    hold_until: None,
                    shown_for: 3_600,
                });
            },
        ];
        for change in changes {
            let mut changed = laptop.clone();
            change(&mut changed);
            assert_eq!(
                changes_since(&held, &[changed, macbook.clone()], State::Ready),
                1
            );
        }
        let mut seen_again = laptop.clone();
        seen_again.looks_like = Some(LookalikeDto {
            machine_id: "agent-demo-macbook".to_owned(),
            hostname: "demo-macbook".to_owned(),
            last_seen: "2026-11-21T09:00:00Z".to_owned(),
        });
        let noted = Held {
            agents: vec![seen_again.clone(), macbook.clone()],
            state: State::Ready,
        };
        if let Some(like) = seen_again.looks_like.as_mut() {
            like.last_seen = "2026-11-21T10:30:00Z".to_owned();
        }
        assert_eq!(
            changes_since(&noted, &[seen_again.clone(), macbook.clone()], State::Ready),
            0
        );
        if let Some(like) = seen_again.looks_like.as_mut() {
            like.machine_id = "agent-other".to_owned();
        }
        assert_eq!(
            changes_since(&noted, &[seen_again, macbook.clone()], State::Ready),
            1
        );
        let mut renamed = laptop;
        renamed.machine_id = "agent-other".to_owned();
        assert_eq!(changes_since(&held, &[renamed, macbook], State::Ready), 2);
    }

    /// A second refusal under a machine ID already flagged moves only when
    /// the hub last refused one, which reads as a time, as a wait does: the
    /// row reads the same.
    #[test]
    fn a_later_refusal_of_a_second_computer_is_no_change_to_count() {
        let mut flagged = agent("demo-laptop", AgentStatusDto::Approved, 60);
        flagged.second_machine_at = Some("2026-11-21T09:00:00Z".to_owned());
        let held = Held {
            agents: vec![flagged.clone()],
            state: State::Ready,
        };
        flagged.second_machine_at = Some("2026-11-21T10:00:30Z".to_owned());
        assert_eq!(changes_since(&held, &[flagged.clone()], State::Ready), 0);
        flagged.second_machine_at = None;
        assert_eq!(changes_since(&held, &[flagged], State::Ready), 1);
    }

    /// The machine `demo-laptop`, whose person said the hub it left, named
    /// by `fingerprint`, is gone, with the hold it ended running `until`.
    fn said_gone(fingerprint: Option<&str>, until: Option<&str>) -> HubAgentDto {
        let mut row = agent("demo-laptop", AgentStatusDto::Approved, 60);
        row.old_hub_gone = Some(api::OldHubGoneDto {
            fingerprint: fingerprint.map(str::to_owned),
            stated_at: "2026-11-01T12:00:00Z".to_owned(),
            hold_until: until.map(str::to_owned),
            shown_for: 3_600,
        });
        row
    }

    /// What a machine's person said of its old hub counts as a change only
    /// when something said changes: not when the hub shows it for less
    /// time (#2078).
    #[test]
    fn a_statement_that_only_aged_is_no_change_and_one_said_otherwise_is() {
        let said = said_gone(Some("K7QX"), Some("2026-11-08T13:00:00Z"));
        let held = Held {
            agents: vec![said.clone()],
            state: State::Ready,
        };
        let mut aged = said.clone();
        if let Some(statement) = aged.old_hub_gone.as_mut() {
            statement.shown_for = 60;
        }
        assert_eq!(changes_since(&held, &[aged], State::Ready), 0);
        let changes: [fn(&mut api::OldHubGoneDto); 3] = [
            |said| said.fingerprint = None,
            |said| said.stated_at = "2026-11-02T12:00:00Z".to_owned(),
            |said| said.hold_until = None,
        ];
        for change in changes {
            let mut changed = said.clone();
            if let Some(statement) = changed.old_hub_gone.as_mut() {
                change(statement);
            }
            assert_eq!(changes_since(&held, &[changed], State::Ready), 1);
        }
    }

    /// The page reads the list again when the first note it shows of an old
    /// hub ends, and not for a row with none (#2078).
    #[test]
    fn the_list_is_read_again_when_the_first_old_hub_note_ends() {
        let none = agent("demo-desktop", AgentStatusDto::Approved, 60);
        assert_eq!(read_again_in(std::slice::from_ref(&none)), None);
        let later = said_gone(None, None);
        let mut sooner = said_gone(None, None);
        sooner.hostname = "demo-macbook".to_owned();
        if let Some(statement) = sooner.old_hub_gone.as_mut() {
            statement.shown_for = 90;
        }
        assert_eq!(
            read_again_in(&[none, later, sooner]),
            Some(std::time::Duration::from_secs(90))
        );
    }

    #[test]
    fn a_machine_noted_by_the_hub_is_read_again() {
        let noted = UiEvent::MachineNoted {
            machine: "agent-demo-laptop".to_owned(),
        };
        assert_eq!(heard(&noted), Heard::ReadAgain);
    }

    const STATED_MS: i64 = 1_793_534_400_000;
    const UNTIL_MS: i64 = 1_794_142_800_000;

    /// The note's words: the hostname, which of its four sentences, then
    /// when it was said, the hub's fingerprint and the hold's end, each in
    /// the viewer's zone, as far as the machine said them.
    fn gone_words(
        case: &str,
        hub: Option<&str>,
        until: Option<i64>,
    ) -> Vec<(&'static str, MsgArg)> {
        let zone = IanaZone::new("Europe/Berlin").ok();
        let mut args = vec![
            ("hostname", MsgArg::Text("demo-laptop".to_owned())),
            ("case", MsgArg::Text(case.to_owned())),
            (
                "at",
                MsgArg::Timestamp {
                    utc_ms: STATED_MS,
                    zone: zone.clone(),
                },
            ),
        ];
        if let Some(hub) = hub {
            args.push(("hub", MsgArg::Text(hub.to_owned())));
        }
        if let Some(utc_ms) = until {
            args.push(("until", MsgArg::Timestamp { utc_ms, zone }));
        }
        args
    }

    /// The note names the hub by its fingerprint and the hold's end when the
    /// machine said them, each time by the machine's clock in the viewer's
    /// zone; an end the page can't read reads as a hold that couldn't be
    /// read, never as none said.
    #[test]
    fn a_machines_old_hub_gone_reads_what_its_person_said() {
        let zone = IanaZone::new("Europe/Berlin").ok();
        let hub = "K7QX-2M4P-9RTV-HC3W-8NJD";
        let until = "2026-11-08T13:00:00Z";
        for (row, case, named, ends) in [
            (
                said_gone(Some(hub), Some(until)),
                "named-ended",
                Some(hub),
                Some(UNTIL_MS),
            ),
            (said_gone(Some(hub), None), "named", Some(hub), None),
            (said_gone(None, Some(until)), "ended", None, Some(UNTIL_MS)),
            (said_gone(None, None), "neither", None, None),
            (said_gone(None, Some("next week")), "neither", None, None),
        ] {
            let words = old_hub_gone(&row, zone.as_ref());
            assert_eq!(
                words.as_ref().map(|words| words.id.as_str()),
                Some("ui-machines-old-hub-gone"),
                "{case}"
            );
            assert_eq!(
                words.map(|words| words.args),
                Some(gone_words(case, named, ends)),
                "{case}"
            );
        }
    }

    #[test]
    fn a_machine_whose_person_said_nothing_of_its_old_hub_notes_nothing() {
        let row = agent("demo-laptop", AgentStatusDto::Approved, 60);
        assert_eq!(old_hub_gone(&row, None), None);
        let mut unread = said_gone(None, None);
        if let Some(said) = unread.old_hub_gone.as_mut() {
            said.stated_at = "a while ago".to_owned();
        }
        assert_eq!(old_hub_gone(&unread, None), None);
    }

    /// The machine `demo-laptop`, held after leaving its previous hub until
    /// `until` by the hub's clock, `held_for` seconds after the list's read.
    fn held(until: &str, held_for: u64) -> HubAgentDto {
        let mut row = agent("demo-laptop", AgentStatusDto::Pending, 60);
        row.held_after_leaving = Some(api::HeldAfterLeavingDto {
            until: until.to_owned(),
            held_for,
        });
        row
    }

    /// A hold that only ran on is no change to count, and one whose end
    /// moved is (#2078).
    #[test]
    fn a_hold_that_only_ran_on_is_no_change_and_one_ending_otherwise_is() {
        let kept = held("2026-11-08T13:00:00Z", 3_600);
        let before = Held {
            agents: vec![kept],
            state: State::Ready,
        };
        let ran_on = held("2026-11-08T13:00:00Z", 60);
        assert_eq!(changes_since(&before, &[ran_on], State::Ready), 0);
        let extended = held("2026-11-09T13:00:00Z", 90_000);
        assert_eq!(changes_since(&before, &[extended], State::Ready), 1);
        let ended = agent("demo-laptop", AgentStatusDto::Pending, 60);
        assert_eq!(changes_since(&before, &[ended], State::Ready), 1);
    }

    /// The page reads the list again when the first note it shows ends,
    /// a hold's or an old hub's, whichever ends sooner (#2078).
    #[test]
    fn the_list_is_read_again_when_the_first_hold_or_old_hub_note_ends() {
        let mut said = said_gone(None, None);
        said.hostname = "demo-macbook".to_owned();
        let hold = held("2026-11-08T13:00:00Z", 90);
        assert_eq!(
            read_again_in(&[said.clone(), hold]),
            Some(std::time::Duration::from_secs(90))
        );
        let later = held("2026-11-08T13:00:00Z", 7_200);
        assert_eq!(
            read_again_in(&[said, later.clone()]),
            Some(std::time::Duration::from_secs(3_600))
        );
        assert_eq!(
            read_again_in(std::slice::from_ref(&later)),
            Some(std::time::Duration::from_secs(7_200))
        );
    }

    /// An approval of a waiting machine refused because a registered
    /// machine holds its name reads in words of its own, never pairing's
    /// advice: it names the holder and when it was last seen, written as a
    /// date in the viewer's zone, not the hub's milliseconds, and says to
    /// reject this one or remove the holder first. An instant the hub sent
    /// with a zone keeps it.
    #[test]
    fn a_waiting_machine_whose_name_is_taken_reads_who_holds_it_and_what_to_do() {
        let zone = IanaZone::new("Europe/Berlin").ok();
        let utc = IanaZone::new("UTC").ok();
        let args = in_viewer_zone(
            vec![
                ("holder".to_owned(), MsgArg::Text("demo-laptop".to_owned())),
                (
                    "last_seen".to_owned(),
                    MsgArg::Timestamp {
                        utc_ms: UNTIL_MS,
                        zone: None,
                    },
                ),
                (
                    "other".to_owned(),
                    MsgArg::Timestamp {
                        utc_ms: UNTIL_MS,
                        zone: utc.clone(),
                    },
                ),
            ],
            zone.as_ref(),
        );
        assert_eq!(
            args,
            [
                ("holder".to_owned(), MsgArg::Text("demo-laptop".to_owned())),
                (
                    "last_seen".to_owned(),
                    MsgArg::Timestamp {
                        utc_ms: UNTIL_MS,
                        zone: zone.clone(),
                    },
                ),
                (
                    "other".to_owned(),
                    MsgArg::Timestamp {
                        utc_ms: UNTIL_MS,
                        zone: utc,
                    },
                ),
            ]
        );
        let shown = crate::routes::refusal(
            &Localizer::new(&[]),
            api::ErrorCode::WaitingNameTaken,
            args.get(..2).unwrap_or_default(),
            None,
        )
        .replace(['\u{2066}', '\u{2069}'], "");
        for said in [
            "already has a machine named demo-laptop, last seen",
            "2026",
            "reject this one",
            "remove demo-laptop on this page first, then approve this one",
        ] {
            assert!(shown.contains(said), "{said}: {shown}");
        }
        assert!(!shown.contains(&UNTIL_MS.to_string()), "{shown}");
        assert!(!shown.contains("--hostname"), "{shown}");
    }

    /// The note names the machine and when its hold ends, by the hub's
    /// clock in the viewer's zone; a machine with no hold notes none, and
    /// neither does an end the page can't read, which no hub sends.
    #[test]
    fn a_held_machine_reads_until_when() {
        let zone = IanaZone::new("Europe/Berlin").ok();
        let words = held_after_leaving(&held("2026-11-08T13:00:00Z", 60), zone.as_ref());
        assert_eq!(
            words.as_ref().map(|words| words.id.as_str()),
            Some("ui-machines-held-after-leaving")
        );
        assert_eq!(
            words.map(|words| words.args),
            Some(vec![
                ("hostname", MsgArg::Text("demo-laptop".to_owned())),
                (
                    "until",
                    MsgArg::Timestamp {
                        utc_ms: UNTIL_MS,
                        zone,
                    }
                ),
            ])
        );
        let free = agent("demo-laptop", AgentStatusDto::Pending, 60);
        assert_eq!(held_after_leaving(&free, None), None);
        assert_eq!(held_after_leaving(&held("next week", 60), None), None);
    }

    /// The machine `demo-laptop`, approved at 10:00:00 and read
    /// `seconds_ago` later, under whose ID the hub last refused a second
    /// computer `at`.
    fn refused(seconds_ago: u64, at: Option<&str>) -> HubAgentDto {
        let mut row = agent("demo-laptop", AgentStatusDto::Approved, seconds_ago);
        row.second_machine_at = at.map(str::to_owned);
        row
    }

    /// What the note says after how long ago: where the ways back are.
    const POINTER: &str = "Its warning above the tables says what to do.";

    /// How long ago is the hub's: from when the row's status began and how
    /// long ago that was, never the browser's clock, in whole seconds as the
    /// row's other times.
    #[test]
    fn a_refused_second_computer_reads_how_long_ago_by_the_hubs_clock() {
        // The hub's now is 10:00:00 and 600 s: 10:10:00.
        let note = second_computer(&refused(600, Some("2026-11-21T10:05:00.400Z")));
        assert_eq!(
            note.as_ref().map(said),
            Some(format!(
                "The hub refused another computer as demo-laptop 4 min 59 s ago. {POINTER}"
            ))
        );
        let hours = second_computer(&refused(7200, Some("2026-11-21T10:30:00Z")));
        assert_eq!(
            hours.as_ref().map(said),
            Some(format!(
                "The hub refused another computer as demo-laptop 1 h 30 min ago. {POINTER}"
            ))
        );
    }

    /// A refusal at the hub's now, or after it by a clock set back, reads as
    /// a second ago, as a wait under a second does.
    #[test]
    fn a_refusal_at_or_after_the_hubs_now_reads_as_a_second_ago() {
        for at in [
            "2026-11-21T10:01:00Z",
            "2026-11-21T10:01:00.900Z",
            "2026-11-21T11:00:00Z",
        ] {
            let note = second_computer(&refused(60, Some(at)));
            assert_eq!(
                note.as_ref().map(said),
                Some(format!(
                    "The hub refused another computer as demo-laptop 1 s ago. {POINTER}"
                )),
                "{at}"
            );
        }
    }

    /// Times the page can't read still flag the machine, without how long
    /// ago: the flag is what the person must not miss.
    #[test]
    fn a_refusal_whose_times_cant_be_read_still_flags_the_machine() {
        let mut unread_since = refused(60, Some("2026-11-21T09:00:00Z"));
        unread_since.since = "yesterday".to_owned();
        for row in [
            refused(60, Some("an hour ago")),
            unread_since,
            refused(u64::MAX, Some("2026-11-21T09:00:00Z")),
        ] {
            assert_eq!(
                second_computer(&row).as_ref().map(said),
                Some(format!(
                    "The hub refused another computer as demo-laptop. {POINTER}"
                ))
            );
        }
    }

    #[test]
    fn a_machine_the_hub_refused_no_second_computer_for_notes_nothing() {
        let row = refused(60, None);
        assert_eq!(second_computer(&row), None);
        assert_eq!(ways_back([&row]), []);
    }

    /// One warning for each machine the hub refused a second computer for,
    /// in the order the page gives them, each naming its machine and ending
    /// where the command that forgets the computer the hub took is typed.
    #[test]
    fn each_refused_machine_gets_its_ways_back_in_the_order_given() {
        let mut desktop = agent("demo-desktop", AgentStatusDto::Pending, 5);
        desktop.second_machine_at = Some("2026-11-21T10:00:01Z".to_owned());
        let quiet = agent("demo-server", AgentStatusDto::Approved, 5);
        let laptop = refused(60, Some("2026-11-21T10:00:30Z"));
        let warnings = ways_back([&desktop, &quiet, &laptop]);
        let said: Vec<_> = warnings
            .iter()
            .map(|ways| (said(&ways.words), ways.command.join(" ")))
            .collect();
        let ways = |hostname: &str| {
            (
                format!(
                    "The hub refused another computer as {hostname}. This warning stays until \
                     the command below has run, whichever way back is taken. If the refused \
                     computer is the copy, take a new machine ID on its start page, restart \
                     Ladderback and pair it again. If it should keep this ID, stop Ladderback \
                     on the computer the hub took or give that one a new ID, then stop the \
                     hub's daemon and run this at the hub's terminal:"
                ),
                format!("ladderback pairing-token --forget-computer {hostname}"),
            )
        };
        assert_eq!(said, [ways("demo-desktop"), ways("demo-laptop")]);
    }

    /// The command is typed into a POSIX shell: a hostname with anything
    /// but letters, digits, dots, hyphens and underscores is quoted, and
    /// one that starts with a hyphen is joined to its option, so neither the
    /// shell nor the option parser reads it as something else.
    #[test]
    fn the_command_reads_the_hostname_as_one_value_in_a_shell() {
        for (hostname, last) in [
            (
                "demo_laptop.local",
                &["--forget-computer", "demo_laptop.local"][..],
            ),
            (
                "Demo's MacBook Pro",
                &["--forget-computer", r"'Demo'\''s MacBook Pro'"],
            ),
            ("café", &["--forget-computer", "'café'"]),
            ("-demo", &["--forget-computer=-demo"]),
            ("-demo laptop", &["--forget-computer='-demo laptop'"]),
        ] {
            let command = forget_command(hostname);
            assert_eq!(command[..2], ["ladderback", "pairing-token"], "{hostname}");
            assert_eq!(command[2..], *last, "{hostname}");
        }
    }

    #[test]
    fn a_status_under_a_second_old_reads_as_one_second() {
        assert_eq!(shown_ms(0), 1000);
        assert_eq!(shown_ms(1), 1000);
        assert_eq!(shown_ms(65), 65_000);
        assert_eq!(shown_ms(u64::MAX), u64::MAX);
    }

    #[test]
    fn a_resume_after_a_pause_before_any_answer_counts_nobody() {
        for state in [State::Loading, State::Unreachable] {
            let listed = Listed::new();
            listed.state.set(state);
            listed.pause();
            listed
                .agents
                .set(vec![agent("demo-laptop", AgentStatusDto::Pending, 3600)]);
            listed.state.set(State::Ready);
            assert_eq!(listed.shown_state().get_untracked(), state);
            assert_eq!(said(&listed.resume()), "Live updates are on again.");
            assert_eq!(listed.shown_state().get_untracked(), State::Ready);
        }
    }

    #[test]
    fn a_refusal_while_paused_shows_the_hubs_row_for_that_machine_alone() {
        let listed = listed(vec![
            agent("demo-laptop", AgentStatusDto::Pending, 5),
            agent("demo-mini", AgentStatusDto::Pending, 5),
        ]);
        listed.pause();
        // demo-laptop paired again under another key, demo-mini left, and
        // demo-desktop started to wait.
        let mut repaired = agent("demo-laptop", AgentStatusDto::Pending, 1);
        repaired.key = "key-again".to_owned();
        listed.read_after_refusal("agent-demo-laptop", "key-demo-laptop");
        listed.agents.set(vec![
            repaired.clone(),
            agent("demo-desktop", AgentStatusDto::Pending, 1),
        ]);
        listed.answered(false);
        let shown = listed.of(AgentStatusDto::Pending).get_untracked();
        assert_eq!(
            shown,
            [repaired, agent("demo-mini", AgentStatusDto::Pending, 5)]
        );
        listed.read_after_refusal("agent-demo-mini", "key-demo-mini");
        listed.answered(false);
        assert_eq!(hostnames(listed, AgentStatusDto::Pending), ["demo-laptop"]);
        assert!(listed.paused());
        assert_eq!(listed.pending(), 1);
    }

    #[test]
    fn a_refusal_while_not_paused_changes_nothing() {
        let listed = listed(vec![agent("demo-laptop", AgentStatusDto::Pending, 5)]);
        listed.read_after_refusal("agent-demo-laptop", "key-demo-laptop");
        listed.answered(false);
        assert!(!listed.paused());
        assert_eq!(hostnames(listed, AgentStatusDto::Pending), ["demo-laptop"]);
    }

    /// A read that was out when the hub refused may have been read before
    /// another tab acted: the refusal's row shows as the read after it finds
    /// it, and later reads reach the paused copy no more.
    #[test]
    fn a_refusal_waits_for_the_read_it_asked_for() {
        let listed = listed(vec![agent("demo-laptop", AgentStatusDto::Pending, 5)]);
        listed.pause();
        listed.read_after_refusal("agent-demo-laptop", "key-demo-laptop");
        listed.agents.set(Vec::new());
        listed.answered(true);
        assert_eq!(hostnames(listed, AgentStatusDto::Pending), ["demo-laptop"]);
        listed
            .agents
            .set(vec![agent("demo-laptop", AgentStatusDto::Approved, 1)]);
        listed.answered(false);
        assert_eq!(hostnames(listed, AgentStatusDto::Approved), ["demo-laptop"]);
        listed.agents.set(Vec::new());
        listed.answered(false);
        assert_eq!(hostnames(listed, AgentStatusDto::Approved), ["demo-laptop"]);
    }

    /// Two refusals before the read they asked for answers: that read shows
    /// both machines as it finds them, not only the first refused.
    #[test]
    fn refusals_of_two_machines_before_one_read_both_show_as_it_finds_them() {
        let listed = listed(vec![
            agent("demo-laptop", AgentStatusDto::Pending, 5),
            agent("demo-mini", AgentStatusDto::Pending, 5),
        ]);
        listed.pause();
        listed.read_after_refusal("agent-demo-laptop", "key-demo-laptop");
        listed.read_after_refusal("agent-demo-mini", "key-demo-mini");
        let mut repaired = agent("demo-laptop", AgentStatusDto::Pending, 1);
        repaired.key = "key-again".to_owned();
        listed.agents.set(vec![repaired.clone()]);
        listed.answered(false);
        assert_eq!(
            listed.of(AgentStatusDto::Pending).get_untracked(),
            [repaired]
        );
    }

    /// A refusal asks the reader for a read: what follows the asked reads
    /// runs again on each refusal, and not before one.
    #[test]
    fn a_refusal_asks_whoever_follows_the_asked_reads() {
        let listed = listed(vec![agent("demo-laptop", AgentStatusDto::Pending, 5)]);
        let runs = AtomicUsize::new(0);
        let reader = Memo::new(move |_| {
            listed.track_asked();
            runs.fetch_add(1, Ordering::Relaxed) + 1
        });
        assert_eq!(reader.get_untracked(), 1);
        assert_eq!(reader.get_untracked(), 1);
        listed.read_after_refusal("agent-demo-laptop", "key-demo-laptop");
        assert_eq!(reader.get_untracked(), 2);
        listed.read_after_refusal("agent-demo-laptop", "key-demo-laptop");
        assert_eq!(reader.get_untracked(), 3);
    }

    /// A note of an old hub that ends asks the reader for a read, as a
    /// refusal does, so the list drops the note (#2078).
    #[test]
    fn an_ended_note_of_an_old_hub_asks_whoever_follows_the_asked_reads() {
        let listed = listed(vec![agent("demo-laptop", AgentStatusDto::Approved, 5)]);
        let runs = AtomicUsize::new(0);
        let reader = Memo::new(move |_| {
            listed.track_asked();
            runs.fetch_add(1, Ordering::Relaxed) + 1
        });
        assert_eq!(reader.get_untracked(), 1);
        listed.read_again();
        assert_eq!(reader.get_untracked(), 2);
        listed.read_again();
        assert_eq!(reader.get_untracked(), 3);
    }

    /// A read that lands once Settings is left, and its lists with it,
    /// changes nothing and doesn't panic.
    #[test]
    fn a_read_landing_after_settings_is_left_changes_nothing() {
        let owner = Owner::new();
        let listed = owner.with(|| {
            let listed = listed(vec![agent("demo-laptop", AgentStatusDto::Pending, 5)]);
            listed.pause();
            listed.read_after_refusal("agent-demo-laptop", "key-demo-laptop");
            listed
        });
        owner.cleanup();
        listed.read_after_refusal("agent-demo-laptop", "key-demo-laptop");
        listed.answered(false);
    }

    #[test]
    fn paused_lists_count_what_waits() {
        let listed = listed(vec![agent("demo-laptop", AgentStatusDto::Pending, 5)]);
        listed.pause();
        assert_eq!(listed.pending(), 0);
        listed.agents.set(vec![
            agent("demo-laptop", AgentStatusDto::Pending, 10),
            agent("demo-desktop", AgentStatusDto::Pending, 1),
        ]);
        assert_eq!(listed.pending(), 1);
    }

    #[test]
    fn an_approval_shows_at_once_paused_or_not() {
        let listed = listed(vec![
            agent("demo-laptop", AgentStatusDto::Pending, 5),
            agent("demo-desktop", AgentStatusDto::Pending, 5),
        ]);
        listed.approved("agent-demo-laptop", "key-demo-laptop");
        assert_eq!(hostnames(listed, AgentStatusDto::Pending), ["demo-desktop"]);
        let approved = listed.of(AgentStatusDto::Approved).get_untracked();
        assert_eq!(approved.len(), 1);
        assert_eq!(approved.first().map(|agent| agent.seconds_ago), Some(0));

        listed.pause();
        listed.approved("agent-demo-desktop", "key-demo-desktop");
        assert!(hostnames(listed, AgentStatusDto::Pending).is_empty());
        assert_eq!(
            hostnames(listed, AgentStatusDto::Approved),
            ["demo-laptop", "demo-desktop"]
        );
        assert_eq!(listed.pending(), 0);
        listed.resume();
        assert!(hostnames(listed, AgentStatusDto::Pending).is_empty());
    }

    #[test]
    fn a_removal_drops_its_row_at_once_paused_or_not() {
        let listed = listed(vec![
            agent("demo-laptop", AgentStatusDto::Pending, 5),
            agent("demo-desktop", AgentStatusDto::Approved, 5),
            agent("demo-macbook", AgentStatusDto::Approved, 5),
        ]);
        listed.removed("agent-demo-laptop", "key-demo-laptop");
        assert!(hostnames(listed, AgentStatusDto::Pending).is_empty());
        assert_eq!(
            hostnames(listed, AgentStatusDto::Approved),
            ["demo-desktop", "demo-macbook"]
        );

        listed.pause();
        listed.removed("agent-demo-desktop", "key-demo-desktop");
        assert_eq!(
            hostnames(listed, AgentStatusDto::Approved),
            ["demo-macbook"]
        );
        listed.resume();
        assert_eq!(
            hostnames(listed, AgentStatusDto::Approved),
            ["demo-macbook"]
        );
    }

    /// A machine waiting after a recovery under `id` and `key`, named
    /// `hostname`, flagged as sharing its machine ID.
    fn recovered(hostname: &str, id: &str, key: &str) -> HubAgentDto {
        let mut row = agent(hostname, AgentStatusDto::Pending, 5);
        row.machine_id = id.to_owned();
        key.clone_into(&mut row.key);
        row.recovered = true;
        row.shares_id = true;
        row
    }

    /// The rows of `status` the page shows, by machine ID and key.
    fn ids_and_keys(listed: Listed, status: AgentStatusDto) -> Vec<(String, String)> {
        listed
            .of(status)
            .get_untracked()
            .into_iter()
            .map(|row| (row.machine_id, row.key))
            .collect()
    }

    fn pair(id: &str, key: &str) -> (String, String) {
        (id.to_owned(), key.to_owned())
    }

    /// Two machines waiting after a recovery under one machine ID: a
    /// rejection of one drops that row alone, paused or not, never the
    /// other under the same ID.
    #[test]
    fn a_rejection_drops_only_the_row_under_its_id_and_key() {
        let listed = listed(vec![
            recovered("demo-laptop", "agent-twin", "key-laptop"),
            recovered("demo-copy", "agent-twin", "key-copy"),
            recovered("demo-nas", "agent-nas", "key-nas"),
        ]);
        listed.removed("agent-twin", "key-copy");
        assert_eq!(
            ids_and_keys(listed, AgentStatusDto::Pending),
            [
                pair("agent-twin", "key-laptop"),
                pair("agent-nas", "key-nas")
            ]
        );
        listed.pause();
        listed.removed("agent-twin", "key-laptop");
        assert_eq!(
            ids_and_keys(listed, AgentStatusDto::Pending),
            [pair("agent-nas", "key-nas")]
        );
        listed.resume();
        assert_eq!(
            ids_and_keys(listed, AgentStatusDto::Pending),
            [pair("agent-nas", "key-nas")]
        );
    }

    /// Two machines waiting under one machine ID: an approval of one marks
    /// that row alone approved, and asks the reader for a read, since the
    /// hub drops the others under its ID or its name with it.
    #[test]
    fn an_approval_marks_only_the_row_under_its_id_and_key_and_asks_a_read() {
        let listed = listed(vec![
            recovered("demo-laptop", "agent-twin", "key-laptop"),
            recovered("demo-copy", "agent-twin", "key-copy"),
        ]);
        let runs = AtomicUsize::new(0);
        let reader = Memo::new(move |_| {
            listed.track_asked();
            runs.fetch_add(1, Ordering::Relaxed) + 1
        });
        assert_eq!(reader.get_untracked(), 1);
        listed.approved("agent-twin", "key-laptop");
        assert_eq!(
            ids_and_keys(listed, AgentStatusDto::Approved),
            [pair("agent-twin", "key-laptop")]
        );
        assert_eq!(
            ids_and_keys(listed, AgentStatusDto::Pending),
            [pair("agent-twin", "key-copy")]
        );
        assert_eq!(reader.get_untracked(), 2, "a read is asked");
    }

    /// Paused, an approval of a machine waiting after a recovery shows in
    /// the copy at once, and the read it asks for drops from the copy the
    /// rows the hub dropped with it: the other under its machine ID, and
    /// one flagged as sharing its name. A row under neither stays as the
    /// copy holds it.
    #[test]
    fn a_paused_approval_drops_from_the_copy_the_rows_the_hub_dropped_with_it() {
        let mut stranger = recovered("Demo-Laptop", "agent-stranger", "key-stranger");
        stranger.shares_id = false;
        stranger.shares_name = true;
        let mut nas = recovered("demo-nas", "agent-nas", "key-nas");
        nas.shares_id = false;
        // Flagged as sharing a name with another machine, not the laptop.
        let mut mini = recovered("demo-mini", "agent-mini", "key-mini");
        mini.shares_id = false;
        mini.shares_name = true;
        let mut laptop = recovered("demo-laptop", "agent-twin", "key-laptop");
        laptop.shares_name = true;
        let listed = listed(vec![
            laptop.clone(),
            recovered("demo-copy", "agent-twin", "key-copy"),
            stranger,
            nas.clone(),
            mini.clone(),
        ]);
        listed.pause();
        listed.approved("agent-twin", "key-laptop");
        let shown = listed.of(AgentStatusDto::Approved).get_untracked();
        assert!(
            matches!(
                shown.as_slice(),
                [row] if !row.recovered && !row.shares_name && !row.shares_id
            ),
            "approved, its flags go from the copy: {shown:?}"
        );
        let mut approved = laptop;
        approved.status = AgentStatusDto::Approved;
        approved.shares_id = false;
        let mut aged = nas.clone();
        aged.seconds_ago = 60;
        let mut mini_aged = mini.clone();
        mini_aged.seconds_ago = 60;
        listed.agents.set(vec![approved, aged, mini_aged]);
        listed.answered(false);
        assert_eq!(
            ids_and_keys(listed, AgentStatusDto::Approved),
            [pair("agent-twin", "key-laptop")]
        );
        assert_eq!(
            listed.of(AgentStatusDto::Pending).get_untracked(),
            [nas, mini],
            "the NAS and the mini stay as the copy held them"
        );
        assert!(listed.paused());
    }

    /// Paused, a refused registered machine the hub lists under a new key
    /// (paired again) shows as the hub lists it, even while the copy holds
    /// a machine waiting after a recovery.
    #[test]
    fn a_refusal_of_a_registered_machine_beside_a_waiting_one_shows_its_new_key() {
        let waiting = recovered("demo-nas", "agent-nas", "key-nas");
        let listed = listed(vec![
            agent("demo-laptop", AgentStatusDto::Pending, 5),
            waiting.clone(),
        ]);
        listed.pause();
        let mut repaired = agent("demo-laptop", AgentStatusDto::Pending, 1);
        repaired.key = "key-again".to_owned();
        listed.read_after_refusal("agent-demo-laptop", "key-demo-laptop");
        listed.agents.set(vec![repaired.clone(), waiting.clone()]);
        listed.answered(false);
        assert_eq!(
            listed.of(AgentStatusDto::Pending).get_untracked(),
            [repaired, waiting]
        );
    }

    /// A refusal of one of two machines under one machine ID, paused, shows
    /// that row as the hub lists it under its ID and key, never the other
    /// row's key or name over it; the other row stays as the copy holds
    /// it.
    #[test]
    fn a_refusal_shows_only_the_row_under_its_id_and_key() {
        let laptop = recovered("demo-laptop", "agent-twin", "key-laptop");
        let copy = recovered("demo-copy", "agent-twin", "key-copy");
        let listed = listed(vec![laptop.clone(), copy.clone()]);
        listed.pause();
        listed.read_after_refusal("agent-twin", "key-copy");
        let mut copy_now = copy;
        copy_now.shares_name = true;
        copy_now.seconds_ago = 60;
        let mut laptop_now = laptop.clone();
        laptop_now.seconds_ago = 60;
        laptop_now.shares_name = true;
        listed.agents.set(vec![laptop_now, copy_now.clone()]);
        listed.answered(false);
        assert_eq!(
            listed.of(AgentStatusDto::Pending).get_untracked(),
            [laptop.clone(), copy_now]
        );
        // The copy rejected meanwhile on another tab: it leaves the copy,
        // the laptop under the same ID stays.
        listed.read_after_refusal("agent-twin", "key-copy");
        listed.agents.set(vec![laptop.clone()]);
        listed.answered(false);
        assert_eq!(listed.of(AgentStatusDto::Pending).get_untracked(), [laptop]);
    }

    /// A refusal asks once per machine ID and key: the same pair twice
    /// keeps one row, while another key or another ID keeps its own.
    #[test]
    fn a_refusal_asks_once_per_id_and_key() {
        let listed = Listed::new();
        listed.read_after_refusal("agent-twin", "key-laptop");
        listed.read_after_refusal("agent-twin", "key-laptop");
        listed.read_after_refusal("agent-twin", "key-copy");
        listed.read_after_refusal("agent-other", "key-laptop");
        assert_eq!(
            listed.refusals.with_value(Clone::clone),
            [
                pair("agent-twin", "key-laptop"),
                pair("agent-twin", "key-copy"),
                pair("agent-other", "key-laptop"),
            ]
        );
    }

    /// An approval drops every other row under its machine ID, the one it
    /// approves never, even when that row isn't the one waiting after a
    /// recovery, and a row under another ID with its key that shares its
    /// name.
    #[test]
    fn dropped_with_drops_the_other_rows_never_the_approved_one() {
        let mut laptop = recovered("demo-laptop", "agent-twin", "key-laptop");
        laptop.recovered = false;
        let mut copy = recovered("demo-laptop", "agent-twin", "key-copy");
        copy.shares_name = true;
        let mut stranger = recovered("demo-laptop", "agent-stranger", "key-copy");
        stranger.shares_id = false;
        stranger.shares_name = true;
        assert_eq!(
            dropped_with(&[laptop, copy, stranger], "agent-twin", "key-copy"),
            Some(vec![
                pair("agent-twin", "key-laptop"),
                pair("agent-stranger", "key-copy"),
            ])
        );
    }

    /// The machine `hostname`, approved, flagged for a second computer the
    /// hub refused `at`, when given.
    fn flagged(hostname: &str, at: Option<&str>) -> HubAgentDto {
        let mut row = agent(hostname, AgentStatusDto::Approved, 60);
        row.second_machine_at = at.map(str::to_owned);
        row
    }

    /// A read says only the machines it newly flags: not one already
    /// flagged, even refused again since, and not one whose flag went.
    #[test]
    fn a_read_says_only_the_machines_it_newly_flags() {
        let before = [
            flagged("demo-laptop", Some("2026-11-21T09:00:00Z")),
            flagged("demo-desktop", None),
            flagged("demo-server", Some("2026-11-21T09:00:00Z")),
        ];
        let now = [
            flagged("demo-laptop", Some("2026-11-21T09:30:00Z")),
            flagged("demo-desktop", Some("2026-11-21T09:40:00Z")),
            flagged("demo-server", None),
            flagged("demo-tablet", Some("2026-11-21T09:50:00Z")),
        ];
        assert_eq!(
            newly_refused(&before, &now),
            ["demo-desktop", "demo-tablet"]
        );
        assert!(newly_refused(&now, &now).is_empty());
    }

    /// The resume says each machine a read flagged while the lists were
    /// paused; lists that aren't paused, or a copy taken before any read
    /// answered, say none.
    #[test]
    fn a_refusal_while_paused_is_told_on_resume() {
        let listed = listed(vec![flagged("demo-laptop", None)]);
        assert!(listed.refused_while_paused().is_empty());
        listed.pause();
        listed
            .agents
            .set(vec![flagged("demo-laptop", Some("2026-11-21T10:00:30Z"))]);
        assert_eq!(listed.refused_while_paused(), ["demo-laptop"]);

        let early = Listed::new();
        early.pause();
        early
            .agents
            .set(vec![flagged("demo-laptop", Some("2026-11-21T10:00:30Z"))]);
        early.state.set(State::Ready);
        assert!(early.refused_while_paused().is_empty());
    }

    /// An approval made on the page keeps how long ago the hub refused a
    /// second computer: the row's now stays the hub's, not when the machine
    /// started waiting.
    #[test]
    fn an_approval_on_the_page_keeps_how_long_ago_a_refusal_was() {
        // Waiting since 10:00:00, read 3600 s later (11:00:00); refused at 10:30:00.
        let mut desktop = agent("demo-desktop", AgentStatusDto::Pending, 3600);
        desktop.second_machine_at = Some("2026-11-21T10:30:00Z".to_owned());
        let listed = listed(vec![desktop]);
        listed.pause();
        listed.approved("agent-demo-desktop", "key-demo-desktop");
        let approved = listed.of(AgentStatusDto::Approved).get_untracked();
        let note = approved.first().and_then(second_computer);
        assert_eq!(
            note.as_ref().map(said),
            Some(format!(
                "The hub refused another computer as demo-desktop 30 min 0 s ago. {POINTER}"
            ))
        );
    }

    /// The machine `demo-laptop`'s person said its previous hub is gone, at
    /// `at`.
    fn stated(mut row: HubAgentDto, at: &str) -> HubAgentDto {
        row.old_hub_gone = Some(api::OldHubGoneDto {
            fingerprint: None,
            stated_at: at.to_owned(),
            hold_until: None,
            shown_for: 3_600,
        });
        row
    }

    /// A read says a hold or an old hub's note the page didn't show, as the
    /// row's note says it, once: not one that only ran on, a hold whose end
    /// only moved, or a note that went (#2078, A3).
    #[test]
    fn a_read_says_only_the_notes_it_newly_shows() {
        let quiet = agent("demo-laptop", AgentStatusDto::Pending, 60);
        let both = stated(held("2026-11-08T13:00:00Z", 3_600), "2026-11-08T10:00:00Z");
        assert_eq!(
            newly_noted(
                std::slice::from_ref(&quiet),
                std::slice::from_ref(&both),
                None
            ),
            [
                old_hub_gone(&both, None).unwrap(),
                held_after_leaving(&both, None).unwrap()
            ]
        );
        let ran_on = stated(held("2026-11-08T13:01:00Z", 3_000), "2026-11-08T10:00:00Z");
        assert_eq!(
            newly_noted(
                std::slice::from_ref(&both),
                std::slice::from_ref(&ran_on),
                None
            ),
            []
        );
        let said_again = stated(held("2026-11-08T13:00:00Z", 3_600), "2026-11-08T11:00:00Z");
        assert_eq!(
            newly_noted(
                std::slice::from_ref(&both),
                std::slice::from_ref(&said_again),
                None
            ),
            [old_hub_gone(&said_again, None).unwrap()]
        );
        assert_eq!(
            newly_noted(
                std::slice::from_ref(&both),
                std::slice::from_ref(&quiet),
                None
            ),
            []
        );
    }

    /// The resume says each note a read brought while the lists were
    /// paused; lists that aren't paused, or a copy taken before any read
    /// answered, say none (#2078, A3).
    #[test]
    fn a_note_while_paused_is_told_on_resume() {
        let quiet = agent("demo-laptop", AgentStatusDto::Pending, 60);
        let now = held("2026-11-08T13:00:00Z", 3_600);
        let listed = listed(vec![quiet.clone()]);
        assert!(listed.noted_while_paused(None).is_empty());
        listed.pause();
        listed.agents.set(vec![now.clone()]);
        assert_eq!(
            listed.noted_while_paused(None),
            [held_after_leaving(&now, None).unwrap()]
        );

        let early = Listed::new();
        early.pause();
        early.agents.set(vec![now]);
        early.state.set(State::Ready);
        assert!(early.noted_while_paused(None).is_empty());
    }

    #[test]
    fn a_recovered_machine_is_reviewed_by_what_it_shows_not_by_a_pairing() {
        let mut row = agent("laptop", AgentStatusDto::Pending, 5);
        assert_eq!(review_body(&row), msg::UI_MACHINES_REVIEW_BODY);
        assert_eq!(reject_body(&row), msg::UI_MACHINES_REJECT_BODY);
        row.recovered = true;
        assert_eq!(review_body(&row), msg::UI_MACHINES_REVIEW_BODY_RECOVERED);
        assert_eq!(reject_body(&row), msg::UI_MACHINES_REJECT_BODY_RECOVERED);
    }

    #[test]
    fn two_rows_under_one_machine_id_get_distinct_control_ids() {
        let first = agent("laptop", AgentStatusDto::Pending, 5);
        let mut second = first.clone();
        second.key = "key-other".to_owned();
        assert_ne!(
            row_control_id("approve", &first),
            row_control_id("approve", &second)
        );
        assert_ne!(
            row_control_id("approve", &first),
            row_control_id("leave", &first)
        );
        assert_eq!(
            row_control_id("approve", &first),
            row_control_id("approve", &first.clone())
        );
    }

    fn words(id: l10n::MessageId, args: &[(&'static str, &str)]) -> Words {
        Words {
            id,
            args: args
                .iter()
                .map(|(name, value)| (*name, MsgArg::Text((*value).to_owned())))
                .collect(),
        }
    }

    /// A machine waiting after the recovery, its fingerprint grouped as the
    /// Key cell shows it.
    fn back(hostname: &str) -> HubAgentDto {
        let mut row = agent(hostname, AgentStatusDto::Pending, 5);
        row.recovered = true;
        row.fingerprint = "7K3Q-PX2M-9ABC".to_owned();
        row
    }

    fn lookalike(hostname: &str) -> LookalikeDto {
        LookalikeDto {
            machine_id: format!("agent-{hostname}"),
            hostname: hostname.to_owned(),
            last_seen: "2026-11-21T09:00:00Z".to_owned(),
        }
    }

    /// Each state a waiting row can be in notes what it is, in the table's
    /// order: back after the recovery, its machine ID shared, its name
    /// shared, the machine it looks like, a second computer refused.
    #[test]
    fn a_rows_notes_say_each_flag_in_order() {
        let plain = agent("laptop", AgentStatusDto::Pending, 5);
        assert_eq!(row_notes(&plain), []);
        let mut paired_lookalike = plain.clone();
        paired_lookalike.looks_like = Some(lookalike("lapt0p"));
        assert_eq!(
            row_notes(&paired_lookalike),
            [words(
                msg::UI_MACHINES_LOOKS_LIKE,
                &[("hostname", "lapt0p")]
            )]
        );
        assert_eq!(
            row_notes(&back("laptop")),
            [words(msg::UI_MACHINES_RECOVERED, &[])]
        );
        let mut both = back("laptop");
        both.shares_name = true;
        both.shares_id = true;
        both.looks_like = Some(lookalike("lapt0p"));
        assert_eq!(
            row_notes(&both),
            [
                words(msg::UI_MACHINES_RECOVERED, &[]),
                words(msg::UI_MACHINES_SHARES_ID, &[]),
                words(msg::UI_MACHINES_SHARES_NAME, &[]),
                words(msg::UI_MACHINES_LOOKS_LIKE, &[("hostname", "lapt0p")]),
            ]
        );
        let mut refused = plain;
        refused.second_machine_at = Some("2026-11-21T10:00:00Z".to_owned());
        let notes = row_notes(&refused);
        assert_eq!(
            notes,
            [second_computer(&refused).expect("the refusal's note")]
        );
    }

    /// A row whose name or machine ID another shares has buttons named by
    /// its key's first group, as its Key cell shows it; any other row's are
    /// named by its hostname alone.
    #[test]
    fn a_shared_rows_buttons_are_told_apart_by_its_keys_first_group() {
        let plain = back("laptop");
        assert_eq!(
            action_words(&plain, RowAction::Approve, &[]),
            words(msg::UI_MACHINES_APPROVE, &[("hostname", "laptop")])
        );
        assert_eq!(
            action_words(&plain, RowAction::Reject, &[]),
            words(msg::UI_MACHINES_REJECT, &[("hostname", "laptop")])
        );
        let mut looks = back("laptop");
        looks.looks_like = Some(lookalike("lapt0p"));
        assert_eq!(
            action_words(&looks, RowAction::Approve, &[]),
            words(msg::UI_MACHINES_APPROVE, &[("hostname", "laptop")])
        );
        for flag in [0, 1] {
            let mut shared = back("laptop");
            shared.shares_name = flag == 0;
            shared.shares_id = flag == 1;
            let keyed = [("hostname", "laptop"), ("key", "7K3Q")];
            assert_eq!(
                action_words(&shared, RowAction::Approve, &[]),
                words(msg::UI_MACHINES_APPROVE_KEYED, &keyed)
            );
            assert_eq!(
                action_words(&shared, RowAction::Reject, &[]),
                words(msg::UI_MACHINES_REJECT_KEYED, &keyed)
            );
        }
        let approved = agent("nas", AgentStatusDto::Approved, 5);
        assert_eq!(
            action_words(&approved, RowAction::Remove, &[]),
            words(msg::UI_MACHINES_REMOVE, &[("hostname", "nas")])
        );
    }

    /// The review warns, after the fingerprint, of a machine ID shared
    /// before a name shared, and of the lookalike last; a row with no flag
    /// gets no warning.
    #[test]
    fn a_review_warns_of_each_flag_id_first() {
        assert_eq!(review_warnings(&back("laptop")), []);
        let mut all = back("laptop");
        all.shares_name = true;
        all.shares_id = true;
        all.looks_like = Some(lookalike("lapt0p"));
        assert_eq!(
            review_warnings(&all),
            [
                words(msg::UI_MACHINES_REVIEW_SHARES_ID, &[("hostname", "laptop")]),
                words(msg::UI_MACHINES_REVIEW_SHARES_NAME, &[]),
                words(
                    msg::UI_MACHINES_REVIEW_LOOKALIKE_RECOVERED,
                    &[("hostname", "lapt0p")]
                ),
            ]
        );
        let mut name = back("laptop");
        name.shares_name = true;
        assert_eq!(
            review_warnings(&name),
            [words(msg::UI_MACHINES_REVIEW_SHARES_NAME, &[])]
        );
        // A machine paired with a token is warned to check the pairing.
        let mut paired = agent("laptop", AgentStatusDto::Pending, 5);
        paired.looks_like = Some(lookalike("lapt0p"));
        assert_eq!(
            review_warnings(&paired),
            [words(
                msg::UI_MACHINES_REVIEW_LOOKALIKE,
                &[("hostname", "lapt0p")]
            )]
        );
    }

    /// Two flagged rows of one hostname whose fingerprints begin alike take
    /// groups until their names differ; a row of another fingerprint takes
    /// one, and a row of another hostname doesn't count.
    #[test]
    fn flagged_rows_whose_keys_begin_alike_take_more_groups() {
        let flagged = |machine_id: &str, key: &str, fingerprint: &str| {
            let mut row = back("laptop");
            row.machine_id = machine_id.to_owned();
            row.key = key.to_owned();
            row.fingerprint = fingerprint.to_owned();
            row.shares_id = true;
            row
        };
        let first = flagged("agent-twin", "key-1", "7K3Q-PX2M-9ABC");
        let second = flagged("agent-twin", "key-2", "7K3Q-PX2N-9ABC");
        let third = flagged("agent-other", "key-3", "M4RT-PX2M-9ABC");
        let mut elsewhere = flagged("agent-nas", "key-4", "7K3Q-PX2M-9ABD");
        elsewhere.hostname = "nas".to_owned();
        elsewhere.name_key = "nas".to_owned();
        let rows = [first.clone(), second.clone(), third.clone(), elsewhere];
        let key = |row: &HubAgentDto| {
            let said = action_words(row, RowAction::Approve, &rows);
            assert_eq!(said.id, msg::UI_MACHINES_APPROVE_KEYED);
            said.args
                .into_iter()
                .find(|(name, _)| *name == "key")
                .map(|(_, key)| key)
        };
        let text = |key: &str| Some(MsgArg::Text(key.to_owned()));
        assert_eq!(key(&first), text("7K3Q-PX2M"));
        assert_eq!(key(&second), text("7K3Q-PX2N"));
        assert_eq!(key(&third), text("M4RT"));
        // Two rows under one key, as a copy under another machine ID is,
        // take the whole fingerprint and the first groups of the machine ID
        // that tell them apart.
        let one = flagged(
            "0192ab34-5c6d-7e8f-9a0b-1c2d3e4f5a6b",
            "key-1",
            "7K3Q-PX2M-9ABC",
        );
        let copy = flagged(
            "0192ab34-ffff-7e8f-9a0b-1c2d3e4f5a6b",
            "key-1",
            "7K3Q-PX2M-9ABC",
        );
        let both = [one.clone(), copy.clone()];
        let reject = |id: &str| {
            words(
                msg::UI_MACHINES_REJECT_KEYED_ID,
                &[
                    ("hostname", "laptop"),
                    ("key", "7K3Q-PX2M-9ABC"),
                    ("id", id),
                ],
            )
        };
        assert_eq!(
            action_words(&one, RowAction::Reject, &both),
            reject("0192ab34-5c6d")
        );
        assert_eq!(
            action_words(&copy, RowAction::Reject, &both),
            reject("0192ab34-ffff")
        );
        assert_ne!(
            action_words(&one, RowAction::Approve, &both),
            action_words(&copy, RowAction::Approve, &both)
        );
    }

    /// Two flagged rows whose hostnames are written apart but are one name
    /// on the hub, by its name key, as "Café" composed and decomposed are,
    /// are told apart as rows of one hostname are.
    #[test]
    fn rows_of_one_name_key_are_told_apart_however_written() {
        let cafe = |hostname: &str, machine_id: &str, fingerprint: &str| {
            let mut row = back(hostname);
            row.name_key = "caf\u{e9}".to_owned();
            row.machine_id = machine_id.to_owned();
            row.fingerprint = fingerprint.to_owned();
            row.shares_name = true;
            row
        };
        let composed = cafe("Caf\u{e9}", "agent-1", "7K3Q-PX2M-9ABC");
        let decomposed = cafe("Cafe\u{301}", "agent-2", "7K3Q-PX2N-9ABC");
        let rows = [composed.clone(), decomposed.clone()];
        let key = |row: &HubAgentDto| {
            action_words(row, RowAction::Approve, &rows)
                .args
                .into_iter()
                .find(|(name, _)| *name == "key")
                .map(|(_, key)| key)
        };
        assert_eq!(key(&composed), Some(MsgArg::Text("7K3Q-PX2M".to_owned())));
        assert_eq!(key(&decomposed), Some(MsgArg::Text("7K3Q-PX2N".to_owned())));
    }

    /// A flagged row whose fingerprint gives no group keeps the plain
    /// name: there is no group to tell it apart by.
    #[test]
    fn a_flagged_row_whose_fingerprint_does_not_read_keeps_the_plain_name() {
        let mut row = back("laptop");
        row.shares_name = true;
        row.fingerprint = String::new();
        assert_eq!(
            action_words(&row, RowAction::Approve, std::slice::from_ref(&row)),
            words(msg::UI_MACHINES_APPROVE, &[("hostname", "laptop")])
        );
    }

    /// An approval made on the page drops the row's lookalike, as the hub
    /// lists an approved machine with none.
    #[test]
    fn an_approval_on_the_page_drops_the_rows_lookalike() {
        let mut row = agent("lapt0p", AgentStatusDto::Pending, 5);
        row.looks_like = Some(lookalike("laptop"));
        let listed = listed(vec![row]);
        listed.approved("agent-lapt0p", "key-lapt0p");
        let shown = listed.of(AgentStatusDto::Approved).get_untracked();
        assert!(
            matches!(shown.as_slice(), [row] if row.looks_like.is_none()),
            "{shown:?}"
        );
    }
}

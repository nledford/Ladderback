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

use crate::components::State;
use crate::wording::Words;

mod rows;
mod several;

pub(crate) use rows::{
    ListMessages, ReviewedSummary, RowAction, SummaryMessages, WaysBack, action_words,
    choice_description, choice_words, held_after_leaving, in_viewer_zone, old_hub_gone,
    reject_body, review_body, review_warnings, row_control_id, row_notes, summary_paragraphs,
    ways_back,
};
pub(crate) use several::{
    Mark, approved_many, choosable, gone_mark, marked_live, pressed, refused_choice, several_shown,
    ticked,
};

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
        summary,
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
        // An approved machine's row shows nothing of it.
        && (*status != AgentStatusDto::Pending || *summary == b.summary)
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
mod tests;

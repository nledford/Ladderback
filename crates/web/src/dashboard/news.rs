//! What the hub's dashboard and a machine's page tell a screen reader of
//! their machines' changes (technical design §4.5, "Live updates"; #1729,
//! #1881; decision 202): a machine that starts needing attention, a plan's
//! backup that fails or succeeds, and a machine going offline or coming
//! online, each once, summed into one announcement once the reads settle.
//! Decided here, on the host; `dashboard_page.rs` says it through the
//! announcer, and its one timer calls [`News::flush`].
//!
//! - **Against what the page last told.** The first read is never told, nor
//!   a machine the page hadn't shown before, nor a read that changes none of
//!   these. Progress is never told (decision 83).
//! - **Once the reads settle:** what the reads hear waits until they have
//!   added nothing for [`SETTLE_MS`], or [`SETTLE_AT_MOST_MS`] after the
//!   first change waiting, so a reconnecting fleet is one announcement. A
//!   machine that went offline and came back meanwhile is not told.
//! - **While the page is paused** nothing is told and nothing is taken in:
//!   the resume tells, at once, what changed since the page last told, so
//!   what waited when the pause came joins it.
//! - **Summed:** one announcement, assertive when any failure is in it.
//!   Past [`TOLD_AT_MOST`] changes the rest are counted, so a fleet never
//!   floods the reader.

use api::{HubMachineDto, RepositoryAttentionDto};
use l10n::msg;

use super::{
    Attention, Unnamed, attention_link, attention_of, count, ended, once_per_repository,
    repository_words, unnamed_link,
};
use crate::announcer::Politeness;
use crate::wording::Words;

/// The most changes one announcement names; the rest are counted.
pub(crate) const TOLD_AT_MOST: usize = 3;

/// How long the reads must add nothing before what they heard is told (ms).
pub(crate) const SETTLE_MS: i64 = 5_000;

/// How long after the first change waiting it is told however the reads
/// go on (ms), so a steady trickle is told too.
pub(crate) const SETTLE_AT_MOST_MS: i64 = 15_000;

/// What a change of one machine is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum What {
    /// The plan's backup failed.
    BackupFailed { plan: String },
    /// The machine went from needing no attention to needing it, for this
    /// reason.
    NeedsAttention(Attention),
    /// One of the machine's repositories started needing attention for
    /// what it holds, beside any other reason (§16, decision 231).
    RepositoryNeedsAttention(RepositoryAttentionDto),
    /// The machine's report came to count this many conditions of its
    /// repositories and name none of them (#2236).
    ConditionsLeftOut(u64),
    /// The plan's backup succeeded, with warnings or not.
    BackedUp { plan: String, warnings: bool },
    /// The hub let go of the machine's connection.
    Offline,
    /// The hub holds the machine's connection again.
    Online,
}

/// One change of one machine, as its hostname names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Change {
    pub(crate) machine: String,
    pub(crate) hostname: String,
    pub(crate) what: What,
}

/// What one announcement says: its region, and its sentences in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Told {
    pub(crate) politeness: Politeness,
    pub(crate) sentences: Vec<Words>,
}

/// A plan's last run: its time and its status.
type Run = (String, String);

/// What the page heard of one machine.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Glance {
    machine: String,
    hostname: String,
    online: bool,
    /// Why it needs attention, none while it doesn't.
    attention: Option<Attention>,
    /// Its repositories that need attention (decision 231).
    repositories: Vec<RepositoryAttentionDto>,
    /// How many conditions of its repositories its report counts while it
    /// names none of them (#2236).
    left_out: Option<u64>,
    /// Each plan's last run, none before it ran; none at all before the
    /// machine reported its plans.
    runs: Option<Vec<(String, Option<Run>)>>,
}

impl Glance {
    /// `machine` as the page heard it, with the conditions of its
    /// repositories the page tells of it, `repositories`.
    fn of(machine: &HubMachineDto, repositories: Vec<RepositoryAttentionDto>) -> Self {
        Self {
            machine: machine.machine_id.clone(),
            hostname: machine.hostname.clone(),
            online: machine.online,
            attention: attention_of(machine),
            left_out: Some(machine.repository_attention_left_out)
                .filter(|count| *count > 0 && machine.repository_attention.is_empty()),
            repositories,
            runs: machine.plans.as_ref().map(|plans| {
                plans
                    .plans
                    .iter()
                    .map(|plan| {
                        let run = plan
                            .last_run
                            .as_ref()
                            .map(|run| (run.at.clone(), run.status.clone()));
                        (plan.plan.clone(), run)
                    })
                    .collect()
            }),
        }
    }

    /// The last run of `plan`, when this glance listed the plan.
    fn run_of(&self, plan: &str) -> Option<Option<&(String, String)>> {
        let runs = self.runs.as_ref()?;
        runs.iter()
            .find(|(listed, _)| listed == plan)
            .map(|(_, run)| run.as_ref())
    }

    /// Whether the machine has changed in what the page tells since this
    /// glance, as `now` sees it among the machines the page last told,
    /// `told`: its connection, needing attention, a backup in `ended`, a
    /// repository's condition not told yet, or conditions its report came
    /// to count and name none of.
    fn changed(&self, now: &Self, told: &[Self], ended: &[Change]) -> bool {
        !ended.is_empty()
            || self.online != now.online
            || (self.attention.is_none() && now.attention.is_some())
            || (self.left_out.is_none() && now.left_out.is_some())
            || now
                .repositories
                .iter()
                .any(|attention| !already_told(self, told, attention))
    }
}

/// Whether `attention` is among the conditions the page told of: on the
/// glance `then` of its own machine, the same repository in the same
/// condition, whatever else the hub says of it since (its recorded ID, who
/// ends it); or, for one whose entry records an ID, the same ID in the
/// same condition on any machine the page told of, `told`, so a condition
/// the page names once per repository (decision 231, point 2) isn't told
/// again as another machine reports it, or as the machine it is named on
/// changes.
fn already_told(then: &Glance, told: &[Glance], attention: &RepositoryAttentionDto) -> bool {
    then.repositories.iter().any(|before| {
        before.repository == attention.repository && before.condition == attention.condition
    }) || (attention.repository_id.is_some()
        && told.iter().any(|glance| {
            glance.repositories.iter().any(|before| {
                before.repository_id == attention.repository_id
                    && before.condition == attention.condition
            })
        }))
}

/// What waits to be told: the machines as the page last told them, the
/// backups that ended since, in the order heard, and when the reads added
/// to it first and last (ms).
#[derive(Debug)]
struct Batch {
    told: Vec<Glance>,
    backups: Vec<Change>,
    first: i64,
    last: i64,
}

impl Batch {
    /// When it is told: [`SETTLE_MS`] after the last read that added to
    /// it, [`SETTLE_AT_MOST_MS`] after the first at the latest.
    fn due(&self) -> i64 {
        self.last
            .saturating_add(SETTLE_MS)
            .min(self.first.saturating_add(SETTLE_AT_MOST_MS))
    }
}

/// The machines as the page last heard them, and what waits to be told.
#[derive(Debug)]
struct Heard {
    machines: Vec<Glance>,
    batch: Option<Batch>,
}

/// What the page heard of its machines and what waits to be told; none
/// before its first read.
#[derive(Debug, Default)]
pub(crate) struct News(Option<Heard>);

impl News {
    /// Takes in `machines` as the page shows them at `now` (ms), or the
    /// one `only` names when it names one, `paused` or not, and returns
    /// when what waits is due, to be told through [`News::flush`]; none
    /// when nothing waits or the page is paused. The first read and a
    /// paused page take nothing to tell; a paused page keeps what it last
    /// heard, for the resume to tell against.
    pub(crate) fn heard(
        &mut self,
        machines: &[HubMachineDto],
        only: Option<&str>,
        paused: bool,
        now: i64,
    ) -> Option<i64> {
        let machines = match only {
            None => machines,
            Some(id) => machines
                .iter()
                .find(|machine| machine.machine_id == id)
                .map_or(&[][..], std::slice::from_ref),
        };
        let listed: Vec<&[RepositoryAttentionDto]> = machines
            .iter()
            .map(|machine| machine.repository_attention.as_slice())
            .collect();
        let glances: Vec<Glance> = machines
            .iter()
            .zip(once_per_repository(&listed))
            .map(|(machine, repositories)| Glance::of(machine, repositories))
            .collect();
        let Some(heard) = self.0.as_mut() else {
            self.0 = Some(Heard {
                machines: glances,
                batch: None,
            });
            return None;
        };
        if paused {
            return None;
        }
        let mut backups = Vec::new();
        let mut added = false;
        for (machine, now) in machines.iter().zip(&glances) {
            let Some(then) = heard
                .machines
                .iter()
                .find(|glance| glance.machine == machine.machine_id)
            else {
                continue;
            };
            let ended = backups_of(then, machine);
            added |= then.changed(now, &heard.machines, &ended);
            backups.extend(ended);
        }
        let before = std::mem::replace(&mut heard.machines, glances);
        if added {
            let batch = heard.batch.get_or_insert_with(|| Batch {
                told: before,
                backups: Vec::new(),
                first: now,
                last: now,
            });
            batch.backups.extend(backups);
            batch.last = now;
        }
        heard.batch.as_ref().map(Batch::due)
    }

    /// What changed since the page last told, once it is due at `now`
    /// (ms) and the page isn't `paused`; nothing otherwise, and what waits
    /// keeps waiting.
    pub(crate) fn flush(&mut self, now: i64, paused: bool) -> Vec<Change> {
        match self.0.as_mut() {
            Some(heard)
                if !paused && heard.batch.as_ref().is_some_and(|batch| batch.due() <= now) =>
            {
                heard.told()
            }
            _ => Vec::new(),
        }
    }

    /// Takes in `machines` as [`News::heard`] does, as the page resumes at
    /// `now` (ms), and returns at once what changed since the page last
    /// told, what waited when it paused among it.
    pub(crate) fn resume(
        &mut self,
        machines: &[HubMachineDto],
        only: Option<&str>,
        now: i64,
    ) -> Vec<Change> {
        self.heard(machines, only, false, now);
        self.0.as_mut().map_or_else(Vec::new, Heard::told)
    }
}

impl Heard {
    /// What changed of each machine the page shows since it last told, in
    /// their order: each backup that ended, then needing attention and its
    /// connection, compared with the last told, so a change undone meanwhile
    /// is none. A machine the page hadn't told of is told nothing. What
    /// waited is told.
    fn told(&mut self) -> Vec<Change> {
        let Some(batch) = self.batch.take() else {
            return Vec::new();
        };
        let mut changes = Vec::new();
        for now in &self.machines {
            let Some(then) = batch.told.iter().find(|then| then.machine == now.machine) else {
                continue;
            };
            changes.extend(
                batch
                    .backups
                    .iter()
                    .filter(|backup| backup.machine == now.machine)
                    .cloned(),
            );
            let attention = now
                .attention
                .clone()
                .filter(|_| then.attention.is_none())
                .map(What::NeedsAttention);
            let repositories = now
                .repositories
                .iter()
                .filter(|attention| !already_told(then, &batch.told, attention))
                .cloned()
                .map(What::RepositoryNeedsAttention);
            let left_out = now
                .left_out
                .filter(|_| then.left_out.is_none())
                .map(What::ConditionsLeftOut);
            let connection = match (then.online, now.online) {
                (true, false) => Some(What::Offline),
                (false, true) => Some(What::Online),
                _ => None,
            };
            changes.extend(
                attention
                    .into_iter()
                    .chain(repositories)
                    .chain(left_out)
                    .chain(connection)
                    .map(|what| Change {
                        machine: now.machine.clone(),
                        hostname: now.hostname.clone(),
                        what,
                    }),
            );
        }
        changes
    }
}

/// Each plan of `machine` whose backup ended with a new run since `then`.
fn backups_of(then: &Glance, machine: &HubMachineDto) -> Vec<Change> {
    let listed = machine
        .plans
        .as_ref()
        .map_or(&[][..], |plans| plans.plans.as_slice());
    listed
        .iter()
        .filter_map(|plan| {
            let run = plan.last_run.as_ref()?;
            let before = then.run_of(&plan.plan)?;
            if !ended(&run.status)
                || before.is_some_and(|(at, status)| *at == run.at && *status == run.status)
            {
                return None;
            }
            let plan_id = plan.plan.clone();
            let what = match run.status.as_str() {
                "failed" => What::BackupFailed { plan: plan_id },
                "succeeded" => What::BackedUp {
                    plan: plan_id,
                    warnings: false,
                },
                "succeeded-with-warnings" => What::BackedUp {
                    plan: plan_id,
                    warnings: true,
                },
                _ => return None,
            };
            Some(Change {
                machine: machine.machine_id.clone(),
                hostname: machine.hostname.clone(),
                what,
            })
        })
        .collect()
}

/// Whether `what` is said assertively: a backup that failed, a machine
/// that needs attention because its plan's last run failed, or a
/// repository that needs attention for what it holds, on its own merits
/// (§16, decision 231), named or only counted by its machine's report.
fn urgent(what: &What) -> bool {
    matches!(
        what,
        What::BackupFailed { .. }
            | What::NeedsAttention(Attention::Failed { .. })
            | What::RepositoryNeedsAttention(_)
            | What::ConditionsLeftOut(_)
    )
}

/// The one announcement for `changes`, its times as `shown` writes them;
/// none when nothing changed. A machine that starts needing attention
/// because the backup it names failed is told by that failure alone. The
/// failures come first; past [`TOLD_AT_MOST`] changes the rest are counted,
/// and changes of more than one machine are counted first, but on the
/// page's resume (`resumed`), whose own sentence counts them.
pub(crate) fn told(
    changes: &[Change],
    resumed: bool,
    shown: impl Fn(&str) -> String,
) -> Option<Told> {
    let failed = |machine: &str, plan: &str| {
        changes.iter().any(|change| {
            change.machine == machine
                && matches!(&change.what, What::BackupFailed { plan: failed } if failed == plan)
        })
    };
    let mut kept: Vec<&Change> = changes
        .iter()
        .filter(|change| match &change.what {
            What::NeedsAttention(Attention::Failed { plan }) => !failed(&change.machine, plan),
            _ => true,
        })
        .collect();
    if kept.is_empty() {
        return None;
    }
    kept.sort_by_key(|change| !urgent(&change.what));
    let politeness = if kept.iter().any(|change| urgent(&change.what)) {
        Politeness::Assertive
    } else {
        Politeness::Polite
    };
    let mut machines: Vec<&str> = kept.iter().map(|change| change.machine.as_str()).collect();
    machines.sort_unstable();
    machines.dedup();
    let mut sentences = Vec::new();
    if !resumed && machines.len() > 1 {
        sentences.push(Words {
            id: msg::UI_DASHBOARD_NEWS_MACHINES,
            args: vec![("count", count(machines.len()))],
        });
    }
    for change in kept.iter().take(TOLD_AT_MOST) {
        sentences.extend(change_words(change, &shown));
    }
    let more = kept.len().saturating_sub(TOLD_AT_MOST);
    if more > 0 {
        sentences.push(Words {
            id: msg::UI_DASHBOARD_NEWS_MORE,
            args: vec![("count", count(more))],
        });
    }
    Some(Told {
        politeness,
        sentences,
    })
}

/// The sentences that tell `change`, its times as `shown` writes them. A
/// reason the page can't name, or conditions a report leaves out, are told
/// by their own sentence alone, which already says what needs attention.
fn change_words(change: &Change, shown: impl Fn(&str) -> String) -> Vec<Words> {
    let hostname = ("hostname", api::MsgArg::Text(change.hostname.clone()));
    let plan_of = |plan: &String| ("plan", api::MsgArg::Text(plan.clone()));
    let words = |id, args| Words { id, args };
    match &change.what {
        What::BackupFailed { plan } => vec![words(
            msg::UI_DASHBOARD_NEWS_BACKUP_FAILED,
            vec![hostname, plan_of(plan)],
        )],
        What::BackedUp { plan, warnings } => vec![words(
            if *warnings {
                msg::UI_DASHBOARD_NEWS_BACKUP_WARNED
            } else {
                msg::UI_DASHBOARD_NEWS_BACKUP_SUCCEEDED
            },
            vec![hostname, plan_of(plan)],
        )],
        What::NeedsAttention(Attention::Unknown) => {
            vec![attention_link(&change.hostname, &Attention::Unknown, shown)]
        }
        What::NeedsAttention(attention) => vec![
            words(msg::UI_DASHBOARD_NEWS_ATTENTION, vec![hostname]),
            attention_link(&change.hostname, attention, shown),
        ],
        What::RepositoryNeedsAttention(attention) => vec![
            words(msg::UI_DASHBOARD_NEWS_ATTENTION, vec![hostname]),
            repository_words(attention, Some(&change.hostname)),
        ],
        What::ConditionsLeftOut(count) => {
            vec![unnamed_link(&change.hostname, Unnamed::LeftOut(*count))]
        }
        What::Offline => vec![words(msg::UI_DASHBOARD_NEWS_OFFLINE, vec![hostname])],
        What::Online => vec![words(msg::UI_DASHBOARD_NEWS_ONLINE, vec![hostname])],
    }
}

#[cfg(test)]
mod tests;

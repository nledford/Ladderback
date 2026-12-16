//! What a row of the Operations page says (technical design §4.4): the name
//! its row header gives the operation, the label of its Cancel button, the
//! facts of what a run that succeeded produced, and how the page announces
//! the run's end. Which message, and with which values, is decided here, on
//! the host; `operations_page.rs` renders it.

pub(crate) mod details;
pub(crate) mod first_read;
pub(crate) mod hub_log;
pub(crate) mod run_log;

use api::{ErrorCode, ErrorDto, MsgArg, OperationResultDto, OperationSummaryDto, RestoredToDto};
use l10n::{Localizer, MessageId, msg};

use crate::announcer::Politeness;
use crate::components::link::rules::{Destination, Matching};
use crate::components::tree::rules::encoded;
use crate::repositories::Sentence;
use crate::wording::Words;

/// How many hex digits of a snapshot's ID name it, as rustic shows one.
const SNAPSHOT_DIGITS: usize = 8;

/// What a row's header names an operation by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Name {
    /// A backup, by its plan's ID as `config.toml` writes it, shown as it came.
    Plan(String),
    /// Anything else, by what ran and the repository it ran on.
    Words(Words),
}

/// The name of `operation`'s row: a backup by its plan; a restore the log
/// kept the entry and the target of by that entry, its repository and where
/// it went (#813); and a maintenance run, any other restore or a download by
/// what ran and the alias of its repository, or by what ran alone when the
/// log has no alias for it (a run an earlier version logged).
pub(crate) fn name(operation: &OperationSummaryDto) -> Name {
    if let Some(plan) = plan_of(operation) {
        return Name::Plan(plan.to_owned());
    }
    Name::Words(
        restore_from(operation, msg::UI_OPERATION_RESTORE_OF)
            .unwrap_or_else(|| by_kind(operation, msg::UI_OPERATION_OF, msg::UI_OPERATION)),
    )
}

/// The label of the button that cancels `operation`, named as its row is, so
/// each Cancel on the page says which run it stops (WCAG 2.4.6).
pub(crate) fn cancel_label(operation: &OperationSummaryDto) -> Words {
    if let Some(plan) = plan_of(operation) {
        return Words {
            id: msg::UI_CANCEL_PLAN,
            args: vec![("plan", text(plan))],
        };
    }
    restore_from(operation, msg::UI_CANCEL_OPERATION_RESTORE_OF).unwrap_or_else(|| {
        by_kind(
            operation,
            msg::UI_CANCEL_OPERATION_OF,
            msg::UI_CANCEL_OPERATION,
        )
    })
}

/// The name of `operation`'s progress bar: what it measures, a backup's, a
/// check's, a prune's, and which run it is about, named as its row and its
/// Cancel button are, so a screen reader that reaches one of two running
/// backups' bars hears which (WCAG 2.4.6; §4.5; §16, decision 83).
pub(crate) fn progress_label(operation: &OperationSummaryDto) -> Words {
    if let Some(plan) = plan_of(operation) {
        return fact(msg::UI_PLAN_PROGRESS, "plan", text(plan));
    }
    restore_from(operation, msg::UI_OPERATION_PROGRESS_RESTORE_OF).unwrap_or_else(|| {
        by_kind(
            operation,
            msg::UI_OPERATION_PROGRESS_OF,
            msg::UI_OPERATION_PROGRESS,
        )
    })
}

/// The facts of `operation` its Result cell lists, in order: the entry of a
/// snapshot a restore or a download read (#847), then what it produced, none
/// for a run that has not succeeded, then the location it used when its
/// repository has several (decision 80), the entry and the location whatever
/// became of the run. A fact the log did not keep, such as the bytes a backup
/// an earlier version ran went through, is left out, never shown as zero.
pub(crate) fn result(operation: &OperationSummaryDto) -> Vec<Words> {
    let mut facts: Vec<Words> = operation
        .entry
        .iter()
        .map(|entry| Words {
            id: msg::UI_RESULT_ENTRY,
            args: vec![("entry", text(entry))],
        })
        .collect();
    if let Some(done) = &operation.result {
        facts.extend(produced(done));
    }
    if let Some((used, count)) = operation.used_location() {
        facts.push(Words {
            id: msg::UI_RESULT_USED_LOCATION,
            args: vec![
                ("position", MsgArg::Count(u64::from(used.position))),
                (
                    "count",
                    MsgArg::Count(u64::try_from(count).unwrap_or(u64::MAX)),
                ),
                ("address", text(&used.address)),
            ],
        });
    }
    facts
}

/// What a row's Result cell holds (#430): nothing; one item, said as a
/// sentence; or two or more, said as a list, one an item. A list of one is
/// heard as a list and draws a marker that sets nothing apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Said<T> {
    Nothing,
    One(T),
    List(Vec<T>),
}

impl<T> Said<T> {
    /// `items`, in their order, as the cell says them.
    pub(crate) fn of(mut items: Vec<T>) -> Self {
        match items.len() {
            0 => Self::Nothing,
            1 => items.pop().map_or(Self::Nothing, Self::One),
            _ => Self::List(items),
        }
    }
}

/// Why `operation` failed, as its Result cell says it before any fact: its
/// failure in the catalog's words, with the engine's own marked as English;
/// none for a run that didn't fail.
pub(crate) fn failure(localizer: &Localizer, operation: &OperationSummaryDto) -> Option<Sentence> {
    operation
        .failure
        .as_ref()
        .map(|failure| failure_sentence(localizer, failure))
}

/// An operation's failure in the catalog's words, with the engine's own
/// marked as English: the sentence this machine's Operations page says,
/// and the hub's page of a paired machine says of the machine's failure
/// (decision 187).
pub(crate) fn failure_sentence(localizer: &Localizer, failure: &ErrorDto) -> Sentence {
    let args: Vec<(String, MsgArg)> = failure
        .args
        .iter()
        .map(|(name, arg)| (name.clone(), arg.clone()))
        .collect();
    crate::routes::refused_sentence(localizer, failure.code, &args, failure.detail.as_deref())
}

/// What a run that succeeded produced, then how long it took.
fn produced(result: &OperationResultDto) -> Vec<Words> {
    let mut facts = Vec::new();
    let duration_ms = match result {
        OperationResultDto::Backup {
            files,
            bytes,
            duration_ms,
            snapshot,
            bytes_processed,
        } => {
            // Cut at a character, never inside one: the wire could carry any
            // text, and an empty one names nothing.
            let short: String = snapshot
                .as_deref()
                .unwrap_or_default()
                .chars()
                .take(SNAPSHOT_DIGITS)
                .collect();
            if !short.is_empty() {
                facts.push(fact(msg::UI_RESULT_SNAPSHOT, "snapshot", text(&short)));
            }
            facts.push(fact(msg::UI_RESULT_FILES, "files", MsgArg::Count(*files)));
            if let Some(processed) = bytes_processed {
                facts.push(fact(
                    msg::UI_RESULT_PROCESSED,
                    "bytes",
                    MsgArg::Bytes(*processed),
                ));
            }
            facts.push(fact(msg::UI_RESULT_ADDED, "bytes", MsgArg::Bytes(*bytes)));
            duration_ms
        }
        OperationResultDto::Prune {
            packs_deleted,
            duration_ms,
        } => {
            facts.push(fact(
                msg::UI_RESULT_PACKS_DELETED,
                "packs",
                MsgArg::Count(*packs_deleted),
            ));
            duration_ms
        }
        OperationResultDto::Check {
            errors,
            warnings,
            duration_ms,
        } => {
            if *errors > 0 {
                facts.push(fact(
                    msg::UI_RESULT_CHECK_ERRORS,
                    "errors",
                    MsgArg::Count(*errors),
                ));
            }
            if *warnings > 0 {
                facts.push(fact(
                    msg::UI_RESULT_CHECK_UNTIDY,
                    "warnings",
                    MsgArg::Count(*warnings),
                ));
            }
            if facts.is_empty() {
                facts.push(Words {
                    id: msg::UI_RESULT_CHECK_CLEAN,
                    args: Vec::new(),
                });
            }
            duration_ms
        }
        OperationResultDto::Forget {
            removed,
            duration_ms,
        } => {
            facts.push(fact(
                msg::UI_RESULT_REMOVED,
                "removed",
                MsgArg::Count(*removed),
            ));
            duration_ms
        }
        OperationResultDto::Adopt {
            rewritten,
            duration_ms,
        } => {
            facts.push(fact(
                msg::UI_RESULT_ADOPTED,
                "rewritten",
                MsgArg::Count(*rewritten),
            ));
            duration_ms
        }
        OperationResultDto::Restore {
            files,
            bytes,
            duration_ms,
        } => {
            facts.push(fact(
                msg::UI_RESULT_RESTORED,
                "files",
                MsgArg::Count(*files),
            ));
            facts.push(fact(msg::UI_RESULT_WRITTEN, "bytes", MsgArg::Bytes(*bytes)));
            duration_ms
        }
    };
    facts.push(fact(
        msg::UI_RESULT_TOOK,
        "duration",
        MsgArg::DurationMs(*duration_ms),
    ));
    facts
}

/// How the end of `operation`, which the page saw still going, is announced:
/// as what ran, so the end of a check is not told as a backup's, and a
/// restore the log kept the entry and the target of by both (#813). A
/// failure is said assertively; a cancellation and a finish (warnings
/// included: they are the row's own story) politely.
pub(crate) fn end(operation: &OperationSummaryDto) -> (Politeness, Words) {
    let (politeness, id, restore_id) = match operation.status.as_str() {
        "failed" => (
            Politeness::Assertive,
            msg::UI_OPERATION_FAILED,
            msg::UI_OPERATION_RESTORE_FAILED,
        ),
        "cancelled" => (
            Politeness::Polite,
            msg::UI_OPERATION_CANCELED,
            msg::UI_OPERATION_RESTORE_CANCELED,
        ),
        _ => (
            Politeness::Polite,
            msg::UI_OPERATION_FINISHED,
            msg::UI_OPERATION_RESTORE_FINISHED,
        ),
    };
    let words = restore_to(operation, restore_id).unwrap_or_else(|| Words {
        id,
        args: named_kind(&operation.kind, &operation.plan, "unnamed-backup"),
    });
    (politeness, words)
}

/// The sentence a start's or a cancel's settle-poll says when it runs out
/// (#1518): of a backup, by its plan; of anything else, a backup the log
/// keeps no plan for included, of the run. `kind` is the wire text of what
/// ran, `plan` its plan's ID, empty for none.
pub(crate) fn still_waiting(kind: &str, plan: &str) -> Words {
    Words {
        id: msg::UI_STILL_WAITING,
        args: named_kind(kind, plan, "other"),
    }
}

/// The `kind` and `plan` arguments of a sentence about a run's end: a backup
/// with its plan, a backup with none as `unnamed`, so no sentence is left
/// with a hole where its plan goes, and anything else as what ran.
fn named_kind(kind: &str, plan: &str, unnamed: &str) -> Vec<(&'static str, MsgArg)> {
    match (kind, plan) {
        ("backup", "") => vec![("kind", text(unnamed))],
        ("backup", plan) => vec![("kind", text(kind)), ("plan", text(plan))],
        _ => vec![("kind", text(kind))],
    }
}

/// What a plan's start button does now, from the runs of the history the
/// page shows (decision 75, point 4; #1518): a run started by hand waits
/// behind a running run of its plan, and is refused while one waits. The
/// order is how far a plan's runs go: a waiting run wins over a running one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum StartAction {
    /// No run of the plan is going: a press starts one.
    Start,
    /// A run of the plan runs and none waits: a press queues one after it.
    Queue,
    /// A run of the plan waits for its turn: a press starts nothing.
    Waiting,
}

impl StartAction {
    /// The button's words, which are its name: what a press does.
    pub(crate) fn label(self) -> MessageId {
        match self {
            Self::Start => msg::UI_START_PLAN,
            Self::Queue => msg::UI_START_PLAN_QUEUES,
            Self::Waiting => msg::UI_START_PLAN_WAITING,
        }
    }
}

/// A start of `plan` the daemon took, which the page follows while it waits
/// for the run's end (#1518). Until the history the page shows holds the
/// run, the run counts as the press made it, a run that runs after a press
/// that started one and a waiting one after a press that queued one, then as
/// the daemon's latest reading has it, so a paused page's button answers its
/// reader's own press too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SentStart {
    operation: String,
    plan: String,
    counts_as: StartAction,
    replied: bool,
}

impl SentStart {
    /// The start the daemon answered with `operation`, after a press of the
    /// button of `plan` while it read `pressed`.
    pub(crate) fn new(operation: String, plan: &str, pressed: StartAction) -> Self {
        let counts_as = match pressed {
            StartAction::Start => StartAction::Queue,
            StartAction::Queue | StartAction::Waiting => StartAction::Waiting,
        };
        Self {
            operation,
            plan: plan.to_owned(),
            counts_as,
            replied: false,
        }
    }

    /// Takes in a reading of the daemon's history, `runs`: the run now counts
    /// as the reading has it, and the first reading that holds it gives the
    /// reply, which says what the daemon did, never what the button guessed.
    /// A run that waits behind a running run of its plan was queued; any
    /// other was started, one that waits for the daemon to take it up
    /// included, as a run's turn comes at once when its plan has none running.
    pub(crate) fn heard<'a>(
        &mut self,
        runs: impl IntoIterator<Item = &'a OperationSummaryDto>,
    ) -> Option<MessageId> {
        let (status, behind) = standing(&self.operation, &self.plan, runs);
        let status = status?;
        self.counts_as = match status {
            "queued" => StartAction::Waiting,
            "running" => StartAction::Queue,
            _ => StartAction::Start,
        };
        if std::mem::replace(&mut self.replied, true) {
            return None;
        }
        Some(if status == "queued" && behind {
            msg::UI_BACKUP_QUEUED
        } else {
            msg::UI_BACKUP_STARTED
        })
    }

    /// Whether the page says it is still waiting for the run's end once its
    /// wait ran out with `runs` the last reading: not while the run waits
    /// behind a running run of its plan, which is what it was queued to do.
    pub(crate) fn owes_still_waiting<'a>(
        &self,
        runs: impl IntoIterator<Item = &'a OperationSummaryDto>,
    ) -> bool {
        let (status, behind) = standing(&self.operation, &self.plan, runs);
        !(status == Some("queued") && behind)
    }
}

/// Where `operation`, a run of `plan`, stands in `runs`: its status, none
/// when `runs` don't hold it, and whether another run of the plan runs.
fn standing<'a>(
    operation: &str,
    plan: &str,
    runs: impl IntoIterator<Item = &'a OperationSummaryDto>,
) -> (Option<&'a str>, bool) {
    let mut status = None;
    let mut behind = false;
    for run in runs {
        if run.id == operation {
            status = Some(run.status.as_str());
        } else if plan_of(run) == Some(plan) && run.status == "running" {
            behind = true;
        }
    }
    (status, behind)
}

/// The start the button of a plan follows, `shown`, now that `start` was
/// heard again: `start` itself, unless a later start took its place.
pub(crate) fn follow(shown: &mut Option<SentStart>, start: &SentStart) {
    if let Some(shown) = shown.as_mut()
        && shown.operation == start.operation
    {
        start.clone_into(shown);
    }
}

/// Lets go of the start the button of a plan follows once the page has
/// stopped waiting for the end of `operation`, unless a later start took its
/// place: from then on the rows alone decide, so a run the history never
/// shows, or one gone from its first page, holds no button for good.
pub(crate) fn settled(shown: &mut Option<SentStart>, operation: &str) {
    if shown
        .as_ref()
        .is_some_and(|shown| shown.operation == operation)
    {
        *shown = None;
    }
}

/// What the start button of `plan` does, given the `runs` the page shows and
/// the start it follows (`sent`): a queued run of the plan waits, and wins
/// over a running one; else a running run queues the next; else a press
/// starts one. A start the rows don't hold yet counts as it stands
/// (`SentStart`), so a run it started counts as running, never as waiting.
pub(crate) fn start_action<'a>(
    plan: &str,
    runs: impl IntoIterator<Item = &'a OperationSummaryDto>,
    sent: Option<&SentStart>,
) -> StartAction {
    let mut action = StartAction::Start;
    let mut sent_seen = false;
    for run in runs {
        sent_seen |= sent.is_some_and(|sent| sent.operation == run.id);
        if plan_of(run) != Some(plan) {
            continue;
        }
        match run.status.as_str() {
            "queued" => return StartAction::Waiting,
            "running" => action = StartAction::Queue,
            _ => {}
        }
    }
    match sent {
        Some(sent) if !sent_seen => action.max(sent.counts_as),
        _ => action,
    }
}

/// Whether a start refused with `code` has the page read the history
/// again: a run of the plan waits that the page hadn't heard of, started
/// elsewhere, so its start button says so from then on (#1518).
pub(crate) fn refusal_asks_for_the_history(code: ErrorCode) -> bool {
    code == ErrorCode::PlanRunWaiting
}

/// Message `id` with a restore's entry and where it went (`to`: `in-place`,
/// or `folder` with the `folder`), when `operation` is a restore the log
/// kept both of (#813); none otherwise, as for a restore an earlier version
/// logged.
fn restore_to(operation: &OperationSummaryDto, id: MessageId) -> Option<Words> {
    if operation.kind != "restore" {
        return None;
    }
    let entry = operation.entry.as_deref()?;
    let mut args = vec![("entry", text(entry))];
    match operation.restored_to.as_ref()? {
        RestoredToDto::InPlace => args.push(("to", text("in-place"))),
        RestoredToDto::Folder { path } => {
            args.push(("to", text("folder")));
            args.push(("folder", text(path)));
        }
    }
    Some(Words { id, args })
}

/// [`restore_to`] with the alias of the repository the restore read too,
/// when the log kept it.
fn restore_from(operation: &OperationSummaryDto, id: MessageId) -> Option<Words> {
    let repository = operation.repository.as_deref()?;
    let mut words = restore_to(operation, id)?;
    words.args.push(("repository", text(repository)));
    Some(words)
}

/// The plan a backup's row is named by; none for any other run, or for a
/// backup with no plan to name it by.
fn plan_of(operation: &OperationSummaryDto) -> Option<&str> {
    (operation.kind == "backup" && !operation.plan.is_empty()).then_some(operation.plan.as_str())
}

/// Message `of` with what ran and the alias of its repository, or `alone`
/// with what ran when the log keeps no alias for it.
fn by_kind(operation: &OperationSummaryDto, of: MessageId, alone: MessageId) -> Words {
    let kind = ("kind", text(&operation.kind));
    match &operation.repository {
        Some(repository) => Words {
            id: of,
            args: vec![kind, ("repository", text(repository))],
        },
        None => Words {
            id: alone,
            args: vec![kind],
        },
    }
}

/// Message `id` with its one variable.
fn fact(id: MessageId, name: &'static str, value: MsgArg) -> Words {
    Words {
        id,
        args: vec![(name, value)],
    }
}

fn text(value: &str) -> MsgArg {
    MsgArg::Text(value.to_owned())
}

/// Where an operation's row links to: its page, `/operations/{id}` with the
/// ID percent-encoded, or `None` for an ID the link's rules refuse even so
/// (empty, `.` or `..`), and the row shows its name as text. The daemon's
/// IDs are UUIDs; the page doesn't trust the wire to keep to that.
pub(crate) fn page_link(id: &str) -> Option<Destination> {
    if id.is_empty() {
        return None;
    }
    Destination::route(&format!("/operations/{}", encoded(id)), Matching::Exact)
}

#[cfg(test)]
mod tests {
    use api::{MsgArg, OperationResultDto};
    use l10n::{Localizer, MessageId, msg};

    use super::*;
    use crate::routes::text_with;

    fn summary(
        kind: &str,
        plan: &str,
        repository: Option<&str>,
        result: Option<OperationResultDto>,
    ) -> OperationSummaryDto {
        OperationSummaryDto {
            id: "018f0000-0000-7000-8000-000000000192".to_owned(),
            plan: plan.to_owned(),
            kind: kind.to_owned(),
            status: if result.is_some() {
                "succeeded"
            } else {
                "running"
            }
            .to_owned(),
            queued_at: "2026-11-09T10:00:00Z".to_owned(),
            started_at: Some("2026-11-09T10:00:01Z".to_owned()),
            finished_at: result.is_some().then(|| "2026-11-09T10:01:06Z".to_owned()),
            warning_codes: Vec::new(),
            failure_code: None,
            failure: None,
            result,
            repository: repository.map(str::to_owned),
            locations: Vec::new(),
            entry: None,
            restored_to: None,
        }
    }

    fn said(id: MessageId, args: &[(&'static str, MsgArg)]) -> Words {
        Words {
            id,
            args: args.to_vec(),
        }
    }

    fn text(value: &str) -> MsgArg {
        MsgArg::Text(value.to_owned())
    }

    /// What `words` read in English, without the isolation marks a reader
    /// never hears.
    fn english(words: &Words) -> String {
        text_with(&Localizer::new(&[]), words.id, &words.args).replace(['\u{2068}', '\u{2069}'], "")
    }

    fn backed_up(snapshot: Option<&str>, bytes_processed: Option<u64>) -> OperationResultDto {
        OperationResultDto::Backup {
            files: 3,
            bytes: 4096,
            duration_ms: 65_000,
            snapshot: snapshot.map(str::to_owned),
            bytes_processed,
        }
    }

    #[test]
    fn a_backups_row_is_named_by_its_plan() {
        let backup = summary("backup", "home", None, None);
        assert_eq!(name(&backup), Name::Plan("home".to_owned()));
        assert_eq!(
            cancel_label(&backup),
            said(msg::UI_CANCEL_PLAN, &[("plan", text("home"))])
        );
    }

    #[test]
    fn a_maintenance_row_is_named_by_what_ran_and_the_alias_of_its_repository() {
        for kind in ["check", "prune", "forget", "adopt"] {
            let run = summary(kind, "", Some("demo"), None);
            let args = [("kind", text(kind)), ("repository", text("demo"))];
            assert_eq!(
                name(&run),
                Name::Words(said(msg::UI_OPERATION_OF, &args)),
                "{kind}"
            );
            assert_eq!(
                cancel_label(&run),
                said(msg::UI_CANCEL_OPERATION_OF, &args),
                "{kind}"
            );
        }
        let Name::Words(check) = name(&summary("check", "", Some("demo"), None)) else {
            panic!("a check is named in words");
        };
        assert_eq!(english(&check), "Check of demo");
    }

    /// A bar is named for what it measures and which run it is about, as its
    /// row is: a check's bar is never called a backup's, and two running
    /// backups' bars are told apart by their plans (WCAG 2.4.6).
    #[test]
    fn a_progress_bar_is_named_for_what_it_measures_and_its_run() {
        for (kind, english_name) in [
            ("backup", "Backup progress of home"),
            ("check", "Check progress of demo"),
            ("prune", "Prune progress of demo"),
            ("forget", "Forget progress in demo"),
            ("adopt", "Adoption progress in demo"),
            ("init", "Operation progress on demo"),
        ] {
            let label = progress_label(&summary(kind, "home", Some("demo"), None));
            assert_eq!(english(&label), english_name, "{kind}");
        }
        // A run the log names no plan or repository for is named by what ran.
        for (kind, english_name) in [
            ("backup", "Backup progress"),
            ("check", "Check progress"),
            ("init", "Operation progress"),
        ] {
            let label = progress_label(&summary(kind, "", None, None));
            assert_eq!(english(&label), english_name, "{kind}");
        }
    }

    #[test]
    fn a_row_the_log_names_no_repository_for_is_named_by_what_ran() {
        // A check an earlier version logged, before the alias was kept.
        let run = summary("check", "", None, None);
        assert_eq!(
            name(&run),
            Name::Words(said(msg::UI_OPERATION, &[("kind", text("check"))]))
        );
        assert_eq!(
            cancel_label(&run),
            said(msg::UI_CANCEL_OPERATION, &[("kind", text("check"))])
        );
        // A backup with no plan to name it by is named as a backup.
        let planless = summary("backup", "", None, None);
        assert_eq!(
            name(&planless),
            Name::Words(said(msg::UI_OPERATION, &[("kind", text("backup"))]))
        );
    }

    /// A restore's and a download's rows are named by what ran and the
    /// repository it read, as a maintenance run's are, and so is the Cancel
    /// button of each, never as a generic operation (#893).
    #[test]
    fn a_restore_and_a_download_are_named_by_what_ran_and_the_repository_they_read() {
        for (kind, row, cancel) in [
            (
                "restore",
                "Restore from demo",
                "Cancel the restore from demo",
            ),
            (
                "download",
                "Download from demo",
                "Cancel the download from demo",
            ),
        ] {
            let run = summary(kind, "", Some("demo"), None);
            let Name::Words(named) = name(&run) else {
                panic!("a {kind} is named in words");
            };
            assert_eq!(english(&named), row, "{kind}");
            assert_eq!(english(&cancel_label(&run)), cancel, "{kind}");
        }
    }

    /// A restore an earlier version logged kept no alias: its row and its
    /// Cancel button are named by what ran alone (#893).
    #[test]
    fn a_restore_or_a_download_the_log_names_no_repository_for_is_named_by_what_ran() {
        for (kind, row, cancel) in [
            ("restore", "Restore", "Cancel the restore"),
            ("download", "Download", "Cancel the download"),
        ] {
            let run = summary(kind, "", None, None);
            let Name::Words(named) = name(&run) else {
                panic!("a {kind} is named in words");
            };
            assert_eq!(english(&named), row, "{kind}");
            assert_eq!(english(&cancel_label(&run)), cancel, "{kind}");
        }
    }

    /// A restore's and a download's progress bars are named as their rows
    /// are (WCAG 2.4.6, #893).
    #[test]
    fn a_restores_and_a_downloads_progress_bars_are_named_for_what_ran() {
        for (kind, repository, english_name) in [
            ("restore", Some("demo"), "Restore progress from demo"),
            ("download", Some("demo"), "Download progress from demo"),
            ("restore", None, "Restore progress"),
            ("download", None, "Download progress"),
        ] {
            let label = progress_label(&summary(kind, "", repository, None));
            assert_eq!(english(&label), english_name, "{kind} {repository:?}");
        }
    }

    #[test]
    fn a_finished_backup_shows_its_snapshot_its_counts_and_how_long_it_took() {
        let snapshot = "1a2b3c4d".repeat(8);
        let backup = summary(
            "backup",
            "home",
            None,
            Some(backed_up(Some(&snapshot), Some(65_536))),
        );
        assert_eq!(
            result(&backup),
            [
                said(msg::UI_RESULT_SNAPSHOT, &[("snapshot", text("1a2b3c4d"))]),
                said(msg::UI_RESULT_FILES, &[("files", MsgArg::Count(3))]),
                said(
                    msg::UI_RESULT_PROCESSED,
                    &[("bytes", MsgArg::Bytes(65_536))]
                ),
                said(msg::UI_RESULT_ADDED, &[("bytes", MsgArg::Bytes(4096))]),
                said(
                    msg::UI_RESULT_TOOK,
                    &[("duration", MsgArg::DurationMs(65_000))]
                ),
            ]
        );
        assert_eq!(
            result(&backup).iter().map(english).collect::<Vec<_>>(),
            [
                "Snapshot 1a2b3c4d",
                "3 files",
                "64 KiB processed",
                "4 KiB added",
                "Took 1 min 5 s",
            ]
        );
    }

    #[test]
    fn a_backup_the_log_kept_less_of_shows_only_what_it_kept() {
        let old = summary("backup", "home", None, Some(backed_up(None, None)));
        assert_eq!(
            result(&old),
            [
                said(msg::UI_RESULT_FILES, &[("files", MsgArg::Count(3))]),
                said(msg::UI_RESULT_ADDED, &[("bytes", MsgArg::Bytes(4096))]),
                said(
                    msg::UI_RESULT_TOOK,
                    &[("duration", MsgArg::DurationMs(65_000))]
                ),
            ]
        );
    }

    #[test]
    fn a_snapshot_id_is_cut_at_a_character_never_inside_one() {
        // Not what the daemon sends, but what the wire could carry: a cut
        // through a character would be a panic in the page.
        let odd = summary(
            "backup",
            "home",
            None,
            Some(backed_up(Some("ééééééééé"), None)),
        );
        assert_eq!(
            result(&odd).first(),
            Some(&said(
                msg::UI_RESULT_SNAPSHOT,
                &[("snapshot", text("éééééééé"))]
            ))
        );
        // Shorter than the cut, it is shown whole; empty, not at all.
        let short = summary("backup", "home", None, Some(backed_up(Some("1a2b"), None)));
        assert_eq!(
            result(&short).first(),
            Some(&said(
                msg::UI_RESULT_SNAPSHOT,
                &[("snapshot", text("1a2b"))]
            ))
        );
        let empty = summary("backup", "home", None, Some(backed_up(Some(""), None)));
        assert_eq!(
            result(&empty).first(),
            Some(&said(msg::UI_RESULT_FILES, &[("files", MsgArg::Count(3))]))
        );
    }

    #[test]
    fn a_check_that_found_nothing_says_so() {
        let check = summary(
            "check",
            "",
            Some("demo"),
            Some(OperationResultDto::Check {
                errors: 0,
                warnings: 0,
                duration_ms: 1_000,
            }),
        );
        let facts = result(&check);
        assert_eq!(
            facts,
            [
                said(msg::UI_RESULT_CHECK_CLEAN, &[]),
                said(
                    msg::UI_RESULT_TOOK,
                    &[("duration", MsgArg::DurationMs(1_000))]
                ),
            ]
        );
        assert_eq!(english(&facts[0]), "The check found nothing wrong");
    }

    #[test]
    fn a_check_that_found_something_counts_only_what_it_found() {
        let found = |errors, warnings| {
            result(&summary(
                "check",
                "",
                Some("demo"),
                Some(OperationResultDto::Check {
                    errors,
                    warnings,
                    duration_ms: 1_000,
                }),
            ))
        };
        let took = said(
            msg::UI_RESULT_TOOK,
            &[("duration", MsgArg::DurationMs(1_000))],
        );
        let errors = |n| said(msg::UI_RESULT_CHECK_ERRORS, &[("errors", MsgArg::Count(n))]);
        let untidy = |n| {
            said(
                msg::UI_RESULT_CHECK_UNTIDY,
                &[("warnings", MsgArg::Count(n))],
            )
        };
        assert_eq!(found(2, 0), [errors(2), took.clone()]);
        assert_eq!(found(0, 1), [untidy(1), took.clone()]);
        assert_eq!(found(1, 3), [errors(1), untidy(3), took]);
    }

    #[test]
    fn a_prune_a_forget_and_an_adoption_count_what_they_did() {
        let took = said(
            msg::UI_RESULT_TOOK,
            &[("duration", MsgArg::DurationMs(2_000))],
        );
        for (kind, done, fact) in [
            (
                "prune",
                OperationResultDto::Prune {
                    packs_deleted: 4,
                    duration_ms: 2_000,
                },
                said(msg::UI_RESULT_PACKS_DELETED, &[("packs", MsgArg::Count(4))]),
            ),
            (
                "forget",
                OperationResultDto::Forget {
                    removed: 5,
                    duration_ms: 2_000,
                },
                said(msg::UI_RESULT_REMOVED, &[("removed", MsgArg::Count(5))]),
            ),
            (
                "adopt",
                OperationResultDto::Adopt {
                    rewritten: 6,
                    duration_ms: 2_000,
                },
                said(msg::UI_RESULT_ADOPTED, &[("rewritten", MsgArg::Count(6))]),
            ),
        ] {
            let run = summary(kind, "", Some("demo"), Some(done));
            assert_eq!(result(&run), [fact, took.clone()], "{kind}");
        }
    }

    #[test]
    fn a_restore_counts_the_files_and_bytes_it_wrote() {
        let done = OperationResultDto::Restore {
            files: 7,
            bytes: 2_048,
            duration_ms: 2_000,
        };
        let run = summary("restore", "", Some("demo"), Some(done));
        assert_eq!(
            result(&run),
            [
                said(msg::UI_RESULT_RESTORED, &[("files", MsgArg::Count(7))]),
                said(msg::UI_RESULT_WRITTEN, &[("bytes", MsgArg::Bytes(2_048))]),
                said(
                    msg::UI_RESULT_TOOK,
                    &[("duration", MsgArg::DurationMs(2_000))]
                ),
            ]
        );
    }

    /// A restore's or a download's row names the entry it read first, as
    /// the log kept it, before what it wrote, whatever became of the run
    /// (#847).
    #[test]
    fn a_restore_names_the_entry_it_read_before_what_it_wrote() {
        let entry = said(msg::UI_RESULT_ENTRY, &[("entry", text("/home/docs"))]);
        let done = OperationResultDto::Restore {
            files: 7,
            bytes: 2_048,
            duration_ms: 2_000,
        };
        let restored =
            summary("restore", "", Some("demo"), Some(done)).with_entry("/home/docs".to_owned());
        let facts = result(&restored);
        assert_eq!(facts.len(), 4, "{facts:?}");
        assert_eq!(facts.first(), Some(&entry));
        assert_eq!(
            english(&entry),
            "Entry /home/docs",
            "the words the Operations page shows"
        );

        let mut failed =
            summary("download", "", Some("demo"), None).with_entry("/home/docs".to_owned());
        "failed".clone_into(&mut failed.status);
        assert_eq!(result(&failed), [entry]);
    }

    #[test]
    fn a_run_without_a_result_shows_none() {
        assert_eq!(result(&summary("check", "", Some("demo"), None)), []);
    }

    fn tried(position: u8, address: &str, outcome: &str) -> api::LocationTriedDto {
        api::LocationTriedDto {
            position,
            address: address.to_owned(),
            outcome: outcome.to_owned(),
            source: None,
        }
    }

    /// The row names the location a run used, with its address as the run
    /// recorded it, after what the run produced, and whatever became of the
    /// run: a failed one went there too (decision 80).
    #[test]
    fn a_run_on_a_repository_of_several_locations_names_the_one_it_used() {
        let locations = vec![
            tried(1, "/srv/lan", "silent"),
            tried(2, "/srv/public", "used"),
        ];
        let used = said(
            msg::UI_RESULT_USED_LOCATION,
            &[
                ("position", MsgArg::Count(2)),
                ("count", MsgArg::Count(2)),
                ("address", text("/srv/public")),
            ],
        );
        let mut done = summary(
            "prune",
            "",
            Some("demo"),
            Some(OperationResultDto::Prune {
                packs_deleted: 4,
                duration_ms: 2_000,
            }),
        );
        done.locations.clone_from(&locations);
        let facts = result(&done);
        assert_eq!(facts.len(), 3, "{facts:?}");
        assert_eq!(facts.last(), Some(&used));
        assert_eq!(
            english(&used),
            "Used location 2 of 2: /srv/public",
            "the words the Operations page shows"
        );

        let mut failed = summary("check", "", Some("demo"), None);
        "failed".clone_into(&mut failed.status);
        failed.locations.clone_from(&locations);
        assert_eq!(result(&failed), [used]);

        // A run whose choice used none names none.
        failed.locations = vec![
            tried(1, "/srv/lan", "silent"),
            tried(2, "/srv/public", "silent"),
        ];
        assert_eq!(result(&failed), []);
    }

    /// A failed run's row lists no facts in its Result: it says only why
    /// the run failed, which [`failure`] gives.
    #[test]
    fn a_failed_run_shows_no_result_and_no_failure() {
        let mut failed = summary("check", "", Some("demo"), None);
        "failed".clone_into(&mut failed.status);
        failed.finished_at = Some("2026-11-09T10:01:06Z".to_owned());
        failed.failure = Some(api::ErrorDto::new(
            api::ErrorCode::EngineUnavailable,
            [],
            None,
        ));
        assert_eq!(result(&failed), []);
    }

    /// A failed run's Result says why first: its failure in the catalog's
    /// words, with the engine's own marked as English (WCAG 3.1.2). A run
    /// that didn't fail says no failure.
    #[test]
    fn a_failed_runs_row_says_why_in_the_catalogs_words_with_the_engines_marked() {
        let localizer = Localizer::new(&[]);
        let mut failed = summary("backup", "home", None, None);
        "failed".clone_into(&mut failed.status);
        failed.failure = Some(api::ErrorDto::new(
            api::ErrorCode::OperationFailed,
            [],
            Some("no key opens the repository".to_owned()),
        ));
        let said = failure(&localizer, &failed).expect("a failed run says why");
        assert_eq!(
            said.detail.as_ref().map(|(words, _)| words.as_str()),
            Some("no key opens the repository")
        );
        assert_eq!(
            said.plain().replace(['\u{2068}', '\u{2069}'], ""),
            "The operation failed: no key opens the repository"
        );
        failed.failure = Some(api::ErrorDto::new(
            api::ErrorCode::EngineExited,
            [("exit_code", MsgArg::Text("3".to_owned()))],
            None,
        ));
        let said = failure(&localizer, &failed).expect("a failed run says why");
        assert!(
            said.plain()
                .replace(['\u{2068}', '\u{2069}'], "")
                .contains("with exit status 3 "),
            "its arguments: {}",
            said.plain()
        );
        let running = summary("backup", "home", None, None);
        assert_eq!(failure(&localizer, &running), None);
    }

    #[test]
    fn the_end_of_a_run_is_announced_as_what_ran() {
        let ended = |kind: &str, status: &str| {
            let plan = if kind == "backup" { "home" } else { "" };
            let mut run = summary(kind, plan, Some("demo"), None);
            status.clone_into(&mut run.status);
            end(&run)
        };
        for kind in ["backup", "check", "prune", "forget", "adopt"] {
            let mut kind_arg = vec![("kind", text(kind))];
            if kind == "backup" {
                kind_arg.push(("plan", text("home")));
            }
            for (status, politeness, id) in [
                ("succeeded", Politeness::Polite, msg::UI_OPERATION_FINISHED),
                (
                    "succeeded-with-warnings",
                    Politeness::Polite,
                    msg::UI_OPERATION_FINISHED,
                ),
                ("cancelled", Politeness::Polite, msg::UI_OPERATION_CANCELED),
                ("failed", Politeness::Assertive, msg::UI_OPERATION_FAILED),
            ] {
                assert_eq!(
                    ended(kind, status),
                    (politeness, said(id, &kind_arg)),
                    "{kind} {status}"
                );
            }
        }
        let english_of = |kind, status| english(&ended(kind, status).1);
        assert_eq!(english_of("check", "succeeded"), "Check finished.");
        assert_eq!(english_of("prune", "failed"), "Prune failed.");
        assert_eq!(
            english_of("backup", "cancelled"),
            "Backup of home canceled."
        );
    }

    /// The end of a backup names its plan, and one the log keeps no plan
    /// for is told as a backup's, with no hole where its plan would go
    /// (#1518).
    #[test]
    fn the_end_of_a_backup_names_its_plan_or_none() {
        for (status, named, unnamed) in [
            ("succeeded", "Backup of home finished.", "Backup finished."),
            ("cancelled", "Backup of home canceled.", "Backup canceled."),
            ("failed", "Backup of home failed.", "Backup failed."),
        ] {
            for (plan, english_end) in [("home", named), ("", unnamed)] {
                let mut run = summary("backup", plan, Some("demo"), None);
                status.clone_into(&mut run.status);
                assert_eq!(english(&end(&run).1), english_end, "{status} {plan:?}");
            }
        }
    }

    /// The still-waiting sentence names a backup's plan, and only a
    /// backup's, and only when it has one (#1518).
    #[test]
    fn the_still_waiting_sentence_names_a_backups_plan_only() {
        let general = "Still waiting for Ladderback to say how the run ended.";
        for (kind, plan, english_waiting) in [
            (
                "backup",
                "home",
                "Still waiting for Ladderback to say how the backup of home ended.",
            ),
            ("backup", "", general),
            ("check", "home", general),
        ] {
            assert_eq!(
                english(&still_waiting(kind, plan)),
                english_waiting,
                "{kind} {plan:?}"
            );
        }
    }

    /// A run of `plan` with the ID numbered `n`, of `kind`, in `status`.
    fn run_of(n: u32, kind: &str, plan: &str, status: &str) -> OperationSummaryDto {
        let mut run = summary(kind, plan, Some("demo"), None);
        run.id = format!("018f0000-0000-7000-8000-{n:012}");
        status.clone_into(&mut run.status);
        run
    }

    /// A plan's start button starts a run when none of the plan is going,
    /// queues one behind a running run, and starts nothing while one waits,
    /// whatever order the rows come in (decision 75, point 4; #1518).
    #[test]
    fn a_start_button_starts_queues_or_waits_by_the_plans_runs() {
        use StartAction::{Queue, Start, Waiting};
        let ended = run_of(1, "backup", "home", "succeeded");
        let running = run_of(2, "backup", "home", "running");
        let queued = run_of(3, "backup", "home", "queued");
        let others = [
            run_of(4, "backup", "docs", "running"),
            run_of(5, "backup", "docs", "queued"),
            run_of(6, "check", "home", "queued"),
            run_of(7, "backup", "", "queued"),
        ];
        for (runs, action) in [
            (vec![], Start),
            (vec![&ended], Start),
            (others.iter().collect(), Start),
            (vec![&running], Queue),
            (vec![&running, &ended], Queue),
            (vec![&queued], Waiting),
            (vec![&queued, &running], Waiting),
            (vec![&running, &queued], Waiting),
        ] {
            assert_eq!(start_action("home", runs.clone(), None), action, "{runs:?}");
        }
    }

    /// A start the rows the page shows don't hold yet counts as the press
    /// made it: a run that runs after a Start, so the focused button never
    /// says a run waits that doesn't, and a waiting one after a Queue. Once
    /// the rows hold it, they decide (#1518).
    #[test]
    fn a_start_the_rows_dont_hold_yet_counts_as_the_press_made_it() {
        use StartAction::{Queue, Start, Waiting};
        let ended = run_of(1, "backup", "home", "succeeded");
        let running = run_of(2, "backup", "home", "running");
        let queued = run_of(3, "backup", "home", "queued");
        let started = SentStart::new(running.id.clone(), "home", Start);
        let queued_start = SentStart::new(queued.id.clone(), "home", Queue);
        for (runs, sent, action) in [
            (vec![&ended], &started, Queue),
            (vec![&ended], &queued_start, Waiting),
            (vec![&running, &ended], &started, Queue),
            (vec![&queued, &running], &queued_start, Waiting),
        ] {
            assert_eq!(
                start_action("home", runs.clone(), Some(sent)),
                action,
                "{runs:?} {sent:?}"
            );
        }
        let mut done = run_of(2, "backup", "home", "succeeded");
        assert_eq!(
            start_action("home", [&done], Some(&started)),
            Start,
            "the rows hold it, ended"
        );
        "queued".clone_into(&mut done.status);
        assert_eq!(
            start_action("home", [&done], Some(&started)),
            Waiting,
            "the rows hold it, waiting, whatever the press made of it"
        );
        let other = run_of(4, "backup", "home", "queued");
        assert_eq!(
            start_action("home", [&other], Some(&started)),
            Waiting,
            "another run of the plan waits"
        );
    }

    /// A start the rows don't hold counts as the daemon's latest reading has
    /// it, as on a paused page, whose rows hold still (#1518).
    #[test]
    fn a_start_counts_as_the_daemons_latest_reading_has_it() {
        let mut start = SentStart::new(
            run_of(5, "backup", "home", "").id,
            "home",
            StartAction::Queue,
        );
        let shown = run_of(1, "backup", "home", "succeeded");
        for (status, action) in [
            ("running", StartAction::Queue),
            ("queued", StartAction::Waiting),
            ("succeeded", StartAction::Start),
            ("cancelled", StartAction::Start),
        ] {
            let read = run_of(5, "backup", "home", status);
            let _reply = start.heard([&read]);
            assert_eq!(
                start_action("home", [&shown], Some(&start)),
                action,
                "{status}"
            );
        }
        let _reply = start.heard([&run_of(5, "backup", "home", "running")]);
        let _reply = start.heard([&shown]);
        assert_eq!(
            start_action("home", [&shown], Some(&start)),
            StartAction::Queue,
            "a reading that doesn't hold it changes nothing"
        );
    }

    /// The reply to a start says what the daemon did, from the first reading
    /// that holds the run, and only once: queued when it waits behind a
    /// running run of its plan, started otherwise (#1518).
    #[test]
    fn the_reply_to_a_start_says_what_the_daemon_did() {
        let plan = [("plan", text("home"))];
        let reply = |runs: Vec<&OperationSummaryDto>| {
            let mut start = SentStart::new(
                run_of(5, "backup", "home", "").id,
                "home",
                StartAction::Start,
            );
            start.heard(runs).map(|id| english(&said(id, &plan)))
        };
        let running = run_of(1, "backup", "home", "running");
        let elsewhere = run_of(2, "backup", "docs", "running");
        let queued = run_of(5, "backup", "home", "queued");
        let started = "Backup of home started.";
        assert_eq!(reply(vec![&running]), None, "not held yet");
        assert_eq!(
            reply(vec![&queued, &running]).as_deref(),
            Some("Backup of home queued; it starts when the running one ends.")
        );
        assert_eq!(
            reply(vec![&running, &queued]).as_deref(),
            Some("Backup of home queued; it starts when the running one ends.")
        );
        assert_eq!(
            reply(vec![&queued]).as_deref(),
            Some(started),
            "its turn comes at once"
        );
        assert_eq!(
            reply(vec![&queued, &elsewhere]).as_deref(),
            Some(started),
            "another plan's run"
        );
        for status in ["running", "succeeded", "failed"] {
            let read = run_of(5, "backup", "home", status);
            assert_eq!(
                reply(vec![&read, &running]).as_deref(),
                Some(started),
                "{status}"
            );
        }
        let mut start = SentStart::new(queued.id.clone(), "home", StartAction::Queue);
        assert_eq!(start.heard([&running]), None, "not held yet");
        assert_eq!(
            start.heard([&queued, &running]),
            Some(msg::UI_BACKUP_QUEUED)
        );
        assert_eq!(start.heard([&queued, &running]), None, "said once");
    }

    /// A start a later one took the place of is neither followed nor let go
    /// of: the later one's button keeps it (#1518).
    #[test]
    fn a_button_follows_and_lets_go_of_its_latest_start_only() {
        let first = SentStart::new(
            run_of(1, "backup", "home", "").id,
            "home",
            StartAction::Start,
        );
        let second = SentStart::new(
            run_of(2, "backup", "home", "").id,
            "home",
            StartAction::Queue,
        );
        let mut heard = first.clone();
        let _reply = heard.heard([&run_of(1, "backup", "home", "queued")]);
        let mut shown = Some(first.clone());
        follow(&mut shown, &heard);
        assert_eq!(shown.as_ref(), Some(&heard), "followed");
        let mut shown = Some(second.clone());
        follow(&mut shown, &heard);
        assert_eq!(shown.as_ref(), Some(&second), "a later start's kept");
        let mut shown = None;
        follow(&mut shown, &heard);
        assert_eq!(shown, None, "one let go of stays let go of");
        let mut shown = Some(second.clone());
        settled(&mut shown, &first.operation);
        assert_eq!(shown.as_ref(), Some(&second), "a later start's kept");
        settled(&mut shown, &second.operation);
        assert_eq!(shown, None, "let go of");
    }

    /// Once its wait ran out, a start owes the still-waiting toast unless
    /// its run waits behind a running run of its plan, as it was queued to
    /// (#1518).
    #[test]
    fn a_start_queued_behind_its_plans_running_run_owes_no_still_waiting() {
        let start = SentStart::new(
            run_of(5, "backup", "home", "").id,
            "home",
            StartAction::Queue,
        );
        let running = run_of(1, "backup", "home", "running");
        let elsewhere = run_of(2, "backup", "docs", "running");
        let queued = run_of(5, "backup", "home", "queued");
        let its_own = run_of(5, "backup", "home", "running");
        assert!(!start.owes_still_waiting([&queued, &running]));
        assert!(!start.owes_still_waiting([&running, &queued]));
        assert!(
            start.owes_still_waiting([&queued]),
            "nothing runs before it"
        );
        assert!(
            start.owes_still_waiting([&queued, &elsewhere]),
            "another plan's run"
        );
        assert!(start.owes_still_waiting([&its_own, &running]), "it runs");
        assert!(start.owes_still_waiting([&running]), "not held");
    }

    /// Only a start refused as a run of its plan waits has the page read
    /// the history again (#1518).
    #[test]
    fn a_start_refused_as_a_run_of_its_plan_waits_reads_the_history_again() {
        assert!(refusal_asks_for_the_history(ErrorCode::PlanRunWaiting));
        assert!(!refusal_asks_for_the_history(ErrorCode::EngineUnavailable));
    }

    /// Each state's words name the plan and say what a press does (#1518).
    #[test]
    fn a_start_buttons_words_say_what_a_press_does() {
        let plan = [("plan", text("home"))];
        for (action, label) in [
            (StartAction::Start, "Start backup of home"),
            (StartAction::Queue, "Queue backup of home"),
            (StartAction::Waiting, "Backup of home waiting"),
        ] {
            assert_eq!(english(&said(action.label(), &plan)), label);
        }
    }

    /// The end of a restore or a download the page watched is told as a
    /// restore's or a download's, not a generic operation's (#893).
    #[test]
    fn the_end_of_a_restore_or_a_download_is_announced_as_what_ran() {
        for (kind, status, english_end) in [
            ("restore", "succeeded", "Restore finished."),
            ("restore", "cancelled", "Restore canceled."),
            ("restore", "failed", "Restore failed."),
            ("download", "succeeded", "Download finished."),
            ("download", "cancelled", "Download canceled."),
            ("download", "failed", "Download failed."),
        ] {
            let mut run = summary(kind, "", Some("demo"), None);
            status.clone_into(&mut run.status);
            assert_eq!(english(&end(&run).1), english_end, "{kind} {status}");
        }
    }

    /// A restore the log kept the entry and the target of: one into a new
    /// folder, or one in place.
    fn restore_of(restored_to: api::RestoredToDto) -> OperationSummaryDto {
        summary("restore", "", Some("demo"), None)
            .with_entry("/home/docs".to_owned())
            .with_restored_to(restored_to)
    }

    fn into_folder() -> api::RestoredToDto {
        api::RestoredToDto::Folder {
            path: "/srv/restore/laptop-3f2a1b4c".to_owned(),
        }
    }

    /// A restore's row, its Cancel button and its progress bar name the
    /// entry it restored, the repository it read and the new folder it went
    /// into, or say it went in place (#813).
    #[test]
    fn a_restore_is_named_for_its_entry_and_where_it_went() {
        for (restored_to, row, cancel, progress) in [
            (
                into_folder(),
                "Restore of /home/docs from demo to /srv/restore/laptop-3f2a1b4c",
                "Cancel the restore of /home/docs from demo to /srv/restore/laptop-3f2a1b4c",
                "Restore progress of /home/docs from demo to /srv/restore/laptop-3f2a1b4c",
            ),
            (
                api::RestoredToDto::InPlace,
                "In-place restore of /home/docs from demo",
                "Cancel the in-place restore of /home/docs from demo",
                "In-place restore progress of /home/docs from demo",
            ),
        ] {
            let run = restore_of(restored_to);
            let Name::Words(named) = name(&run) else {
                panic!("a restore is named in words");
            };
            assert_eq!(english(&named), row);
            assert_eq!(english(&cancel_label(&run)), cancel);
            assert_eq!(english(&progress_label(&run)), progress);
        }
    }

    /// The end of a restore the page watched names the entry and where it
    /// went (#813).
    #[test]
    fn the_end_of_a_restore_names_its_entry_and_where_it_went() {
        for (restored_to, status, english_end) in [
            (
                into_folder(),
                "succeeded",
                "Restore of /home/docs to /srv/restore/laptop-3f2a1b4c finished.",
            ),
            (
                into_folder(),
                "cancelled",
                "Restore of /home/docs to /srv/restore/laptop-3f2a1b4c canceled.",
            ),
            (
                into_folder(),
                "failed",
                "Restore of /home/docs to /srv/restore/laptop-3f2a1b4c failed.",
            ),
            (
                api::RestoredToDto::InPlace,
                "succeeded",
                "In-place restore of /home/docs finished.",
            ),
            (
                api::RestoredToDto::InPlace,
                "cancelled",
                "In-place restore of /home/docs canceled.",
            ),
            (
                api::RestoredToDto::InPlace,
                "failed",
                "In-place restore of /home/docs failed.",
            ),
        ] {
            let mut run = restore_of(restored_to);
            status.clone_into(&mut run.status);
            assert_eq!(english(&end(&run).1), english_end, "{status}");
        }
    }

    #[test]
    fn an_operation_links_to_its_page_unless_its_id_is_no_path() {
        assert_eq!(
            page_link("018f0000-0000-7000-8000-000000000001"),
            Destination::route(
                "/operations/018f0000-0000-7000-8000-000000000001",
                Matching::Exact
            )
        );
        assert_eq!(
            page_link("a b/c"),
            Destination::route("/operations/a%20b%2Fc", Matching::Exact)
        );
        for refused in ["", ".", ".."] {
            assert_eq!(page_link(refused), None, "{refused:?}");
        }
    }
}

#[cfg(test)]
mod said {
    use super::Said;

    #[test]
    fn a_cell_with_nothing_to_say_says_nothing() {
        assert_eq!(Said::<&str>::of(Vec::new()), Said::Nothing);
    }

    #[test]
    fn one_item_alone_is_said_as_it_is_not_as_a_list_of_one() {
        assert_eq!(
            Said::of(vec!["The operation failed."]),
            Said::One("The operation failed.")
        );
    }

    #[test]
    fn two_items_or_more_are_a_list_in_their_order() {
        assert_eq!(
            Said::of(vec!["The operation failed.", "Used location 2 of 2"]),
            Said::List(vec!["The operation failed.", "Used location 2 of 2"])
        );
        assert_eq!(
            Said::of(vec!["Snapshot ba5cc73e", "3 files", "Took 1 second"]),
            Said::List(vec!["Snapshot ba5cc73e", "3 files", "Took 1 second"])
        );
    }
}

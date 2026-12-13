//! rustic's log records, as worker events.
//!
//! rustic and its backends report through the `log` crate. The worker's
//! stdout is the daemon's protocol channel, so nothing may print to it
//! directly; this logger turns each record into a [`WorkerEvent::Log`]
//! instead. Messages are never localized (§8.4), and the event stream
//! redacts secrets in them like in everything else it writes.

use log::{Level as LogLevel, LevelFilter, Log, Metadata, Record, SetLoggerError};

use super::events::Events;
use crate::job::{Level, WorkerEvent};

/// The most detailed level forwarded. Debug and trace records from rustic's
/// HTTP and storage layers are one line per request, far too many to ship.
pub(crate) const MAX_LEVEL: LevelFilter = LevelFilter::Info;

pub(crate) struct EventLogger {
    events: Events,
}

impl EventLogger {
    pub(crate) fn new(events: Events) -> Self {
        Self { events }
    }
}

impl Log for EventLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= MAX_LEVEL
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let level = match record.level() {
            _ if self.events.logs_backend_at_debug() => Level::Debug,
            LogLevel::Error => Level::Error,
            LogLevel::Warn => Level::Warn,
            LogLevel::Info => Level::Info,
            LogLevel::Debug | LogLevel::Trace => Level::Debug,
        };
        let message = record.args().to_string();
        if is_parent_data_reread(record.target(), &message) {
            self.events.count_parent_data_reread();
        }
        // A log record has nobody to tell about a broken stream: see
        // `Events::report`.
        self.events.report(&WorkerEvent::Log {
            level,
            message: format!(
                "{}: {}",
                record.target(),
                without_post_command(record.target(), message)
            ),
        });
    }

    fn flush(&self) {}
}

/// Makes the process log through `events`. A process has one logger, so this
/// works once.
pub(crate) fn install(events: Events) -> Result<(), SetLoggerError> {
    log::set_boxed_logger(Box::new(EventLogger::new(events)))?;
    log::set_max_level(MAX_LEVEL);
    Ok(())
}

/// The target of rustic's archiver records about a backup's parent
/// snapshot.
const ARCHIVER_PARENT: &str = "rustic_core::archiver::parent";

/// Whether `message`, a record of `target`, is rustic's warning that a
/// backup reads an unchanged file again because the index it read doesn't
/// list the data its parent snapshot holds of it as in use (#2165): no
/// index file lists it, or only a pack a prune marked holds it, which
/// rustic can't tell apart here. The path between the line's words is the
/// file's, whatever it holds.
fn is_parent_data_reread(target: &str, message: &str) -> bool {
    target == ARCHIVER_PARENT
        && message
            .strip_prefix("missing blobs in index for unchanged file ")
            .and_then(|rest| rest.strip_suffix("; re-reading file"))
            .is_some()
}

/// The warning a backup ends with when it read `count` unchanged files
/// again because the index doesn't list their data as in use, none when it
/// read none (#2165; invariant I11, decision 223).
pub(crate) fn parent_data_reread(count: u64) -> Option<WorkerEvent> {
    (count > 0).then(|| WorkerEvent::Warning {
        item: None,
        during: "backup".to_owned(),
        code: api::WarningCode::ParentDataReread,
        detail: count.to_string(),
    })
}

/// The target of rustic's local backend, which runs a repository's
/// `post-create-command` after it writes a file and its
/// `post-delete-command` after it deletes one.
const LOCAL_BACKEND: &str = "rustic_backend::local";

/// `message`, a record of `target`, as the worker passes it on. When a post
/// command fails, rustic's local backend warns with its whole line
/// (`post-create: Error: …`), which can carry a credential the redactor
/// doesn't know, such as a token typed into it (I4, #882). The warning says
/// instead which option failed and why: the status it exited with, the
/// system's reason it couldn't start, or why its line couldn't be split into
/// words. A warning of a shape not known here says only which option failed.
fn without_post_command(target: &str, message: String) -> String {
    if target != LOCAL_BACKEND {
        return message;
    }
    let (option, warning) = if let Some(warning) = message.strip_prefix("post-create: ") {
        ("post-create-command", warning)
    } else if let Some(warning) = message.strip_prefix("post-delete: ") {
        ("post-delete-command", warning)
    } else {
        return message;
    };
    match post_command_failure(warning) {
        Some(why) => format!("{option} {why}"),
        None => format!(
            "{option} failed; rustic's warning is left out, as it may quote the command line"
        ),
    }
}

/// Why a post command failed, from rustic's warning of it. The warning
/// quotes the line before the reason, so the reason is what follows the
/// last of its markers, whatever the line holds.
fn post_command_failure(warning: &str) -> Option<String> {
    if warning.starts_with("Error: Command was not successful: `") {
        let (_, status) = warning.rsplit_once("` failed with status `")?;
        let (status, _) = status.split_once('`')?;
        Some(format!("ended with {status}"))
    } else if warning.starts_with("Error: Failed to execute `") {
        let (_, reason) = warning.rsplit_once(": caused by: ")?;
        Some(format!("could not be started: {reason}"))
    } else if warning.starts_with("Error: Failed to parse command input: `") {
        let (_, reason) = warning.rsplit_once(" : (source: ")?;
        let reason = reason.strip_suffix(')')?;
        Some(format!("could not be split into words: {reason}"))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use log::Level;

    use super::*;
    use crate::job::{Level as WireLevel, WorkerEvent};
    use crate::worker::events::testing::capture;

    fn record_of(logger: &EventLogger, level: Level, target: &str, message: &str) {
        logger.log(
            &Record::builder()
                .args(format_args!("{message}"))
                .level(level)
                .target(target)
                .build(),
        );
    }

    #[test]
    fn a_record_becomes_a_log_event_that_names_its_source() {
        let (events, capture) = capture();
        let logger = EventLogger::new(events);
        record_of(
            &logger,
            Level::Info,
            "rustic_core::repository",
            "password is correct",
        );
        assert_eq!(
            capture.parsed(),
            [WorkerEvent::Log {
                level: WireLevel::Info,
                message: "rustic_core::repository: password is correct".to_owned()
            }]
        );
    }

    #[test]
    fn warnings_and_errors_keep_their_level() {
        let (events, capture) = capture();
        let logger = EventLogger::new(events);
        record_of(&logger, Level::Warn, "t", "careful");
        record_of(&logger, Level::Error, "t", "broken");
        let levels: Vec<_> = capture
            .parsed()
            .into_iter()
            .map(|event| match event {
                WorkerEvent::Log { level, .. } => level,
                other => panic!("not a log event: {other:?}"),
            })
            .collect();
        assert_eq!(levels, [WireLevel::Warn, WireLevel::Error]);
    }

    /// A probe's records are the backend's view of a location the choice
    /// may skip: every one goes at debug, whatever its level (#494).
    #[test]
    fn a_probe_s_records_go_at_debug() {
        let (events, capture) = capture();
        events.log_backend_at_debug();
        let logger = EventLogger::new(events);
        record_of(
            &logger,
            Level::Error,
            "rustic_backend::local",
            "error listing index",
        );
        record_of(&logger, Level::Warn, "t", "careful");
        record_of(&logger, Level::Info, "t", "said");
        let levels: Vec<_> = capture
            .parsed()
            .into_iter()
            .map(|event| match event {
                WorkerEvent::Log { level, .. } => level,
                other => panic!("not a log event: {other:?}"),
            })
            .collect();
        assert_eq!(
            levels,
            [WireLevel::Debug, WireLevel::Debug, WireLevel::Debug]
        );
    }

    #[test]
    fn records_more_detailed_than_the_limit_are_not_forwarded() {
        let (events, capture) = capture();
        let logger = EventLogger::new(events);
        for level in [Level::Debug, Level::Trace] {
            let metadata = Metadata::builder().level(level).target("t").build();
            assert!(!logger.enabled(&metadata), "{level} is forwarded");
            record_of(&logger, level, "t", "chatter");
        }
        assert_eq!(capture.text(), "");
        let info = Metadata::builder().level(Level::Info).target("t").build();
        assert!(logger.enabled(&info));
    }

    #[test]
    fn a_record_that_cannot_be_written_gives_the_worker_up() {
        let (events, gave_up) = crate::worker::events::testing::breaking_after(0);
        let logger = EventLogger::new(events);
        record_of(&logger, Level::Info, "rustic_core", "hello");
        assert_eq!(gave_up.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    /// The message the bridge sends for one warning of `target`.
    fn bridged(target: &str, message: &str) -> String {
        let (events, capture) = capture();
        let logger = EventLogger::new(events);
        record_of(&logger, Level::Warn, target, message);
        match capture.parsed().as_slice() {
            [WorkerEvent::Log { message, .. }] => message.clone(),
            other => panic!("not one log event: {other:?}"),
        }
    }

    /// rustic's local backend warns, quoting the whole command line, when a
    /// `post-create-command` or `post-delete-command` can't start, can't be
    /// split into words, or exits with an error. The bridge passes the
    /// warning on with the option's name and the reason, without the line,
    /// which can carry a credential the redactor doesn't know (I4, #882).
    /// A line that holds rustic's own markers keeps its text out too. The
    /// warnings are rustic's own in the release the workspace depends on, so
    /// a version that changes them fails here: one that stops quoting the
    /// line fails the first assertion, and the rewrite can go.
    #[test]
    fn rustic_s_post_command_warnings_lose_the_command_line_and_keep_the_reason() {
        use rustic_backend::LocalBackend;
        use rustic_core::{FileType, Id, WriteBackend};

        crate::client::test_support::capture_the_worker_log();
        let scratch = tempfile::tempdir().unwrap();
        let missing = scratch.path().join("no-such-hook");
        for (option, line, canary, reason) in [
            (
                "post-create-command",
                format!("{} --token=CANARY-start", missing.display()),
                "CANARY-start",
                "os error",
            ),
            (
                "post-create-command",
                "/bin/sh -c 'exit 3' hook --token=CANARY-status".to_owned(),
                "CANARY-status",
                "exit status: 3",
            ),
            (
                "post-create-command",
                "/bin/sh --token=CANARY-split 'unclosed".to_owned(),
                "CANARY-split",
                "missing closing quote",
            ),
            (
                "post-delete-command",
                "/bin/sh -c 'exit 4' hook --token=CANARY-delete".to_owned(),
                "CANARY-delete",
                "exit status: 4",
            ),
            (
                "post-create-command",
                format!("{} ': caused by: CANARY-marked-start'", missing.display()),
                "CANARY-marked-start",
                "os error",
            ),
            (
                "post-create-command",
                "/bin/sh -c 'exit 5' hook '` failed with status `CANARY-marked-status'".to_owned(),
                "CANARY-marked-status",
                "exit status: 5",
            ),
            (
                "post-create-command",
                "/bin/sh ' : (source: CANARY-marked-split)' 'unclosed".to_owned(),
                "CANARY-marked-split",
                "missing closing quote",
            ),
        ] {
            let folder = scratch.path().join(canary);
            let backend = LocalBackend::new(
                folder.to_str().unwrap(),
                [(option.to_owned(), line.clone())],
            )
            .unwrap();
            let id = Id::random();
            backend
                .write_bytes(FileType::Snapshot, &id, false, b"demo".to_vec().into())
                .unwrap();
            backend.remove(FileType::Snapshot, &id, false).unwrap();
            let Some(warning) = crate::client::test_support::local_backend_warning(canary) else {
                panic!("rustic no longer quotes {line:?} in a warning");
            };
            let message = bridged("rustic_backend::local", &warning);
            assert!(!message.contains(canary), "the line stays: {message}");
            assert!(message.contains(option), "{message}");
            assert!(message.contains(reason), "the reason is lost: {message}");
        }
    }

    /// A warning of a post command in a shape the bridge doesn't know may
    /// quote the line anywhere: only the option's name goes on.
    #[test]
    fn a_post_command_warning_of_an_unknown_shape_loses_its_text() {
        let message = bridged(
            "rustic_backend::local",
            "post-delete: Error: something new about `notify --token=CANARY-new`",
        );
        assert!(!message.contains("CANARY-new"), "{message}");
        assert!(message.contains("post-delete-command"), "{message}");
    }

    /// rustic's warning, word for word as `rustic_core`'s archiver writes it
    /// (`archiver/parent.rs`), for an unchanged file whose data its parent
    /// snapshot holds and the index it read doesn't list as in use. The
    /// engine's `index_damage` tests pin it against rustic itself.
    fn reread_line(path: &str) -> String {
        format!("missing blobs in index for unchanged file {path}; re-reading file")
    }

    /// rustic's line is what a backup counts toward the warning that keeps
    /// it from ending green (invariant I11, decision 223).
    #[test]
    fn rustic_s_reread_line_is_a_parent_data_reread() {
        assert!(is_parent_data_reread(
            ARCHIVER_PARENT,
            &reread_line("/home/demo/notes.txt")
        ));
        assert_eq!(ARCHIVER_PARENT, "rustic_core::archiver::parent");
    }

    /// A backup counts every file rustic reads again, each line once, and
    /// still forwards the lines as log records (I11).
    #[test]
    fn a_backup_counts_each_file_it_reads_again() {
        let (events, capture) = capture();
        let logger = EventLogger::new(events.clone());
        for path in ["/home/demo/a", "/home/demo/b", "/home/demo/c"] {
            record_of(&logger, Level::Warn, ARCHIVER_PARENT, &reread_line(path));
        }
        assert_eq!(events.parent_data_rereads(), 3);
        assert_eq!(capture.parsed().len(), 3);
    }

    /// Only that line of that target counts: another record of the archiver,
    /// the same words from elsewhere, or a line cut short does not (I11: a
    /// backup is never made to look damaged by a line that isn't rustic's).
    #[test]
    fn a_line_that_is_not_rustic_s_reread_line_is_not_counted() {
        let (events, _capture) = capture();
        let logger = EventLogger::new(events.clone());
        let line = reread_line("/home/demo/a");
        for (target, message) in [
            ("rustic_core::archiver::tree", line.as_str()),
            (ARCHIVER_PARENT, "parent tree not found; starting fresh"),
            (
                ARCHIVER_PARENT,
                "missing blobs in index for unchanged file /x",
            ),
            (ARCHIVER_PARENT, "re-reading file"),
            (ARCHIVER_PARENT, ""),
        ] {
            assert!(!is_parent_data_reread(target, message), "{message:?}");
            record_of(&logger, Level::Warn, target, message);
        }
        assert_eq!(events.parent_data_rereads(), 0);
    }

    /// A path is outside text: one that holds the line's own words, or is
    /// far longer than any text the stream carries, still counts once
    /// (I11), and each record that crosses is cut to the stream's cap on a
    /// text.
    #[test]
    fn a_hostile_path_counts_once_and_crosses_cut() {
        let (events, capture) = capture();
        let logger = EventLogger::new(events.clone());
        let long = format!("/home/{}", "é".repeat(1 << 20));
        for path in [
            "/home/demo/x; re-reading file",
            "/home/missing blobs in index for unchanged file y",
            long.as_str(),
        ] {
            record_of(&logger, Level::Warn, ARCHIVER_PARENT, &reread_line(path));
        }
        assert_eq!(events.parent_data_rereads(), 3);
        let messages: Vec<_> = capture
            .parsed()
            .into_iter()
            .map(|event| match event {
                WorkerEvent::Log { message, .. } => message,
                other => panic!("not a log event: {other:?}"),
            })
            .collect();
        assert_eq!(messages.len(), 3);
        assert!(
            messages
                .last()
                .is_some_and(|message| message.ends_with(crate::job::TRUNCATED)),
            "the long record wasn't cut"
        );
        for message in messages {
            assert!(
                message.len() <= crate::worker::events::MAX_TEXT_BYTES,
                "a record crossed uncut: {} bytes",
                message.len()
            );
        }
    }

    /// The backup ends with one warning carrying the count, and with none
    /// when it read nothing again (I11).
    #[test]
    fn a_backup_that_read_files_again_ends_with_one_counted_warning() {
        assert_eq!(parent_data_reread(0), None);
        assert_eq!(
            parent_data_reread(3),
            Some(WorkerEvent::Warning {
                item: None,
                during: "backup".to_owned(),
                code: api::WarningCode::ParentDataReread,
                detail: "3".to_owned(),
            })
        );
    }

    /// Only the local backend's warnings of a post command are rewritten.
    #[test]
    fn other_records_pass_as_they_are() {
        for (target, message) in [
            (
                "rustic_backend::local",
                "Option demo is not supported! Ignoring it.",
            ),
            ("rustic_core::repository", "post-create: Error: demo"),
        ] {
            assert_eq!(bridged(target, message), format!("{target}: {message}"));
        }
    }
}

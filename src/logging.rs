//! The daemon's own log.
//!
//! Every crate reports through the `log` facade, and nothing is written until
//! a logger is installed: the daemon's records, and the lines the worker's
//! stderr is forwarded as (target `ladderback::worker`), would be dropped.
//!
//! The daemon logs to stderr, at `info` unless `RUST_LOG` says otherwise.
//! While the daemon opens a repository itself (to evaluate retention), the
//! records of rustic and the crates under it reach this log too, and every
//! record is masked with that repository's secrets (`engine::Masked`, I4).
//! The daemon keeps each line it writes in its recent log too (#618), as
//! masked as the line it writes, since the recent log is fed from inside
//! the masking; and a line written while an operation runs, in that run's
//! own log (§9 `op_logs`; §16, decision 204), the same line, as masked.

use std::sync::Arc;

use app::ports::RecentLogStore;
use app::run_log::RunLogQueue;
use domain::Timestamp;
use domain::daemon_log::{LogLevel, LogLine};
use env_logger::{Builder, Logger, Target, WriteStyle};
use log::{Level, LevelFilter, Log, Metadata, Record};

/// What the daemon logs when `RUST_LOG` names no level. env_logger's own
/// default is `error`, which would hide the warnings of a worker.
const DEFAULT_LEVEL: LevelFilter = LevelFilter::Info;

/// Makes the daemon log to stderr, once, in the style [`write_style`] gives
/// for `plain`, and keep each line it writes in `recent` when given, and
/// each line a run writes in `runs` when given. Where a logger is set
/// already, this one or another, that one stays, and nothing is changed or
/// reported.
pub(crate) fn install(
    plain: bool,
    recent: Option<Arc<dyn RecentLogStore>>,
    runs: Option<Arc<RunLogQueue>>,
) {
    let rust_log = std::env::var("RUST_LOG").ok();
    let logger = logger(rust_log.as_deref(), Target::Stderr, write_style(plain));
    let logger = match recent {
        Some(recent) => logger.recording(recent),
        None => logger,
    };
    set(match runs {
        Some(runs) => logger.keeping_runs(runs),
        None => logger,
    });
}

/// Makes `logger` the process's logger, once, at the level it filters at,
/// its records masked while the daemon has a repository open itself: the
/// masking wraps the logger, so what it writes and what it keeps in its
/// recent log are both masked (I4). Where a logger is set already, that one
/// stays.
fn set(logger: DaemonLog) {
    let level = logger.filter();
    if log::set_boxed_logger(Box::new(engine::Masked::new(logger))).is_ok() {
        log::set_max_level(level);
    }
}

/// The MCP SDK's target. At debug level it logs every request and result
/// whole, a `preview_import`'s profile text and its password included (I4).
const MCP_SDK: &str = "rmcp";

/// The most the MCP SDK ([`MCP_SDK`]) logs, whatever `RUST_LOG` says.
const MCP_SDK_MOST: Level = Level::Warn;

/// The daemon's logger: env_logger's, which refuses every record of the MCP
/// SDK below [`MCP_SDK_MOST`]. The cap checks each record's target rather
/// than adding a directive: env_logger lets the directive for the longest
/// matching name decide, so one for a module of the SDK
/// (`rmcp::service=debug`) would outrank one for the whole SDK. Each line it
/// writes it keeps in the recent log it records into, when it has one, and,
/// when the line is written while an operation runs
/// ([`app::run_log::current`]), in the queue of the runs' logs it has.
pub(crate) struct DaemonLog {
    log: Logger,
    recent: Option<Arc<dyn RecentLogStore>>,
    runs: Option<Arc<RunLogQueue>>,
}

impl DaemonLog {
    /// The most verbose level any record can pass at.
    fn filter(&self) -> LevelFilter {
        self.log.filter()
    }

    /// This logger, keeping each line it writes in `recent` too.
    pub(crate) fn recording(self, recent: Arc<dyn RecentLogStore>) -> Self {
        Self {
            recent: Some(recent),
            ..self
        }
    }

    /// This logger, handing each line a run writes to `runs` too.
    pub(crate) fn keeping_runs(self, runs: Arc<RunLogQueue>) -> Self {
        Self {
            runs: Some(runs),
            ..self
        }
    }
}

/// Whether `metadata` is a record of the MCP SDK, or of a module of it,
/// below [`MCP_SDK_MOST`].
fn sdk_verbose(metadata: &Metadata<'_>) -> bool {
    let of_sdk = metadata
        .target()
        .strip_prefix(MCP_SDK)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"));
    of_sdk && metadata.level() > MCP_SDK_MOST
}

/// The recent log's level of a record's.
fn log_level(level: Level) -> LogLevel {
    match level {
        Level::Error => LogLevel::Error,
        Level::Warn => LogLevel::Warn,
        Level::Info => LogLevel::Info,
        Level::Debug => LogLevel::Debug,
        Level::Trace => LogLevel::Trace,
    }
}

impl Log for DaemonLog {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        !sdk_verbose(metadata) && self.log.enabled(metadata)
    }

    fn log(&self, record: &Record<'_>) {
        if sdk_verbose(record.metadata()) || !self.log.matches(record) {
            return;
        }
        self.log.log(record);
        let run = self.runs.as_ref().zip(app::run_log::current());
        if self.recent.is_none() && run.is_none() {
            return;
        }
        let line = LogLine::new(
            Timestamp::now(),
            log_level(record.level()),
            record.target(),
            *record.args(),
        );
        if let Some((runs, operation)) = run {
            runs.record(operation, line.clone());
        }
        if let Some(recent) = &self.recent {
            recent.record(line);
        }
    }

    fn flush(&self) {
        self.log.flush();
    }
}

/// The daemon's logger, writing to `target` in `style`, for the value of
/// `RUST_LOG`, if that is set.
///
/// It logs at [`DEFAULT_LEVEL`] unless `rust_log` names another level, and
/// env_logger's directives (`debug`, `ladderback::worker=off`) go on top of
/// that, so one for a target leaves the others at the default. An empty or
/// blank `rust_log` says nothing, as none does. Whatever it says, the MCP
/// SDK logs at [`MCP_SDK_MOST`] at most.
pub(crate) fn logger(rust_log: Option<&str>, target: Target, style: WriteStyle) -> DaemonLog {
    let mut builder = Builder::new();
    builder.filter_level(DEFAULT_LEVEL);
    if let Some(rust_log) = rust_log {
        builder.parse_filters(rust_log);
    }
    DaemonLog {
        log: builder
            .target(target)
            .write_style(style)
            .format_timestamp_millis()
            .build(),
        recent: None,
        runs: None,
    }
}

/// How the daemon's log is styled: with no color at all when plain output
/// was asked for; otherwise with color where the stream is a terminal and
/// the environment (`NO_COLOR`, `CLICOLOR`, `CLICOLOR_FORCE`) allows it.
pub(crate) fn write_style(plain: bool) -> WriteStyle {
    if plain {
        WriteStyle::Never
    } else {
        WriteStyle::Auto
    }
}

#[cfg(test)]
mod tests {
    mod in_process_open;

    use std::io::{self, Write};
    use std::sync::{Arc, Mutex, PoisonError};

    use env_logger::{Target, WriteStyle};
    use log::{Level, Log, Record};

    use app::ports::RecentLogStore;
    use app::recent_log::RecentLogRing;

    use super::{DaemonLog, logger, write_style};

    const LEVELS: [Level; 5] = [
        Level::Error,
        Level::Warn,
        Level::Info,
        Level::Debug,
        Level::Trace,
    ];

    /// What a logger wrote to its pipe.
    #[derive(Clone, Default)]
    pub(super) struct Pipe(Arc<Mutex<Vec<u8>>>);

    impl Pipe {
        pub(super) fn text(&self) -> String {
            let written = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            String::from_utf8_lossy(&written).into_owned()
        }
    }

    impl Write for Pipe {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A logger set up like the daemon's for `rust_log`, and the pipe it
    /// writes to.
    fn piped(rust_log: Option<&str>) -> (DaemonLog, Pipe) {
        let pipe = Pipe::default();
        (
            logger(
                rust_log,
                Target::Pipe(Box::new(pipe.clone())),
                WriteStyle::Auto,
            ),
            pipe,
        )
    }

    fn log_to(logger: &DaemonLog, level: Level, target: &str, message: &str) {
        logger.log(
            &Record::builder()
                .level(level)
                .target(target)
                .args(format_args!("{message}"))
                .build(),
        );
    }

    /// The levels, among a record each for `target`, that a logger set up for
    /// `rust_log` writes. The recent log keeps exactly those records, in that
    /// order: none the log drops, such as the MCP SDK's under `warn` (I4).
    fn written(rust_log: Option<&str>, target: &str) -> Vec<Level> {
        let (logger, pipe) = piped(rust_log);
        let recent = Arc::new(RecentLogRing::new());
        let logger = logger.recording(Arc::clone(&recent) as Arc<dyn RecentLogStore>);
        for level in LEVELS {
            log_to(&logger, level, target, &format!("a {level} record"));
        }
        let text = pipe.text();
        let levels: Vec<Level> = LEVELS
            .into_iter()
            .filter(|level| text.contains(&format!("a {level} record")))
            .collect();
        let kept: Vec<String> = recent
            .newest_first()
            .iter()
            .rev()
            .map(|line| line.message().to_owned())
            .collect();
        let logged: Vec<String> = levels
            .iter()
            .map(|level| format!("a {level} record"))
            .collect();
        assert_eq!(
            kept, logged,
            "the recent log keeps what the log writes, {rust_log:?}, {target}"
        );
        levels
    }

    const NORMAL: [Level; 3] = [Level::Error, Level::Warn, Level::Info];

    /// A line written while a run is polled is handed to the runs' queue as
    /// that run's, the very line the recent log keeps, so it is masked as
    /// that one is (I4); a line written outside any run, and one the log
    /// drops, is no run's (decision 204).
    #[test]
    fn a_line_a_run_writes_is_kept_for_that_run_as_the_recent_log_keeps_it() {
        let (logger, _pipe) = piped(None);
        let recent = Arc::new(RecentLogRing::new());
        let runs = Arc::new(app::run_log::RunLogQueue::new());
        let logger = logger
            .recording(Arc::clone(&recent) as Arc<dyn RecentLogStore>)
            .keeping_runs(Arc::clone(&runs));
        let operation = domain::OperationId::from_uuid(domain::Uuid::from_u128(0x1725));
        log_to(&logger, Level::Info, "ladderback", "before the run");
        app::run_log::within(operation, || {
            log_to(&logger, Level::Warn, "ladderback::worker", "the run's line");
            log_to(&logger, Level::Debug, "ladderback", "a line the log drops");
        });
        log_to(&logger, Level::Info, "ladderback", "after the run");
        let taken = runs.take();
        let kept = recent.newest_first();
        let run_line = kept
            .iter()
            .find(|line| line.message() == "the run's line")
            .expect("the recent log keeps the run's line");
        let as_kept = |line: &domain::daemon_log::LogLine| {
            (
                line.at(),
                line.level(),
                line.source().to_owned(),
                line.message().to_owned(),
            )
        };
        let [run] = taken.as_slice() else {
            panic!("one run's lines, not {taken:?}");
        };
        assert_eq!((run.operation, run.lost), (operation, 0));
        assert_eq!(
            run.lines.iter().map(as_kept).collect::<Vec<_>>(),
            [as_kept(run_line)],
            "the run keeps the line the recent log keeps, numbered in the run"
        );
    }

    /// Behind `Masked`, as the daemon installs it, a resolved secret a run's
    /// line quotes is masked before the line is queued for the run (I4).
    #[test]
    fn a_secret_a_runs_line_quotes_is_masked_in_the_line_queued_for_the_run() {
        let (logger, _pipe) = piped(None);
        let runs = Arc::new(app::run_log::RunLogQueue::new());
        let logger = engine::Masked::new(logger.keeping_runs(Arc::clone(&runs)));
        let secret = "CANARY-run-log-queued-secret";
        let _open = engine::Masking::of(domain::secrets::Redactor::new(&[
            domain::secrets::SecretValue::new(secret),
        ]));
        let operation = domain::OperationId::from_uuid(domain::Uuid::from_u128(0x1725_0004));
        app::run_log::within(operation, || {
            logger.log(
                &Record::builder()
                    .level(Level::Warn)
                    .target("ladderback::worker")
                    .args(format_args!("serving secret_access_key={secret}"))
                    .build(),
            );
        });
        let taken = runs.take();
        let [run] = taken.as_slice() else {
            panic!("one run's lines, not {taken:?}");
        };
        let said: Vec<&str> = run
            .lines
            .iter()
            .map(domain::daemon_log::LogLine::message)
            .collect();
        assert_eq!(said, ["serving secret_access_key=***"]);
    }

    #[test]
    fn by_default_errors_warnings_and_infos_are_logged_and_debug_and_trace_are_not() {
        for target in ["ladderback", "ladderback::worker"] {
            assert_eq!(written(None, target), NORMAL, "{target}");
        }
    }

    #[test]
    fn rust_log_debug_lets_debug_through_but_not_trace() {
        for target in ["ladderback", "ladderback::worker"] {
            assert_eq!(
                written(Some("debug"), target),
                [Level::Error, Level::Warn, Level::Info, Level::Debug],
                "{target}"
            );
        }
    }

    #[test]
    fn rust_log_error_drops_warnings() {
        for target in ["ladderback", "ladderback::worker"] {
            assert_eq!(written(Some("error"), target), [Level::Error], "{target}");
        }
    }

    #[test]
    fn a_directive_for_one_target_silences_just_that_target() {
        let worker = written(Some("ladderback::worker=off"), "ladderback::worker");
        assert!(worker.is_empty(), "the worker still logged: {worker:?}");
        assert_eq!(
            written(Some("ladderback::worker=off"), "ladderback"),
            NORMAL
        );
    }

    #[test]
    fn a_directive_for_one_target_leaves_the_others_at_the_default_level() {
        assert_eq!(
            written(Some("ladderback::worker=debug"), "ladderback::worker"),
            [Level::Error, Level::Warn, Level::Info, Level::Debug]
        );
        assert_eq!(
            written(Some("ladderback::worker=debug"), "ladderback"),
            NORMAL
        );
    }

    /// The MCP SDK logs each request and result whole at debug level, a
    /// profile's password included (I4), so no `RUST_LOG` lets it under
    /// `warn`, not even a directive for one of its modules; one that silences
    /// it more is kept.
    #[test]
    fn the_mcp_sdk_never_logs_under_warn_whatever_rust_log_says() {
        let warnings = [Level::Error, Level::Warn];
        for rust_log in [
            None,
            Some("debug"),
            Some("trace"),
            Some("rmcp=trace"),
            Some("rmcp::service=debug"),
            Some("rmcp::service"),
        ] {
            for target in ["rmcp", "rmcp::service"] {
                assert_eq!(
                    written(rust_log, target),
                    warnings,
                    "{rust_log:?}, {target}"
                );
            }
        }
        assert_eq!(written(Some("error"), "rmcp::service"), [Level::Error]);
        assert!(written(Some("rmcp=off"), "rmcp::service").is_empty());
        assert_eq!(
            written(Some("trace"), "ladderback"),
            LEVELS,
            "other targets keep their level"
        );
    }

    #[test]
    fn an_empty_or_blank_rust_log_is_the_default() {
        for rust_log in ["", " ", "  \t\n"] {
            assert_eq!(
                written(Some(rust_log), "ladderback"),
                NORMAL,
                "{rust_log:?}"
            );
        }
    }

    #[test]
    fn each_record_is_one_plain_line_with_its_level_target_and_message() {
        let (logger, pipe) = piped(None);
        log_to(&logger, Level::Warn, "ladderback::worker", "disk is slow");
        log_to(
            &logger,
            Level::Info,
            "ladderback",
            "ladderback 0.0.0 starting",
        );
        let text = pipe.text();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text:?}");
        assert!(
            lines[0].contains("WARN")
                && lines[0].contains("ladderback::worker")
                && lines[0].ends_with("disk is slow"),
            "{}",
            lines[0]
        );
        assert!(
            lines[1].contains("INFO")
                && lines[1].contains("ladderback")
                && lines[1].ends_with("ladderback 0.0.0 starting"),
            "{}",
            lines[1]
        );
        assert!(text.ends_with('\n'), "{text:?}");
        assert!(!text.contains('\u{1b}'), "a pipe got colors: {text:?}");
    }

    #[test]
    fn plain_output_turns_color_off_and_the_rest_is_left_to_the_terminal() {
        assert_eq!(write_style(true), WriteStyle::Never);
        assert_eq!(write_style(false), WriteStyle::Auto);
    }

    /// What a logger of `style` writes for one warning, through a pipe.
    fn written_in(style: WriteStyle) -> String {
        let pipe = Pipe::default();
        let logger = logger(None, Target::Pipe(Box::new(pipe.clone())), style);
        log_to(&logger, Level::Warn, "ladderback", "disk is slow");
        pipe.text()
    }

    #[test]
    fn the_style_a_logger_is_given_decides_whether_its_records_are_colored() {
        let colored = written_in(WriteStyle::Always);
        assert!(colored.contains('\u{1b}'), "{colored:?}");
        let plain = written_in(WriteStyle::Never);
        assert!(!plain.contains('\u{1b}'), "{plain:?}");
        assert!(plain.ends_with("disk is slow\n"), "{plain:?}");
    }
}

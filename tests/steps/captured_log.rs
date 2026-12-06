//! What this runner's own engine and hook runner logged: the worker's
//! `Log` events, which the engine writes under `ladderback::worker`, and
//! the hook runner's warnings, under `hooks`. One logger serves the whole
//! runner, installed once by the first scenario that needs it.

use std::sync::{Mutex, Once, PoisonError};

/// One line logged, with its target and level.
#[derive(Clone, Debug)]
pub(crate) struct Logged {
    pub(crate) target: String,
    pub(crate) level: log::Level,
    pub(crate) message: String,
}

/// Everything logged under the captured targets, in order.
static LOG: Mutex<Vec<Logged>> = Mutex::new(Vec::new());

struct CapturingLogger;

impl log::Log for CapturingLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        let target = metadata.target();
        target == "ladderback::worker" || target == "hooks" || target.starts_with("hooks::")
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            LOG.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(Logged {
                    target: record.target().to_owned(),
                    level: record.level(),
                    message: record.args().to_string(),
                });
        }
    }

    fn flush(&self) {}
}

/// Starts capturing, once for the runner.
pub(crate) fn capture() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        log::set_logger(&CapturingLogger)
            .expect("another logger was installed first, so the worker's log can't be captured");
        log::set_max_level(log::LevelFilter::Debug);
    });
}

/// How many lines have been captured so far: a mark to read from.
pub(crate) fn mark() -> usize {
    LOG.lock().unwrap_or_else(PoisonError::into_inner).len()
}

/// Every line captured from `mark` on.
pub(crate) fn since(mark: usize) -> Vec<Logged> {
    LOG.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(mark..)
        .map(<[Logged]>::to_vec)
        .unwrap_or_default()
}

/// Everything the engine logged for its workers, with its level.
pub(crate) fn worker() -> Vec<(log::Level, String)> {
    since(0)
        .into_iter()
        .filter(|logged| logged.target == "ladderback::worker")
        .map(|logged| (logged.level, logged.message))
        .collect()
}

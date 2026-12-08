//! What this crate logs, captured per thread for tests that check the log.

use std::cell::RefCell;

type Logged = (String, log::Level, String);

thread_local! {
    /// The lines logged on this thread: a `#[tokio::test]` runs the router
    /// on the test's own thread, so tests that run at once never see each
    /// other's lines.
    static LOGGED: RefCell<Vec<Logged>> = const { RefCell::new(Vec::new()) };
}

struct CapturingLogger;

impl log::Log for CapturingLogger {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        LOGGED.with_borrow_mut(|lines| {
            lines.push((
                record.target().to_owned(),
                record.level(),
                record.args().to_string(),
            ));
        });
    }

    fn flush(&self) {}
}

pub(crate) fn capture_the_log() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        log::set_logger(&CapturingLogger).unwrap();
        log::set_max_level(log::LevelFilter::Trace);
    });
    LOGGED.with_borrow_mut(Vec::clear);
}

/// What this crate logged on this thread since the capture began.
pub(crate) fn logged_here() -> Vec<(log::Level, String)> {
    LOGGED
        .with_borrow_mut(std::mem::take)
        .into_iter()
        .filter(|(target, _, _)| target.starts_with("http_adapter"))
        .map(|(_, level, line)| (level, line))
        .collect()
}

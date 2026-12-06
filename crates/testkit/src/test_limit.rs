//! A time limit on a unit test (#2044). cargo-mutants runs each mutant's
//! tests with `cargo test`, which puts no limit on one test: a mutant that
//! makes a test wait for something that never comes, or makes a loop in it
//! turn forever without waiting, holds the whole test binary until the
//! mutant's own timeout, and a timeout fails the mutation run. A
//! `tokio::time::timeout` in the test can't end the loop: the task never
//! gives way, so the timer is never looked at.
//!
//! [`begin`] starts a limit of [`LIMIT`] on the calling test, which ends
//! when the returned [`TestLimit`] is dropped. A thread of the process's own
//! watches every limit begun; once one runs out, it names the test and the
//! line that began the limit, and exits the process with status 1, so the
//! test binary fails and the mutant is caught. Under nextest each test is a
//! process of its own, so only that test fails.
//!
//! `app`'s fake clock begins one as it is made in `app`'s own unit tests,
//! so every test that waits on it is bounded, without a limit in each test.
//!
//! A test stopped at a debugger's breakpoint goes on counting its time, so
//! [`OFF_ENV`] set to `off` (`LADDERBACK_TEST_LIMIT=off`) turns the limit
//! off for a run.

use std::collections::HashMap;
use std::io::{self, Write};
use std::panic::Location;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// How long a test may run before its process is stopped: about 5 s
/// (§13.1). The slowest unit test of `app` that makes a fake clock takes
/// under 0.5 s, even run one at a time at macOS background priority, whose
/// timers are coarse.
pub const LIMIT: Duration = Duration::from_secs(5);

/// The variable that turns the limit off for a run when it is `off`, as
/// for a test stopped at a debugger's breakpoint, whose time goes on.
pub const OFF_ENV: &str = "LADDERBACK_TEST_LIMIT";

/// How often the watch looks at the limits begun.
const TICK: Duration = Duration::from_millis(100);

/// A limit begun on a test; dropping it ends the limit.
#[must_use = "the limit ends as soon as this is dropped"]
pub struct TestLimit {
    key: u64,
    begun_at: &'static Location<'static>,
}

impl TestLimit {
    /// The line that began the limit: the caller of [`begin`], or of a
    /// constructor marked `#[track_caller]` that calls it, as `app`'s fake
    /// clock's are.
    pub fn begun_at(&self) -> &'static Location<'static> {
        self.begun_at
    }
}

impl Drop for TestLimit {
    fn drop(&mut self) {
        watched().ended(self.key);
    }
}

/// Begins a limit of [`LIMIT`] on the calling test, named by its thread,
/// which libtest and nextest name after the test, and by the line that
/// called this.
#[track_caller]
pub fn begin() -> TestLimit {
    begin_within(LIMIT)
}

#[track_caller]
fn begin_within(limit: Duration) -> TestLimit {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let key = NEXT.fetch_add(1, Ordering::Relaxed);
    let begun_at = Location::caller();
    let test = thread::current()
        .name()
        .map_or_else(|| "on an unnamed thread".to_owned(), ToOwned::to_owned);
    watched().began(
        key,
        Limited {
            test,
            begun_at,
            limit,
            began: Instant::now(),
        },
    );
    TestLimit { key, begun_at }
}

/// The limits begun in this process; the first starts the watch, unless
/// [`OFF_ENV`] turns the limit off.
static WATCHED: LazyLock<Mutex<Limits>> = LazyLock::new(|| {
    if std::env::var_os(OFF_ENV).is_none_or(|off| off != "off") {
        let spawned = thread::Builder::new()
            .name("test limit watch".to_owned())
            .spawn(watch);
        if let Err(error) = spawned {
            panic!("the test limit watch could not start: {error}");
        }
    }
    Mutex::new(Limits::default())
});

fn watched() -> MutexGuard<'static, Limits> {
    WATCHED.lock().unwrap_or_else(PoisonError::into_inner)
}

fn watch() {
    loop {
        thread::sleep(TICK);
        let overdue = watched().overdue(Instant::now()).map(Limited::said);
        if let Some(said) = overdue {
            // Straight to stderr, not `eprintln!`: libtest captures that in
            // the thread that started the watch, a test's, and prints what
            // a test captured only once it ends, which this one never does.
            let _ignored = io::stderr().lock().write_all(said.as_bytes());
            std::process::exit(1);
        }
    }
}

/// The bookkeeping, apart from the clock and the thread.
#[derive(Default)]
struct Limits {
    running: HashMap<u64, Limited>,
}

struct Limited {
    test: String,
    begun_at: &'static Location<'static>,
    limit: Duration,
    began: Instant,
}

impl Limited {
    /// What the watch says as it stops the test binary for this limit.
    fn said(&self) -> String {
        let Self {
            test,
            begun_at,
            limit,
            ..
        } = self;
        format!(
            "test limit: the test {test}, its limit begun at {begun_at}, has run for longer \
             than the {limit:?} a test may take; stopping the test binary. A wait in it is \
             waiting for something that never comes, or a loop in it never waits. \
             {OFF_ENV}=off turns the limit off, as for a debugger.\n"
        )
    }
}

impl Limits {
    fn began(&mut self, key: u64, limited: Limited) {
        self.running.insert(key, limited);
    }

    fn ended(&mut self, key: u64) {
        self.running.remove(&key);
    }

    /// A limit that has run out; the one furthest past its end when there
    /// are several.
    fn overdue(&self, now: Instant) -> Option<&Limited> {
        self.running
            .values()
            .filter_map(|limited| {
                let ran = now.saturating_duration_since(limited.began);
                let over = ran.checked_sub(limited.limit)?;
                (!over.is_zero()).then_some((over, limited))
            })
            .max_by_key(|(over, _)| *over)
            .map(|(_, limited)| limited)
    }
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Output, Stdio};

    use super::*;

    const SHORT: Duration = Duration::from_millis(100);

    /// A limit of `limit` on the test `test`, begun at `began`.
    fn limited(test: &str, limit: Duration, began: Instant) -> Limited {
        Limited {
            test: test.to_owned(),
            begun_at: Location::caller(),
            limit,
            began,
        }
    }

    /// The test an overdue limit names, with its limit.
    fn named(overdue: Option<&Limited>) -> Option<(&str, Duration)> {
        overdue.map(|limited| (limited.test.as_str(), limited.limit))
    }

    #[test]
    fn a_test_is_overdue_only_past_its_limit() {
        let start = Instant::now();
        let mut limits = Limits::default();
        limits.began(1, limited("slow", SHORT, start));
        assert_eq!(named(limits.overdue(start + SHORT)), None);
        assert_eq!(
            named(limits.overdue(start + SHORT + Duration::from_millis(1))),
            Some(("slow", SHORT))
        );
    }

    #[test]
    fn the_test_furthest_past_its_limit_is_the_one_named() {
        let start = Instant::now();
        let mut limits = Limits::default();
        limits.began(1, limited("longer limit", 10 * SHORT, start));
        limits.began(2, limited("furthest past", SHORT, start + SHORT));
        limits.began(3, limited("within", 20 * SHORT, start));
        assert_eq!(
            named(limits.overdue(start + 15 * SHORT)),
            Some(("furthest past", SHORT))
        );
    }

    #[test]
    fn an_ended_limit_is_never_overdue() {
        let start = Instant::now();
        let mut limits = Limits::default();
        limits.began(1, limited("quick", SHORT, start));
        limits.ended(1);
        assert_eq!(named(limits.overdue(start + 10 * SHORT)), None);
    }

    /// A limit says where it was begun: the code that called [`begin`], or
    /// the code that called a constructor marked `#[track_caller]` that
    /// calls it, as `app`'s fake clock's are. [`LIMIT`] each, so the watch
    /// never stops this test binary.
    #[test]
    fn a_limit_names_the_line_that_began_it() {
        let (limit, line) = (begin(), line!());
        assert_eq!(
            (limit.begun_at().file(), limit.begun_at().line()),
            (file!(), line)
        );
        let (within, line) = (begin_within(LIMIT), line!());
        assert_eq!(
            (within.begun_at().file(), within.begun_at().line()),
            (file!(), line)
        );
    }

    /// A limit begun on a thread with no name, as `std::thread::spawn`
    /// makes, has no test to name, and says so.
    #[test]
    fn a_limit_begun_on_an_unnamed_thread_says_so() {
        let limit = thread::spawn(|| begin_within(LIMIT)).join().unwrap();
        assert_eq!(
            watched()
                .running
                .get(&limit.key)
                .map(|limited| limited.test.clone()),
            Some("on an unnamed thread".to_owned())
        );
    }

    /// The variable that makes this test binary, started again by
    /// [`play`], play the part of the test it runs.
    const PLAY_ENV: &str = "TESTKIT_TEST_LIMIT_PLAY";

    /// Runs this test binary again on the test `name` alone, with
    /// [`PLAY_ENV`] set and the limit on unless `off`, and says what it
    /// printed and how long it took.
    fn play(name: &str, off: bool) -> (Output, Duration) {
        let begun = Instant::now();
        let mut played = Command::new(std::env::current_exe().unwrap());
        played
            .args(["--exact", name])
            .env(PLAY_ENV, "1")
            .env_remove(OFF_ENV)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if off {
            played.env(OFF_ENV, "off");
        }
        let ran = spawn_gate::hold(|| played.spawn())
            .unwrap()
            .wait_with_output()
            .unwrap();
        (ran, begun.elapsed())
    }

    /// Whether this process is a test binary started again by [`play`].
    fn playing() -> bool {
        std::env::var_os(PLAY_ENV).is_some()
    }

    #[test]
    fn a_test_over_its_limit_stops_the_process_and_is_named() {
        const NAME: &str =
            "test_limit::tests::a_test_over_its_limit_stops_the_process_and_is_named";
        if playing() {
            // A loop that never waits, as a mutant can make one do.
            let _limit = begin_within(SHORT);
            let begun = Instant::now();
            while begun.elapsed() < Duration::from_secs(30) {
                std::hint::spin_loop();
            }
            return;
        }
        let (ran, took) = play(NAME, false);
        let stderr = String::from_utf8_lossy(&ran.stderr);
        assert_eq!(ran.status.code(), Some(1), "stderr: {stderr}");
        assert!(
            stderr.contains(&format!(
                "test limit: the test {NAME}, its limit begun at {}:",
                file!()
            )),
            "stderr: {stderr}"
        );
        assert!(
            stderr.contains(&format!("has run for longer than the {SHORT:?}")),
            "stderr: {stderr}"
        );
        assert!(
            stderr.contains(&format!("{OFF_ENV}=off")),
            "stderr: {stderr}"
        );
        assert!(
            took < Duration::from_secs(20),
            "the watch stopped the test only after {took:?}"
        );
    }

    /// A limit dropped ends: the watch never stops the test binary for it,
    /// however long the test runs on.
    #[test]
    fn a_test_whose_limit_was_dropped_runs_on_past_it() {
        const NAME: &str = "test_limit::tests::a_test_whose_limit_was_dropped_runs_on_past_it";
        if playing() {
            drop(begin_within(SHORT));
            thread::sleep(10 * SHORT);
            return;
        }
        let (ran, _) = play(NAME, false);
        let stderr = String::from_utf8_lossy(&ran.stderr);
        assert_eq!(ran.status.code(), Some(0), "stderr: {stderr}");
        assert!(!stderr.contains("test limit:"), "stderr: {stderr}");
    }

    /// With the limit turned off, as for a test stopped at a debugger's
    /// breakpoint, a test runs on past its limit.
    #[test]
    fn a_test_runs_on_past_its_limit_while_the_limit_is_off() {
        const NAME: &str =
            "test_limit::tests::a_test_runs_on_past_its_limit_while_the_limit_is_off";
        if playing() {
            let _limit = begin_within(SHORT);
            thread::sleep(10 * SHORT);
            return;
        }
        let (ran, _) = play(NAME, true);
        let stderr = String::from_utf8_lossy(&ran.stderr);
        assert_eq!(ran.status.code(), Some(0), "stderr: {stderr}");
        assert!(!stderr.contains("test limit:"), "stderr: {stderr}");
    }
}

//! A libtest binary run again as a lifeline guard (§16, decision 221): a
//! crate's tests can't reach the `ladderback` binary, whose `guard` command
//! is what production starts. [`guard_entry!`](crate::guard_entry) adds an
//! ignored test that runs the guard, and a `lifeline_guard()` that starts
//! the test binary again to run that test alone, with the guard's own
//! arguments after [`SENTINEL`]. The guard's ready line goes to stderr,
//! where libtest writes nothing. Never use it in a cucumber runner, which
//! has no libtest to run the entry: its steps start `ladderback guard`.

use std::ffi::OsString;
use std::path::PathBuf;

/// What marks a run of the test binary as a guard's: the arguments after
/// it are the guard's. libtest takes it for a test name, which none is.
pub const SENTINEL: &str = "--run-as-lifeline-guard";

/// The test binary that is running.
///
/// # Panics
///
/// The system can't say where it is.
#[must_use]
pub fn program() -> PathBuf {
    std::env::current_exe().expect("a test binary knows its own path")
}

/// What the test binary is given to run the entry `guard_entry!` added in
/// `module` (its `module_path!()`, whose first name is the crate's, which
/// libtest's test names leave out) and nothing else.
#[must_use]
pub fn entry_arguments(module: &str) -> Vec<OsString> {
    let entry = match module.split_once("::") {
        Some((_, path)) => format!("{path}::lifeline_guard_entry"),
        None => "lifeline_guard_entry".to_owned(),
    };
    [
        "--ignored",
        "--exact",
        &entry,
        "--nocapture",
        "--",
        SENTINEL,
    ]
    .into_iter()
    .map(OsString::from)
    .collect()
}

/// The guard's arguments, when this run of the test binary is a guard's.
#[must_use]
pub fn arguments() -> Option<std::env::ArgsOs> {
    let mut arguments = std::env::args_os();
    arguments.find(|argument| argument == SENTINEL)?;
    Some(arguments)
}

/// Adds, in the module it is called in, the ignored test
/// `lifeline_guard_entry`, which runs a guard when the test binary is run
/// again as one and does nothing otherwise, and `lifeline_guard()`, the
/// `lifeline::Guard` that runs it. The calling crate depends on `lifeline`.
#[macro_export]
macro_rules! guard_entry {
    () => {
        /// Runs a guard when `lifeline_guard` runs the test binary again as
        /// one; any other run of it does nothing.
        #[test]
        #[ignore = "runs only as a guard, which lifeline_guard() starts"]
        fn lifeline_guard_entry() {
            if let Some(arguments) = $crate::guard::arguments() {
                ::std::process::exit(::std::primitive::i32::from(::lifeline::guard::run(
                    arguments,
                )));
            }
        }

        /// A guard that is this test binary, run again to run
        /// `lifeline_guard_entry` alone.
        pub(crate) fn lifeline_guard() -> ::lifeline::Guard {
            ::lifeline::Guard::new(
                $crate::guard::program(),
                $crate::guard::entry_arguments(::std::module_path!()),
            )
        }
    };
}

#[cfg(test)]
mod tests {
    use super::entry_arguments;

    #[test]
    fn the_entry_is_named_as_libtest_names_it() {
        let named = |module| {
            entry_arguments(module)
                .get(2)
                .map(|name| name.to_string_lossy().into_owned())
        };
        assert_eq!(
            named("engine::rclone::tests").as_deref(),
            Some("rclone::tests::lifeline_guard_entry")
        );
        assert_eq!(named("retention").as_deref(), Some("lifeline_guard_entry"));
    }
}

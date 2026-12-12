//! The guard itself: what `ladderback guard --v1 --starter <pid> --grace-ms
//! <n>` runs. It refuses to run (exit 2, signaling nothing) unless its
//! arguments are exactly those and it leads its own process group, so a
//! stray run can't reach its caller's group. Then it outlives every signal
//! its group is sent but SIGKILL, checks that its parent is the starter,
//! says it is ready, and watches: the release byte on the lifeline (its
//! stdin) ends it with 0; anything else on it, its end, or a parent that is
//! no longer the starter stops its group. It logs nothing: once its starter
//! is gone, nobody is left to read it.

use std::ffi::OsString;

/// Runs the guard on `arguments` (those after `guard`), and returns what it
/// exits with: 0 once released, [`REFUSED`] when it won't run. When it stops
/// its group it ends with it, by SIGKILL.
pub fn run(arguments: impl IntoIterator<Item = OsString>) -> u8 {
    let _ = arguments.into_iter();
    todo!()
}

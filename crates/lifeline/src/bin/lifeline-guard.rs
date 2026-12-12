//! The guard as a binary of its own, for this crate's integration tests:
//! Cargo sets `CARGO_BIN_EXE_<name>` only for binaries of the package under
//! test. It runs what `ladderback guard` runs.

use std::process::ExitCode;

fn main() -> ExitCode {
    ExitCode::from(lifeline::guard::run(std::env::args_os().skip(1)))
}

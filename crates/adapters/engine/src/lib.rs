//! Engine adapter (technical design §4.1): every operation runs in its own
//! `ladderback worker` process. The daemon writes a [`job::JobSpec`] to the
//! worker's stdin and reads [`job::WorkerEvent`]s, one JSON object per line,
//! from its stdout.
//!
//! - [`worker`] is the worker side: it runs one job and reports events.
//! - [`WorkerEngine`] is the daemon side: it implements `app`'s `Engine`
//!   port by spawning workers and translating their events.

#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

mod cache_lock;
mod cache_owner;
mod cache_tidy;
mod client;
mod environment;
mod fs_guard;
#[cfg(feature = "history-fixture")]
pub mod history_fixture;
pub mod job;
mod log_masking;
mod rclone;
mod retention;
mod step;
mod walk;
pub mod worker;

/// Rustic's Jiff and the workspace's Jiff have the same timestamp bounds.
#[expect(
    clippy::expect_used,
    reason = "both Jiff versions use the same timestamp bounds"
)]
fn timestamp_from_rustic(time: rustic_core::jiff::Timestamp) -> jiff::Timestamp {
    jiff::Timestamp::from_nanosecond(time.as_nanosecond())
        .expect("a rustic timestamp is in the workspace Jiff's range")
}

pub use cache_owner::CacheOwner;
pub use cache_tidy::{
    CacheTidying, NotRemoved, Recorded, Removed, RemovedKind, renew_claims, tidy_cache,
};
pub use client::{STOP_GRACE, WorkerEngine, Workers};
pub use log_masking::{Masked, Masking};
pub use rclone::stop_retention_commands;
pub use retention::{RusticRetention, RusticSources};
pub use walk::RusticWalk;

#[cfg(test)]
mod tests {
    use super::timestamp_from_rustic;

    #[test]
    fn rustic_jiff_shares_the_workspace_jiff_timestamp_bounds() {
        for (rustic, workspace) in [
            (rustic_core::jiff::Timestamp::MIN, jiff::Timestamp::MIN),
            (rustic_core::jiff::Timestamp::MAX, jiff::Timestamp::MAX),
        ] {
            assert_eq!(rustic.as_nanosecond(), workspace.as_nanosecond());
            assert_eq!(timestamp_from_rustic(rustic), workspace);
        }
    }
}

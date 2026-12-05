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
mod cache_tidy;
mod client;
mod environment;
#[cfg(feature = "history-fixture")]
pub mod history_fixture;
pub mod job;
mod log_masking;
mod rclone;
mod retention;
mod step;
mod walk;
pub mod worker;

pub use cache_tidy::{CacheTidying, NotRemoved, Recorded, Removed, RemovedKind, tidy_cache};
pub use client::{STOP_GRACE, WorkerEngine, Workers};
pub use log_masking::{Masked, Masking};
pub use rclone::stop_retention_commands;
#[cfg(unix)]
pub use rclone::watch_retention_interrupts;
pub use retention::{RusticRetention, RusticSources};
pub use walk::RusticWalk;

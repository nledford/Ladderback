//! The desktop (§3.1; decision 242, #1352): what the tray shows of this
//! machine's backups, worked out from what it read of the daemon. The
//! daemon's status is the truth, and its events only say when to read it
//! again; when the daemon doesn't answer, why is a state of its own, told
//! apart by the data folder's lock. Nothing here reads a clock, the
//! network or a file: what was read, and the time, are passed in.

pub mod builds;
pub mod not_answering;
pub mod tray_state;

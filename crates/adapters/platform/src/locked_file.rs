//! A file whose lock this process holds, unlocked before the file closes
//! (technical design §16, decision 58, amended 2026-12-16; #2405).
//!
//! A child another thread is starting holds a copy of every descriptor of
//! the process until its `exec`, and the copy shares the file's open file
//! description, which is what holds the `flock`. A close lets go of the lock
//! only once the last copy is closed, so a lock let go of by closing alone
//! stays held until that `exec`: the next holder in this process is refused,
//! and so is one in another process when this one exits with a start still
//! in flight. An unlock is made on the open file description, so it lets go
//! for every copy at once, and it needs no spawn gate, which a start whose
//! `exec` stalls holds as long. Every file lock of this adapter is held
//! through it: the data folder's, the connection counter's and the Recovery
//! Kit views'.

use std::fs::File;
use std::ops::{Deref, DerefMut};

/// A file this process has locked, unlocked when dropped.
#[derive(Debug)]
pub(crate) struct LockedFile(File);

impl LockedFile {
    /// Holds `file`, whose lock the caller has just taken.
    pub(crate) const fn new(file: File) -> Self {
        Self(file)
    }
}

impl Deref for LockedFile {
    type Target = File;

    fn deref(&self) -> &File {
        &self.0
    }
}

impl DerefMut for LockedFile {
    fn deref_mut(&mut self) -> &mut File {
        &mut self.0
    }
}

impl Drop for LockedFile {
    fn drop(&mut self) {
        // A failed unlock leaves the close to let go, as it always did
        // (decision 58, amended 2026-12-16).
        let _ = self.0.unlock();
    }
}

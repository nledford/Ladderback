//! A new file only its owner can read, for a secret a person asked to have
//! written out, as `ladderback recovery-kit --out` writes the Recovery Kit
//! (§16, decision 121, "The Recovery Kit").

use std::fs::File;
use std::io;
use std::path::Path;

/// Makes the file at `path`, readable and writable by its owner alone.
///
/// # Errors
///
/// The file is there already, or the operating system refused to make it.
pub fn create_new(path: &Path) -> io::Result<File> {
    let _ = path;
    todo!()
}

#[cfg(test)]
mod tests;

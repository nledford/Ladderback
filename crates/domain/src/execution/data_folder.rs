//! A backup of the data folder (technical design §9; §16, decision 192):
//! which backups walk it, so take a fresh copy of the database at their
//! start, and the globs that leave the live database out of every backup,
//! so a snapshot holds the copy and never a file the daemon is writing.

use std::path::PathBuf;

use crate::planning::{Source, escape_glob};

/// The database's file in the data folder, as the daemon opens it.
pub const DATABASE_FILE: &str = "ladderback.db";

/// The files beside the database a backup leaves out, after its name: the
/// database as the daemon writes it, its write-ahead log, its shared
/// memory and a rollback journal, then the daily copy's work file and
/// whatever SQLite leaves beside it (§16, decision 174).
const LEFT_OUT: [&str; 5] = ["", "-wal", "-shm", "-journal", ".daily-new*"];

/// The data folder, in each form a backup may walk it by: as given, and as
/// it resolves, since rustic walks a source's resolved path
/// (`/private/var` on macOS).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataFolder {
    forms: Vec<PathBuf>,
}

impl DataFolder {
    /// The data folder at `given`, which resolves to `resolved` when it
    /// could be resolved.
    pub fn new(given: PathBuf, resolved: Option<PathBuf>) -> Self {
        let resolved = resolved.filter(|resolved| *resolved != given);
        Self {
            forms: std::iter::once(given).chain(resolved).collect(),
        }
    }

    /// Whether a backup of `source`, as the backup walks it, walks the data
    /// folder: the folder, in one of its forms, is `source` or below it.
    pub fn is_walked_from(&self, source: &Source) -> bool {
        self.forms
            .iter()
            .any(|folder| folder.starts_with(source.as_str()))
    }

    /// The globs that leave the live database (`LEFT_OUT`) out of a
    /// backup, for each form of the folder a glob can name, in rustic's
    /// globs as `fleet::left_out_globs` writes them: a leading `!`
    /// excludes, and the folder's own characters are escaped. A form that
    /// isn't UTF-8 has none.
    pub fn live_database_globs(&self) -> Vec<String> {
        self.forms
            .iter()
            .filter_map(|folder| folder.to_str())
            .flat_map(|folder| {
                let folder = escape_glob(folder.trim_end_matches('/'));
                LEFT_OUT
                    .iter()
                    .map(move |name| format!("!{folder}/{DATABASE_FILE}{name}"))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(text: &str) -> Source {
        Source::parse(text).unwrap()
    }

    fn folder(given: &str, resolved: Option<&str>) -> DataFolder {
        DataFolder::new(PathBuf::from(given), resolved.map(PathBuf::from))
    }

    #[test]
    fn the_folder_and_every_folder_above_it_walk_it() {
        let data = folder("/Users/demo/Library/Application Support/Ladderback", None);
        for walked in [
            "/",
            "/Users/demo",
            "/Users/demo/Library/Application Support/Ladderback",
            "/Users/demo/Library/Application Support/Ladderback/",
        ] {
            assert!(data.is_walked_from(&source(walked)), "{walked}");
        }
    }

    #[test]
    fn a_folder_beside_it_or_below_it_or_sharing_its_name_s_start_does_not() {
        let data = folder("/Users/demo/Library/Application Support/Ladderback", None);
        for elsewhere in [
            "/Users/demo/Pictures",
            "/Users/demo/Library/Application Support/Ladderback/logs",
            "/Users/demo/Library/Application Support/Ladder",
            "/Users/dem",
        ] {
            assert!(!data.is_walked_from(&source(elsewhere)), "{elsewhere}");
        }
    }

    #[test]
    fn a_source_that_walks_the_folder_as_it_resolves_walks_it() {
        let data = folder(
            "/var/folders/xy/T/ladderback",
            Some("/private/var/folders/xy/T/ladderback"),
        );
        assert!(data.is_walked_from(&source("/private/var/folders")));
        assert!(data.is_walked_from(&source("/var/folders")));
        assert!(!data.is_walked_from(&source("/private/tmp")));
    }

    #[test]
    fn the_globs_leave_out_the_live_database_and_the_copy_s_work_file() {
        let data = folder("/srv/lb/", None);
        assert_eq!(
            data.live_database_globs(),
            [
                "!/srv/lb/ladderback.db",
                "!/srv/lb/ladderback.db-wal",
                "!/srv/lb/ladderback.db-shm",
                "!/srv/lb/ladderback.db-journal",
                "!/srv/lb/ladderback.db.daily-new*",
            ]
        );
    }

    #[test]
    fn the_globs_name_the_folder_as_given_and_as_it_resolves_escaped() {
        let data = folder("/var/lb[1]", Some("/private/var/lb[1]"));
        let globs = data.live_database_globs();
        assert_eq!(globs.len(), 2 * LEFT_OUT.len());
        assert_eq!(
            globs.first().map(String::as_str),
            Some("!/var/lb\\[1\\]/ladderback.db")
        );
        assert_eq!(
            globs.get(LEFT_OUT.len()).map(String::as_str),
            Some("!/private/var/lb\\[1\\]/ladderback.db")
        );
    }

    #[test]
    fn a_folder_that_resolves_to_itself_has_one_form() {
        let data = folder("/srv/lb", Some("/srv/lb"));
        assert_eq!(data.live_database_globs().len(), LEFT_OUT.len());
    }

    #[cfg(unix)]
    #[test]
    fn a_form_no_glob_can_name_has_no_globs_but_is_still_walked() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let unnamed = PathBuf::from(OsStr::from_bytes(b"/srv/\xff/lb"));
        let data = DataFolder::new(PathBuf::from("/srv/lb"), Some(unnamed));
        assert_eq!(data.live_database_globs().len(), LEFT_OUT.len());
        assert!(data.is_walked_from(&source("/srv")));
        let only_unnamed = DataFolder::new(PathBuf::from(OsStr::from_bytes(b"/srv/\xff")), None);
        assert!(only_unnamed.live_database_globs().is_empty());
        assert!(only_unnamed.is_walked_from(&source("/srv")));
    }
}

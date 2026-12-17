//! Where a secret comes from (technical design §10.2).

use super::SecretValue;
use super::command::CommandLine;

/// One of the five sources a secret-bearing field can name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SecretRef {
    /// `password-command`: the first line of what the command prints.
    Command(CommandLine),
    /// `password-keyring = "service/name"`: an entry of the OS keyring.
    Keyring(KeyringEntry),
    /// `password-file`, and `${file:/path}` in a repository field.
    File { path: String, read: FileRead },
    /// `password-env`, and `${VAR}` in a repository field: the variable's
    /// value, as it is.
    Env(String),
    /// The secret itself, written in the config.
    Inline(SecretValue),
}

impl SecretRef {
    /// The secret itself when the config holds it. The daemon's redactor is
    /// seeded with these when the config loads, so they can't reach a log
    /// before any job runs (§10.5).
    pub fn inline(&self) -> Option<&SecretValue> {
        match self {
            Self::Inline(value) => Some(value),
            Self::Command(_) | Self::Keyring(_) | Self::File { .. } | Self::Env(_) => None,
        }
    }

    /// What names this source in an error. `None` for an inline secret,
    /// which is its own value and can't fail to resolve.
    pub fn source_name(&self) -> Option<SourceName> {
        match self {
            // The program only: its arguments may hold the secret itself.
            Self::Command(command) => Some(SourceName::Command {
                program: command.program().to_owned(),
            }),
            Self::Keyring(entry) => Some(SourceName::Keyring {
                entry: entry.to_string(),
            }),
            Self::File { path, .. } => Some(SourceName::File { path: path.clone() }),
            Self::Env(name) => Some(SourceName::Env { name: name.clone() }),
            Self::Inline(_) => None,
        }
    }
}

/// Which source an error is about and where to find it: a variable, a path,
/// a program, a keyring entry. Never a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceName {
    Command { program: String },
    Keyring { entry: String },
    File { path: String },
    Env { name: String },
}

/// How much of a file is the secret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileRead {
    /// The first line, as rustic reads `password-file`.
    FirstLine,
    /// All of it, minus one trailing newline: `${file:/path}`.
    Whole,
}

impl FileRead {
    pub fn extract(self, contents: &str) -> &str {
        match self {
            Self::FirstLine => first_line(contents),
            Self::Whole => contents
                .strip_suffix('\n')
                .map_or(contents, |rest| rest.trim_suffix('\r')),
        }
    }
}

/// The first line of `text` without its line ending, as rustic reads a
/// password from a file or from a command's output: up to the first `\n`,
/// minus a `\r` before it.
pub fn first_line(text: &str) -> &str {
    match text.split_once('\n') {
        Some((line, _)) => line.trim_suffix('\r'),
        None => text,
    }
}

/// An entry of the OS keyring: `password-keyring = "service/name"`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyringEntry {
    service: String,
    name: String,
}

/// A `password-keyring` that isn't `service/name`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotAKeyringEntry;

impl std::fmt::Display for NotAKeyringEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self, f)
    }
}

impl std::error::Error for NotAKeyringEntry {}

impl KeyringEntry {
    /// Splits at the first `/`; the service and the name may not be empty,
    /// and the name may hold more slashes.
    pub fn parse(text: &str) -> Result<Self, NotAKeyringEntry> {
        match text.split_once('/') {
            Some((service, name)) if !service.is_empty() && !name.is_empty() => Ok(Self {
                service: service.to_owned(),
                name: name.to_owned(),
            }),
            _ => Err(NotAKeyringEntry),
        }
    }

    pub fn service(&self) -> &str {
        &self.service
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

/// When a service of this machine can read the system keyring (decision 225,
/// points 4 and 11). A systemd user service of a person who lingers starts at
/// boot, while the Secret Service starts only with their desktop session; a
/// launchd agent runs only while its person is logged in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyringReach {
    /// Whenever the service runs: on macOS.
    WheneverRunning,
    /// Only while the person is logged in: everywhere else, where a service
    /// may run before they log in, or has no desktop session at all.
    WhileLoggedIn,
}

/// The keyring service whose entries Ladderback writes itself.
const KEYRING_SERVICE: &str = "ladderback";

impl KeyringEntry {
    /// The entry the repository saved under `alias` keeps its password in
    /// when the person chooses the system keyring: the service `ladderback`,
    /// the alias as the name (`ladderback/<alias>`, §10.2). An alias is a
    /// name of lower-case letters, digits and hyphens, so the entry is always
    /// one `parse` reads back.
    pub fn for_repository(alias: &crate::RepositoryAlias) -> Self {
        Self {
            service: KEYRING_SERVICE.to_owned(),
            name: alias.as_str().to_owned(),
        }
    }
}

impl std::fmt::Display for KeyringEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.service, self.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repository_keeps_its_password_in_the_entry_named_after_it() {
        let alias = crate::RepositoryAlias::parse("home-nas").unwrap();
        let entry = KeyringEntry::for_repository(&alias);
        assert_eq!(entry.service(), "ladderback");
        assert_eq!(entry.name(), "home-nas");
        assert_eq!(entry.to_string(), "ladderback/home-nas");
        assert_eq!(KeyringEntry::parse(&entry.to_string()), Ok(entry));
    }

    #[test]
    fn a_password_file_gives_its_first_line_without_the_line_ending() {
        for (contents, expected) in [
            ("hunter2\n", "hunter2"),
            ("hunter2\r\n", "hunter2"),
            ("hunter2", "hunter2"),
            ("hunter2\nsecond\nthird\n", "hunter2"),
            ("hunter2\r\nsecond", "hunter2"),
            ("", ""),
            ("\nhunter2", ""),
            ("  hunter2 \n", "  hunter2 "),
            // rustic strips a `\r` only before a `\n`.
            ("hunter2\r", "hunter2\r"),
            ("a\r\r\nb", "a\r"),
        ] {
            assert_eq!(
                FileRead::FirstLine.extract(contents),
                expected,
                "{contents:?}"
            );
            assert_eq!(first_line(contents), expected, "{contents:?}");
        }
    }

    #[test]
    fn a_whole_file_loses_one_trailing_newline_and_nothing_else() {
        for (contents, expected) in [
            ("hunter2\n", "hunter2"),
            ("hunter2\r\n", "hunter2"),
            ("hunter2", "hunter2"),
            ("a\nb\n", "a\nb"),
            ("a\nb", "a\nb"),
            ("a\n\n", "a\n"),
            ("a\r\n\r\n", "a\r\n"),
            ("\n", ""),
            ("", ""),
            (" a \n", " a "),
            ("a\r", "a\r"),
            ("a\n\r", "a\n\r"),
        ] {
            assert_eq!(FileRead::Whole.extract(contents), expected, "{contents:?}");
        }
    }

    #[test]
    fn a_keyring_entry_is_a_service_and_a_name() {
        let entry = KeyringEntry::parse("ladderback/nas").unwrap();
        assert_eq!(entry.service(), "ladderback");
        assert_eq!(entry.name(), "nas");
        assert_eq!(entry.to_string(), "ladderback/nas");
        // Only the first slash separates.
        let entry = KeyringEntry::parse("ladderback/nas/backup").unwrap();
        assert_eq!(entry.service(), "ladderback");
        assert_eq!(entry.name(), "nas/backup");
    }

    #[test]
    fn a_keyring_entry_needs_both_parts() {
        for text in ["", "ladderback", "/nas", "ladderback/", "/"] {
            assert_eq!(KeyringEntry::parse(text), Err(NotAKeyringEntry), "{text:?}");
        }
    }

    #[test]
    fn only_an_inline_secret_is_held_by_the_config() {
        let inline = SecretRef::Inline(SecretValue::new("hunter2"));
        assert_eq!(inline.inline().map(SecretValue::expose), Some("hunter2"));
        for other in [
            SecretRef::Env("NAS_PASSWORD".to_owned()),
            SecretRef::File {
                path: "/run/secrets/nas".to_owned(),
                read: FileRead::FirstLine,
            },
            SecretRef::Keyring(KeyringEntry::parse("ladderback/nas").unwrap()),
            SecretRef::Command(CommandLine::parse("pass show nas").unwrap()),
        ] {
            assert_eq!(other.inline(), None, "{other:?}");
        }
    }

    #[test]
    fn a_source_is_named_by_where_it_is_and_never_by_what_it_holds() {
        let named = |secret: SecretRef| secret.source_name();
        assert_eq!(
            named(SecretRef::Env("NAS_PASSWORD".to_owned())),
            Some(SourceName::Env {
                name: "NAS_PASSWORD".to_owned()
            })
        );
        assert_eq!(
            named(SecretRef::File {
                path: "/run/secrets/nas".to_owned(),
                read: FileRead::Whole,
            }),
            Some(SourceName::File {
                path: "/run/secrets/nas".to_owned()
            })
        );
        assert_eq!(
            named(SecretRef::Keyring(
                KeyringEntry::parse("ladderback/nas").unwrap()
            )),
            Some(SourceName::Keyring {
                entry: "ladderback/nas".to_owned()
            })
        );
        // The program, not its arguments: `echo hunter2` would leak.
        assert_eq!(
            named(SecretRef::Command(
                CommandLine::parse("echo hunter2").unwrap()
            )),
            Some(SourceName::Command {
                program: "echo".to_owned()
            })
        );
        assert_eq!(named(SecretRef::Inline(SecretValue::new("hunter2"))), None);
    }
}

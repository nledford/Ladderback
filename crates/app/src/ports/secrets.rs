use async_trait::async_trait;
use domain::secrets::{SecretError, SecretRef, SecretValue, SecretWarning};

/// Reads a secret from where it is kept (technical design §10.2).
///
/// Contract (checked by `contract::secrets`):
/// - An inline secret is its own value, with no warning.
/// - An environment variable is its value as it is; one that is set to
///   nothing is the empty secret, and one that isn't set is `Missing`, never
///   an empty secret.
/// - A file is read whole, and the secret is its first line, or all of it
///   minus one trailing newline, as the reference says. A file that isn't
///   there is `Missing`; one that can't be read, `Unreachable`; one that
///   isn't UTF-8, `NotUnicode`.
/// - A command is started without a shell, with no input and, on Unix, in
///   the process group of a guard that stops it once the daemon is gone
///   (decision 221): a guard that can't start leaves the secret
///   `Unreachable`, and one not ready within the resolver's limit is
///   `GuardNotReady`; never read unguarded. The secret is the first line of its output; a command
///   that printed nothing, or a first line of only white space, is `Missing`,
///   not an empty secret. It fails as
///   `CommandFailed` with the exit status and a short, one-line `detail` from
///   its stderr, never from its output; as `Unreachable` when it can't be
///   started; and as `TimedOut` when it outlives the resolver's limit. Its
///   process group then gets SIGTERM and, 5 s later, SIGKILL if the command
///   is still running; a process the command started that ignored the
///   SIGTERM can outlive a command that ended on it (security.md §10.2).
/// - A keyring entry that isn't there is `Missing`; a keyring that can't be
///   reached is `Unreachable`.
/// - Whatever a source gives is limited to `MAX_SECRET_BYTES`, the whole of
///   it and not only the secret in it: more is `TooLarge`.
/// - A file that group or others can change comes with a
///   `SecretWarning::FileWritableByOthers`, and one they can only read with
///   a `SecretWarning::FileReadableByOthers`, unless it is under a
///   directory where a container runtime or systemd sets permissions
///   (`domain::secrets::file_warning`).
/// - An error names its source and never holds a secret's value.
/// - `keyring_lock` says whether the keyring's collection is locked. It
///   reads no entry, so it raises no unlock prompt; where there is no
///   keyring service to ask, it can't be said (#1221).
#[async_trait]
pub trait SecretResolver: Send + Sync {
    async fn resolve(&self, secret: &SecretRef) -> Result<Resolved, SecretError>;

    /// Whether the keyring this resolver reads is locked: a run nobody
    /// waits on that was refused with the keyring locked asks this until it
    /// is unlocked or the run gives up, and reads the entry again only once
    /// the answer is `Unlocked` (#1221).
    async fn keyring_lock(&self) -> KeyringLock;
}

/// Whether the keyring's collection is locked, as the resolver's store
/// answers. Asked without reading an entry, so it raises no unlock prompt;
/// where there is no keyring service to ask, it can't be said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyringLock {
    /// The collection is unlocked: an entry can be read.
    Unlocked,
    /// The collection is locked: nobody has unlocked it yet.
    Locked,
    /// The question got no answer: there is no keyring service to ask, the
    /// answer came too late, or a question asked before is still out.
    Unknown,
}

/// A secret that was read, and what the user should know about how.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub value: SecretValue,
    pub warnings: Vec<SecretWarning>,
}

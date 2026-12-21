//! A local control socket for `install-service` (#1752): a daemon started by
//! a service manager listens on a socket in its data folder, and
//! `install-service` asks it to take the same restart path Settings uses
//! (decision 94). The socket is in a folder only its user can enter and has
//! mode 0600, so only a process of the same user can reach it; anyone who can
//! reach the daemon over loopback with sign-in off already can. A daemon
//! from before this socket has none, and install-service replaces it as
//! before; a daemon that doesn't offer a restart answers `offered: false`.

use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::{
    DirBuilderExt as _, FileTypeExt as _, MetadataExt as _, PermissionsExt as _,
};
use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use api::{RestartDto, RestartWhenDto};
use http_adapter::{Restart, RestartAsker};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{UnixListener, UnixStream};

/// The folder under the data folder that holds the socket, private to the
/// user (mode 0700).
const FOLDER: &str = "control";

/// The socket's name in [`FOLDER`].
const SOCKET: &str = "ladderback.sock";

/// The one request: restart once the running operations finish.
const REQUEST: &[u8] = b"restart-once-idle\n";

/// How much of a request is read, and how much of an answer.
const MAX_REQUEST: usize = 64;
const MAX_REPLY: usize = 1024;

/// How long a client or server waits on the other end.
const LIMIT: Duration = Duration::from_secs(2);

/// What `install-service` learns from the daemon: whether it offers a
/// restart (a service manager runs it), whether a restart that waits is
/// pending (false means one is already due now), and how many operations
/// and backups are running.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Reply {
    offered: bool,
    pending: bool,
    running: u32,
    running_backups: u32,
}

/// The request `install-service` asks of the daemon, when it can.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Asked {
    /// Whether a restart that waits is pending after the request.
    pub(crate) pending: bool,
    /// How many operations are running.
    pub(crate) running: u32,
    /// How many of them are backups.
    pub(crate) running_backups: u32,
}

/// The longest path to the socket, below the 104-byte limit of a Unix socket
/// path on macOS (with its terminating NUL), leaving room for a few bytes of
/// a temporary path.
const MAX_SOCKET_PATH: usize = 96;

/// The path of the control socket for `data_dir`. When the folder's path is
/// too long for a Unix socket, a short private folder under `/tmp`, named by
/// the user and a hash of the data folder, holds it; both the daemon and
/// `install-service` derive the same path.
pub(crate) fn socket_path(data_dir: &Path) -> PathBuf {
    let direct = data_dir.join(FOLDER).join(SOCKET);
    if direct.as_os_str().as_encoded_bytes().len() <= MAX_SOCKET_PATH {
        return direct;
    }
    use sha2::Digest as _;
    let key = fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let digest = sha2::Sha256::digest(key.as_os_str().as_encoded_bytes());
    let hash: String = digest
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Path::new("/tmp")
        .join(format!("ladderback-{}", platform::os_user::current_uid()))
        .join(format!("{hash}.sock"))
}

/// The socket listened on, for [`serve`]. Dropped, it removes its file.
#[derive(Debug)]
pub(crate) struct Listener {
    listener: UnixListener,
    path: PathBuf,
}

impl Listener {
    /// Listens on the control socket in `data_dir`, replacing a socket no
    /// daemon serves any more. Call within a tokio runtime.
    pub(crate) async fn bind(data_dir: &Path) -> io::Result<Self> {
        let path = socket_path(data_dir);
        let folder = path
            .parent()
            .ok_or_else(|| io::Error::other("the control socket has no folder"))?;
        prepare_folder(folder)?;
        clear_stale(&path)?;
        let listener = UnixListener::bind(&path)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        Ok(Self { listener, path })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Makes `folder`, or checks an existing one: it must be the user's own
/// folder and private to the user, since another account that could enter
/// it could connect to the socket.
fn prepare_folder(folder: &Path) -> io::Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(folder) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    let found = fs::symlink_metadata(folder)?;
    if !found.file_type().is_dir() || !platform::os_user::owns(folder)? {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the control socket folder isn't this user's",
        ));
    }
    if (found.mode() & 0o077) != 0 {
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Removes a socket left by a daemon that no longer serves it; a socket that
/// takes a connection, or a file that isn't a socket, is left as it is.
fn clear_stale(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
        Ok(found) if !found.file_type().is_socket() => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "a file that isn't a control socket is at the socket's path",
        )),
        Ok(_) => match StdUnixStream::connect(path) {
            Ok(_) => Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "another daemon serves the control socket",
            )),
            Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => fs::remove_file(path),
            Err(error) => Err(error),
        },
    }
}

/// Serves control requests for `restart` until the task is dropped. Each
/// connection is handled on its own task, so one that stops before sending
/// its request holds nothing else up.
pub(crate) async fn serve(listener: Listener, restart: Restart) {
    loop {
        match listener.listener.accept().await {
            Ok((stream, _)) => {
                tokio::spawn(answer(stream, restart.clone()));
            }
            Err(error) => {
                log::warn!("the control socket could not accept a connection: {error}");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

/// Answers one request: only `restart-once-idle` is accepted. A daemon that
/// doesn't offer a restart answers `offered: false`; one that offers it
/// takes the same restart a Settings request takes, holding new work.
async fn answer(mut stream: UnixStream, restart: Restart) {
    if !read_request(&mut stream).await {
        return;
    }
    let mut reply = Reply {
        offered: false,
        pending: false,
        running: 0,
        running_backups: 0,
    };
    if restart.told().offered {
        restart.ask(RestartWhenDto::Finished, RestartAsker::InstallService);
        let told: RestartDto = restart.told();
        reply = Reply {
            offered: true,
            pending: told.pending,
            running: told.running,
            running_backups: u32::try_from(restart.running_backups()).unwrap_or(u32::MAX),
        };
    }
    let Ok(mut json) = serde_json::to_vec(&reply) else {
        return;
    };
    json.push(b'\n');
    let _ = tokio::time::timeout(LIMIT, stream.write_all(&json)).await;
}

/// Whether `stream` sent exactly the one request within its limit.
async fn read_request(stream: &mut UnixStream) -> bool {
    let mut buf = [0_u8; MAX_REQUEST];
    let mut len = 0;
    loop {
        let Some(rest) = buf.get_mut(len..) else {
            return false;
        };
        let read = match tokio::time::timeout(LIMIT, stream.read(rest)).await {
            Ok(Ok(read)) => read,
            Ok(Err(_)) | Err(_) => return false,
        };
        if read == 0 {
            return false;
        }
        len += read;
        if buf.get(..len).is_some_and(|read| read == REQUEST) {
            return true;
        }
        if buf.get(..len).is_some_and(|read| read.ends_with(b"\n")) {
            return false;
        }
    }
}

/// Whether the socket at `path` is this user's, in a folder only this user
/// can enter: another user could otherwise plant a socket in `/tmp`'s
/// fallback folder (or an unprotected folder) and answer as the daemon.
fn socket_is_ours(path: &Path) -> bool {
    let Some(folder) = path.parent() else {
        return false;
    };
    let Ok(folder_meta) = fs::symlink_metadata(folder) else {
        return false;
    };
    let me = platform::os_user::current_uid();
    if !folder_meta.file_type().is_dir()
        || folder_meta.uid() != me
        || (folder_meta.mode() & 0o077) != 0
    {
        return false;
    }
    let Ok(socket) = fs::symlink_metadata(path) else {
        return false;
    };
    socket.file_type().is_socket() && socket.uid() == me && (socket.mode() & 0o077) == 0
}

/// Asks the daemon in `data_dir` to restart once its running operations
/// finish, returning what it answered when it offers a restart. `None` when
/// no daemon answers, the socket is gone or stale, the socket isn't this
/// user's, or the daemon doesn't offer a restart: `install-service` then
/// replaces the service as before.
pub(crate) fn ask_once_idle(data_dir: &Path) -> Option<Asked> {
    let path = socket_path(data_dir);
    if !socket_is_ours(&path) {
        return None;
    }
    let mut stream = StdUnixStream::connect(path).ok()?;
    stream.set_read_timeout(Some(LIMIT)).ok()?;
    stream.set_write_timeout(Some(LIMIT)).ok()?;
    stream.write_all(REQUEST).ok()?;
    let mut reply = String::new();
    stream
        .take(MAX_REPLY as u64)
        .read_to_string(&mut reply)
        .ok()?;
    let reply: Reply = serde_json::from_str(&reply).ok()?;
    reply.offered.then_some(Asked {
        pending: reply.pending,
        running: reply.running,
        running_backups: reply.running_backups,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use futures::FutureExt as _;

    use super::*;

    #[derive(Default)]
    struct Running {
        backups: usize,
        maintenance: usize,
    }

    impl http_adapter::Work for Running {
        fn hold(&self) {}
        fn release(&self) {}
        fn running(&self) -> usize {
            self.backups + self.maintenance
        }
        fn running_backups(&self) -> usize {
            self.backups
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_control_socket_asks_for_an_idle_restart_and_reports_the_running_work() {
        let dir = tempfile::tempdir().unwrap();
        let work = Arc::new(Running {
            backups: 1,
            maintenance: 0,
        });
        let restart = Restart::new(true, work);
        let listener = Listener::bind(dir.path()).await.unwrap();
        let serving = tokio::spawn(serve(listener, restart.clone()));
        let asked = ask_once_idle(dir.path()).expect("the daemon answers");
        assert_eq!(
            asked,
            Asked {
                pending: true,
                running: 1,
                running_backups: 1
            }
        );
        assert!(restart.told().pending);
        assert_eq!(restart.due().now_or_never(), None);
        serving.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_daemon_that_doesnt_offer_a_restart_answers_without_taking_one() {
        let dir = tempfile::tempdir().unwrap();
        let restart = Restart::new(false, Arc::new(Running::default()));
        let listener = Listener::bind(dir.path()).await.unwrap();
        let serving = tokio::spawn(serve(listener, restart.clone()));
        assert_eq!(ask_once_idle(dir.path()), None);
        assert!(!restart.told().pending);
        serving.abort();
    }

    #[test]
    fn a_missing_socket_is_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(ask_once_idle(dir.path()), None);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_restart_already_due_answers_that_none_waits() {
        let dir = tempfile::tempdir().unwrap();
        let restart = Restart::new(true, Arc::new(Running::default()));
        restart.ask(RestartWhenDto::Now, RestartAsker::SignInOff);
        let listener = Listener::bind(dir.path()).await.unwrap();
        let serving = tokio::spawn(serve(listener, restart.clone()));
        let asked = ask_once_idle(dir.path()).expect("the daemon answers");
        assert!(!asked.pending, "a restart now is already due");
        serving.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_malformed_or_oversized_request_asks_for_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let restart = Restart::new(true, Arc::new(Running::default()));
        let listener = Listener::bind(dir.path()).await.unwrap();
        let serving = tokio::spawn(serve(listener, restart.clone()));
        let oversized = [b'x'; MAX_REQUEST + 8];
        for request in [
            b"not a request\n".as_slice(),
            b"ab\n".as_slice(),
            oversized.as_slice(),
        ] {
            let mut stream = StdUnixStream::connect(socket_path(dir.path())).unwrap();
            let sent = stream.write_all(request);
            if sent.is_ok() {
                let _ = stream.shutdown(std::net::Shutdown::Write);
                let mut reply = String::new();
                let _ = stream.read_to_string(&mut reply);
            }
        }
        assert!(
            !restart.told().pending,
            "a malformed request asked for a restart"
        );
        serving.abort();
    }

    #[tokio::test]
    async fn a_stale_socket_is_replaced_and_other_paths_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = socket_path(dir.path());
        let folder = path.parent().unwrap();
        fs::create_dir_all(folder).unwrap();
        let stale = std::os::unix::net::UnixListener::bind(&path).unwrap();
        drop(stale);
        assert!(
            Listener::bind(dir.path()).await.is_ok(),
            "a stale socket is replaced"
        );
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(
            fs::metadata(folder).unwrap().permissions().mode() & 0o777,
            0o700,
            "the socket's folder is private after a bind"
        );

        let live = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let refused = Listener::bind(dir.path())
            .await
            .expect_err("a live socket is refused");
        assert_eq!(refused.kind(), io::ErrorKind::AddrInUse);
        drop(live);
        fs::remove_file(&path).unwrap();

        fs::write(&path, b"not a socket").unwrap();
        let refused = Listener::bind(dir.path())
            .await
            .expect_err("a file is refused");
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
    }

    #[test]
    fn a_public_folder_or_socket_is_not_ours() {
        let dir = tempfile::tempdir().unwrap();
        let path = socket_path(dir.path());
        let folder = path.parent().unwrap();
        fs::create_dir(folder).unwrap();
        fs::set_permissions(folder, fs::Permissions::from_mode(0o755)).unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(!socket_is_ours(&path));
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(socket_is_ours(&path));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o666)).unwrap();
        assert!(!socket_is_ours(&path));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        fs::remove_file(&path).unwrap();
        fs::write(&path, b"plain").unwrap();
        assert!(!socket_is_ours(&path));
    }

    #[test]
    fn a_long_data_folder_gets_a_short_socket_path() {
        let long = PathBuf::from(format!(
            "/home/{}/Library/Application Support/ladderback/{}",
            "long".repeat(20),
            "x".repeat(30)
        ));
        let path = socket_path(&long);
        assert!(
            path.as_os_str().as_encoded_bytes().len() <= MAX_SOCKET_PATH,
            "{}",
            path.display()
        );
        assert!(path.starts_with("/tmp"));
        assert_eq!(path, socket_path(&long));
    }
}

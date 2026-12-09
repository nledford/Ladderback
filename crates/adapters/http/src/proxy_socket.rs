//! The proxy socket (§10.1, decision 214): a Unix socket a reverse proxy on
//! this machine connects to, where the system tells Ladderback which
//! account each connection comes from. Only the file's mode lets anyone
//! connect; [`crate::ProxyAuth`] decides whether the account is the proxy.

use std::fs;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::os::unix::fs::{
    DirBuilderExt as _, FileTypeExt as _, MetadataExt as _, PermissionsExt as _,
};
use std::os::unix::net::{UnixListener as StdUnixListener, UnixStream as StdUnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::Router;
use axum::extract::{ConnectInfo, Request};
use axum::middleware::{self, Next};
use axum::response::Response;
use tokio::net::{UnixListener, UnixStream};

use crate::listener::{AFTER_FAILURE, IN_TWO_STEPS, gated_accept, is_lost_connection};
use crate::serving::ServedListener;
use crate::{PeerAddr, ProxyPeer};

/// Where the proxy socket goes and who may connect to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxySocket {
    pub path: PathBuf,
    /// The group the socket is shared with, mode 0660; without one, the
    /// socket is the daemon's user's alone, mode 0600.
    pub group: Option<u32>,
    /// Whether the socket's folder is Ladderback's own, made with mode
    /// 0700 (0750 with a group), as the default in the data folder is. A
    /// configured socket's folder is the person's, and has to exist.
    pub own_folder: bool,
}

/// Why the proxy socket can't be listened on.
#[derive(Debug)]
pub enum ProxySocketRefusal {
    /// Another process is serving on the path.
    InUse,
    /// Something other than a socket is at the path, and is left as it is.
    NotASocket,
    /// The socket can't be given to the group: the daemon's user isn't in it.
    Group(io::Error),
    /// The folder or the socket can't be made, or the path is too long.
    Unusable(io::Error),
    /// The socket's folder is another account's, or another account may
    /// write to it, so it could put its own socket at the path.
    SharedFolder,
    /// Something else took the socket's path between its binding and its
    /// mode, which is left unset.
    Replaced,
}

/// The proxy socket, listened on, for [`crate::serve_connections`]. Dropped,
/// it removes its file.
#[derive(Debug)]
pub struct ProxySocketListener {
    listener: Arc<UnixListener>,
    path: PathBuf,
}

impl ProxySocketListener {
    /// Listens on `socket`, replacing a socket no process serves any more.
    /// Call it within a tokio runtime.
    ///
    /// Its own folder is made, or given its mode again, before the socket,
    /// so no one else can connect between the socket's making and its
    /// mode. A configured socket's folder is the person's to keep closed:
    /// one another account owns or may write to is refused, since that
    /// account could put its own socket at the path, as it could in `/tmp`.
    ///
    /// # Errors
    ///
    /// See [`ProxySocketRefusal`].
    pub async fn bind(socket: &ProxySocket) -> Result<Self, ProxySocketRefusal> {
        let ProxySocket {
            path,
            group,
            own_folder,
        } = socket;
        if let Some(folder) = path.parent() {
            if *own_folder {
                prepare_folder(folder, *group)?;
            }
            closed_to_others(folder, nix::unistd::geteuid().as_raw())?;
        }
        clear(path)?;
        let listener = listen(path.clone())
            .await
            .map_err(ProxySocketRefusal::Unusable)?;
        // From here on, a refusal removes the socket with the listener.
        let listening = Self {
            listener: Arc::new(listener),
            path: path.clone(),
        };
        let bound = bound_at(path)?;
        if let Some(gid) = group {
            std::os::unix::fs::lchown(path, None, Some(*gid)).map_err(ProxySocketRefusal::Group)?;
        }
        let mode = if group.is_some() { 0o660 } else { 0o600 };
        set_mode(path, bound, mode)?;
        Ok(listening)
    }
}

/// Refuses `folder` unless the user `me` owns it and no one else may write
/// to it. The sticky bit doesn't help: in a folder such as `/tmp`, another
/// account can bind the path while Ladderback is stopped. Every folder
/// above it, as written and with links resolved, must be root's or `me`'s
/// and closed to others too, unless it is root's and sticky, as `/tmp` is:
/// another account could otherwise rename the folder away and put its own
/// in its place. This is the rule ssh applies to `authorized_keys`. And
/// every link on the way, as written, must be root's or `me`'s: another
/// account's link, even in `/tmp`, could lead elsewhere once checked.
fn closed_to_others(folder: &Path, me: u32) -> Result<(), ProxySocketRefusal> {
    let found = fs::metadata(folder).map_err(ProxySocketRefusal::Unusable)?;
    if found.uid() != me || found.mode() & 0o022 != 0 {
        return Err(ProxySocketRefusal::SharedFolder);
    }
    for written in folder.ancestors() {
        let found = fs::symlink_metadata(written).map_err(ProxySocketRefusal::Unusable)?;
        if found.file_type().is_symlink() && !link_is_closed(found.uid(), me) {
            return Err(ProxySocketRefusal::SharedFolder);
        }
    }
    let resolved = fs::canonicalize(folder).map_err(ProxySocketRefusal::Unusable)?;
    for above in folder
        .ancestors()
        .skip(1)
        .chain(resolved.ancestors().skip(1))
    {
        let found = fs::metadata(above).map_err(ProxySocketRefusal::Unusable)?;
        if !above_is_closed(found.uid(), found.mode(), me) {
            return Err(ProxySocketRefusal::SharedFolder);
        }
    }
    Ok(())
}

/// Whether a link on the way to the socket, owned by `uid`, is closed to
/// every account but root and `me`: only its owner may point it elsewhere.
fn link_is_closed(uid: u32, me: u32) -> bool {
    uid == 0 || uid == me
}

/// Whether a folder above the socket's, owned by `uid` with `mode`, is
/// closed to every account but root and `me`.
fn above_is_closed(uid: u32, mode: u32, me: u32) -> bool {
    let owner_trusted = uid == 0 || uid == me;
    let closed = mode & 0o022 == 0;
    let root_sticky = uid == 0 && mode & 0o1000 != 0;
    owner_trusted && (closed || root_sticky)
}

/// The device and inode of the socket at `path`, read without following a
/// link.
fn bound_at(path: &Path) -> Result<(u64, u64), ProxySocketRefusal> {
    let found = fs::symlink_metadata(path).map_err(ProxySocketRefusal::Unusable)?;
    if !found.file_type().is_socket() {
        return Err(ProxySocketRefusal::Replaced);
    }
    Ok((found.dev(), found.ino()))
}

/// Gives the socket at `path` its `mode`, if it is still the one bound as
/// `bound`. Neither Linux nor macOS sets a socket file's mode through the
/// socket's descriptor, so the path is used: its folder is closed to other
/// accounts, and the check refuses a link or another file put there since.
fn set_mode(path: &Path, bound: (u64, u64), mode: u32) -> Result<(), ProxySocketRefusal> {
    if bound_at(path)? != bound {
        return Err(ProxySocketRefusal::Replaced);
    }
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .map_err(ProxySocketRefusal::Unusable)
}

/// Makes the socket's own folder, or gives an existing one its mode and
/// group again.
fn prepare_folder(folder: &Path, group: Option<u32>) -> Result<(), ProxySocketRefusal> {
    let mode = if group.is_some() { 0o750 } else { 0o700 };
    match fs::DirBuilder::new().mode(mode).create(folder) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(ProxySocketRefusal::Unusable(error)),
    }
    if let Some(gid) = group {
        std::os::unix::fs::chown(folder, None, Some(gid)).map_err(ProxySocketRefusal::Group)?;
    }
    // The mode `create` gave went through the umask.
    fs::set_permissions(folder, fs::Permissions::from_mode(mode))
        .map_err(ProxySocketRefusal::Unusable)
}

/// Removes a socket left at `path` by a daemon that no longer serves it:
/// one that refuses a connection. A socket that takes one, or anything
/// that isn't a socket, is left as it is.
fn clear(path: &Path) -> Result<(), ProxySocketRefusal> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(ProxySocketRefusal::Unusable(error)),
        Ok(found) if !found.file_type().is_socket() => Err(ProxySocketRefusal::NotASocket),
        Ok(_) => match StdUnixStream::connect(path) {
            Ok(_) => Err(ProxySocketRefusal::InUse),
            Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
                fs::remove_file(path).map_err(ProxySocketRefusal::Unusable)
            }
            Err(error) => Err(ProxySocketRefusal::Unusable(error)),
        },
    }
}

/// The socket at `path`, listened on. It is made in two steps where there
/// is no `SOCK_CLOEXEC` (macOS), so it holds the spawn gate there, as the
/// TCP listener does: a child that held it would keep it served.
async fn listen(path: PathBuf) -> io::Result<UnixListener> {
    let listener = if IN_TWO_STEPS {
        spawn_gate::hold_blocking(move || StdUnixListener::bind(path)).await??
    } else {
        StdUnixListener::bind(path)?
    };
    listener.set_nonblocking(true)?;
    UnixListener::from_std(listener)
}

impl Drop for ProxySocketListener {
    fn drop(&mut self) {
        // Gone already, or not the daemon's to remove: either way the next
        // start finds it, and refuses or replaces it then.
        let _ = fs::remove_file(&self.path);
    }
}

impl axum::serve::Listener for ProxySocketListener {
    type Io = UnixStream;
    type Addr = ProxyPeer;

    /// The next connection and its account. One the system names no
    /// account for is closed; after a failure of the daemon's own, the
    /// accept is tried again `AFTER_FAILURE` later, as the TCP listener's
    /// is.
    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            match gated_accept(&self.listener, UnixListener::poll_accept).await {
                Ok((stream, _)) => match stream.peer_cred() {
                    Ok(credentials) => {
                        return (
                            stream,
                            ProxyPeer {
                                uid: credentials.uid(),
                            },
                        );
                    }
                    Err(error) => {
                        log::debug!("a connection to the proxy socket named no account: {error}");
                    }
                },
                Err(error) if is_lost_connection(&error) => {}
                Err(error) => {
                    log::error!(
                        "a connection to the proxy socket could not be accepted: {error}; trying again in {} s",
                        AFTER_FAILURE.as_secs()
                    );
                    tokio::time::sleep(AFTER_FAILURE).await;
                }
            }
        }
    }

    /// A Unix socket's listening end has no account of a peer.
    fn local_addr(&self) -> io::Result<Self::Addr> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "the proxy socket has no peer of its own",
        ))
    }
}

impl ServedListener for ProxySocketListener {
    type Peer = ProxyPeer;

    fn peer(addr: Self::Addr) -> Self::Peer {
        addr
    }
}

/// The peer every request on the proxy socket reads as its address.
const PROXIED_PEER: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0);

/// `router` served on the proxy socket: each request carries the fixed
/// peer `0.0.0.0:0` as `ConnectInfo<PeerAddr>`, which isn't loopback and
/// which every proxied client shares for sign-in waits, and its
/// [`ProxyPeer`]. The layer is the outermost, so every check and route
/// sees both.
pub fn proxied(router: Router) -> Router {
    router.layer(middleware::from_fn(proxy_on))
}

async fn proxy_on(
    ConnectInfo(peer): ConnectInfo<ProxyPeer>,
    mut request: Request,
    next: Next,
) -> Response {
    request
        .extensions_mut()
        .insert(ConnectInfo(PeerAddr(PROXIED_PEER)));
    request.extensions_mut().insert(peer);
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use axum::body::Body;
    use axum::extract::{ConnectInfo, Request};
    use axum::serve::Listener as _;
    use tower::ServiceExt as _;

    use super::*;
    use crate::PeerAddr;

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    /// A folder short enough for a socket's path on macOS.
    fn folder() -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix("lb")
            .tempdir_in("/tmp")
            .unwrap()
    }

    fn own(path: PathBuf, group: Option<u32>) -> ProxySocket {
        ProxySocket {
            path,
            group,
            own_folder: true,
        }
    }

    #[tokio::test]
    async fn its_own_folder_and_the_socket_are_the_daemons_users_alone() {
        let scratch = folder();
        let path = scratch.path().join("proxy").join("ladderback.sock");
        let listener = ProxySocketListener::bind(&own(path.clone(), None))
            .await
            .unwrap();
        assert_eq!(mode(&scratch.path().join("proxy")), 0o700);
        assert_eq!(mode(&path), 0o600);
        assert!(std::fs::metadata(&path).unwrap().file_type().is_socket());
        drop(listener);
        assert!(!path.exists(), "the socket is removed when it stops");
    }

    #[tokio::test]
    async fn a_group_may_connect_to_a_shared_socket() {
        let scratch = folder();
        let folder = scratch.path().join("proxy");
        // An existing folder is given the mode again.
        std::fs::create_dir(&folder).unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = folder.join("ladderback.sock");
        let gid = nix::unistd::getegid().as_raw();
        let _listener = ProxySocketListener::bind(&own(path.clone(), Some(gid)))
            .await
            .unwrap();
        assert_eq!(mode(&folder), 0o750);
        assert_eq!(mode(&path), 0o660);
        assert_eq!(std::fs::metadata(&path).unwrap().gid(), gid);
        assert_eq!(std::fs::metadata(&folder).unwrap().gid(), gid);
    }

    #[tokio::test]
    async fn a_configured_socket_leaves_its_folder_as_it_is() {
        let scratch = folder();
        std::fs::set_permissions(scratch.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = scratch.path().join("ladderback.sock");
        let _listener = ProxySocketListener::bind(&ProxySocket {
            path: path.clone(),
            group: None,
            own_folder: false,
        })
        .await
        .unwrap();
        assert_eq!(mode(scratch.path()), 0o755);
        assert_eq!(mode(&path), 0o600);
        let missing = ProxySocketListener::bind(&ProxySocket {
            path: scratch.path().join("gone").join("ladderback.sock"),
            group: None,
            own_folder: false,
        })
        .await;
        assert!(matches!(missing, Err(ProxySocketRefusal::Unusable(_))));
    }

    #[tokio::test]
    async fn a_folder_another_account_may_write_to_is_refused() {
        // Sticky, as `/tmp` is: another account still binds the path while
        // Ladderback is stopped.
        for open in [0o777, 0o1777, 0o770] {
            let scratch = folder();
            std::fs::set_permissions(scratch.path(), std::fs::Permissions::from_mode(open))
                .unwrap();
            let path = scratch.path().join("ladderback.sock");
            let refused = ProxySocketListener::bind(&ProxySocket {
                path: path.clone(),
                group: None,
                own_folder: false,
            })
            .await;
            assert!(
                matches!(refused, Err(ProxySocketRefusal::SharedFolder)),
                "mode {open:o}"
            );
            assert!(!path.exists(), "nothing is bound in a shared folder");
        }
    }

    #[tokio::test]
    async fn a_folder_another_account_owns_is_refused() {
        if nix::unistd::geteuid().is_root() {
            testkit::skip!("root owns `/`, the folder another account owns here");
        }
        // `/` is root's, and closed to everyone else.
        let refused = ProxySocketListener::bind(&ProxySocket {
            path: PathBuf::from("/ladderback-demo.sock"),
            group: None,
            own_folder: false,
        })
        .await;
        assert!(matches!(refused, Err(ProxySocketRefusal::SharedFolder)));
    }

    #[tokio::test]
    async fn a_link_put_at_the_path_after_binding_keeps_its_targets_mode() {
        let scratch = folder();
        let path = scratch.path().join("ladderback.sock");
        let _bound = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let identity = bound_at(&path).unwrap();
        // Kept linked, so no new file takes its inode.
        std::fs::hard_link(&path, scratch.path().join("kept.sock")).unwrap();
        let target = scratch.path().join("demo.txt");
        std::fs::write(&target, "demo").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        let refused = set_mode(&path, identity, 0o600);
        assert!(matches!(refused, Err(ProxySocketRefusal::Replaced)));
        assert_eq!(mode(&target), 0o644);
        // Another socket in its place is refused too.
        std::fs::remove_file(&path).unwrap();
        let _other = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let refused = set_mode(&path, identity, 0o600);
        assert!(matches!(refused, Err(ProxySocketRefusal::Replaced)));
        assert_ne!(mode(&path), 0o600);
    }

    #[tokio::test]
    async fn a_group_the_daemons_user_isnt_in_is_refused() {
        if nix::unistd::geteuid().is_root() {
            testkit::skip!("root may give a file to any group");
        }
        let scratch = folder();
        let path = scratch.path().join("proxy").join("ladderback.sock");
        // An ordinary user is never in the group `u32::MAX - 1`, which is
        // `nogroup` on some systems and no group at all on others.
        let refused = ProxySocketListener::bind(&own(path.clone(), Some(u32::MAX - 1))).await;
        assert!(matches!(refused, Err(ProxySocketRefusal::Group(_))));
    }

    #[tokio::test]
    async fn a_stale_socket_is_replaced_and_a_served_one_is_not() {
        let scratch = folder();
        let path = scratch.path().join("ladderback.sock");
        let configured = ProxySocket {
            path: path.clone(),
            group: None,
            own_folder: false,
        };
        // A daemon that was killed leaves its socket behind.
        drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
        let served = ProxySocketListener::bind(&configured).await.unwrap();
        let again = ProxySocketListener::bind(&configured).await;
        assert!(matches!(again, Err(ProxySocketRefusal::InUse)));
        assert!(path.exists(), "the served socket is left where it is");
        drop(served);
    }

    #[tokio::test]
    async fn a_link_at_the_path_is_left_as_it_is() {
        let scratch = folder();
        let path = scratch.path().join("ladderback.sock");
        // A link to a socket no one serves, which a stale socket would be.
        let stale = scratch.path().join("stale.sock");
        drop(std::os::unix::net::UnixListener::bind(&stale).unwrap());
        std::os::unix::fs::symlink(&stale, &path).unwrap();
        let refused = ProxySocketListener::bind(&ProxySocket {
            path: path.clone(),
            group: None,
            own_folder: false,
        })
        .await;
        assert!(matches!(refused, Err(ProxySocketRefusal::NotASocket)));
        assert!(
            std::fs::symlink_metadata(&path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[tokio::test]
    async fn a_folder_above_the_sockets_that_another_account_may_write_to_is_refused() {
        // Sticky helps only a folder root owns, as `/tmp`.
        for open in [0o770, 0o777, 0o1777] {
            let scratch = folder();
            let shared = scratch.path().join("shared");
            let inner = shared.join("inner");
            std::fs::create_dir_all(&inner).unwrap();
            std::fs::set_permissions(&inner, std::fs::Permissions::from_mode(0o700)).unwrap();
            std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(open)).unwrap();
            let path = inner.join("ladderback.sock");
            let refused = ProxySocketListener::bind(&ProxySocket {
                path: path.clone(),
                group: None,
                own_folder: false,
            })
            .await;
            assert!(
                matches!(refused, Err(ProxySocketRefusal::SharedFolder)),
                "mode {open:o}"
            );
            assert!(!path.exists());
        }
    }

    #[tokio::test]
    async fn a_shared_folder_reached_through_a_link_is_refused() {
        // `linked` is closed, but the folder it leads into sits in a shared
        // one, which another account can rename away.
        let scratch = folder();
        let shared = scratch.path().join("shared");
        let inner = shared.join("inner");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::set_permissions(&inner, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o777)).unwrap();
        let linked = scratch.path().join("linked");
        std::os::unix::fs::symlink(&inner, &linked).unwrap();
        let refused = ProxySocketListener::bind(&ProxySocket {
            path: linked.join("closed").join("ladderback.sock"),
            group: None,
            own_folder: true,
        })
        .await;
        assert!(matches!(refused, Err(ProxySocketRefusal::SharedFolder)));
    }

    #[tokio::test]
    async fn a_socket_in_the_systems_temporary_folder_is_accepted() {
        // `/tmp`, or `/var/folders/…` (a link to `/private/var/…`) on macOS:
        // root's sticky folders and folders of the user's own above it.
        let scratch = tempfile::Builder::new()
            .prefix("lb")
            .tempdir_in(std::env::temp_dir())
            .unwrap();
        let path = scratch.path().join("proxy").join("ladderback.sock");
        let listening = ProxySocketListener::bind(&own(path, None)).await;
        assert!(listening.is_ok(), "{listening:?}");
    }

    #[test]
    fn a_folder_above_is_root_s_or_the_daemons_users_and_closed_to_others() {
        let me = 501;
        // Root's or mine, closed: `/`, `/Users`, `/Users/<name>`.
        assert!(above_is_closed(0, 0o40755, me));
        assert!(above_is_closed(me, 0o40755, me));
        // Root's and sticky, as `/tmp` is.
        assert!(above_is_closed(0, 0o41777, me));
        // Another account's, even closed or sticky.
        assert!(!above_is_closed(1000, 0o40755, me));
        assert!(!above_is_closed(1000, 0o41777, me));
        // Writable by a group or anyone, unless root's and sticky.
        assert!(!above_is_closed(me, 0o40775, me));
        assert!(!above_is_closed(0, 0o40757, me));
        assert!(!above_is_closed(me, 0o41777, me));
    }

    #[test]
    fn a_link_on_the_way_to_the_socket_is_root_s_or_the_daemons_users() {
        let me = 501;
        // `/tmp` and `/var` on macOS are root's links; one of mine is mine
        // to keep.
        assert!(link_is_closed(0, me));
        assert!(link_is_closed(me, me));
        // Another account's link, even in root's sticky `/tmp`, is its to
        // point elsewhere once Ladderback has checked where it led.
        assert!(!link_is_closed(1000, me));
    }

    #[tokio::test]
    async fn a_file_that_isnt_a_socket_is_left_as_it_is() {
        let scratch = folder();
        let path = scratch.path().join("ladderback.sock");
        std::fs::write(&path, "demo").unwrap();
        let refused = ProxySocketListener::bind(&ProxySocket {
            path: path.clone(),
            group: None,
            own_folder: false,
        })
        .await;
        assert!(matches!(refused, Err(ProxySocketRefusal::NotASocket)));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "demo");
    }

    #[tokio::test]
    async fn a_connection_comes_with_the_account_it_is_from() {
        let scratch = folder();
        let path = scratch.path().join("ladderback.sock");
        let mut listener = ProxySocketListener::bind(&ProxySocket {
            path: path.clone(),
            group: None,
            own_folder: false,
        })
        .await
        .unwrap();
        let _client = UnixStream::connect(&path).await.unwrap();
        let (_io, peer) = listener.accept().await;
        assert_eq!(peer.uid, nix::unistd::geteuid().as_raw());
    }

    #[tokio::test]
    async fn a_proxied_request_has_a_fixed_peer_that_isnt_loopback() {
        let app = proxied(Router::new().route(
            "/",
            axum::routing::get(|request: Request| async move {
                let ConnectInfo(PeerAddr(addr)) = request.extensions().get().copied().unwrap();
                let peer: ProxyPeer = request.extensions().get().copied().unwrap();
                format!("{addr} {}", peer.uid)
            }),
        ));
        let mut request = Request::builder().uri("/").body(Body::empty()).unwrap();
        request
            .extensions_mut()
            .insert(ConnectInfo(ProxyPeer { uid: 1000 }));
        let response = app.oneshot(request).await.unwrap();
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        assert_eq!(body.as_ref(), b"0.0.0.0:0 1000");
    }
}

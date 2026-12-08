//! The proxy socket (§10.1, decision 214): a Unix socket a reverse proxy on
//! this machine connects to, where the system tells Ladderback which
//! account each connection comes from. Only the file's mode lets anyone
//! connect; [`crate::ProxyAuth`] decides whether the account is the proxy.

use std::io;
use std::path::PathBuf;

use axum::Router;
use tokio::net::UnixStream;

/// Who connected to the proxy socket, as the system says at accept
/// (`SO_PEERCRED` on Linux, `getpeereid` on macOS).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProxyPeer {
    pub uid: u32,
}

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
}

/// The proxy socket, listened on, for [`crate::serve_connections`]. Dropped,
/// it removes its file.
#[derive(Debug)]
pub struct ProxySocketListener {
    path: PathBuf,
}

impl ProxySocketListener {
    /// Listens on `socket`, replacing a socket no process serves any more.
    /// Call it within a tokio runtime.
    ///
    /// # Errors
    ///
    /// See [`ProxySocketRefusal`].
    pub async fn bind(socket: &ProxySocket) -> Result<Self, ProxySocketRefusal> {
        todo!("{socket:?}")
    }
}

impl axum::serve::Listener for ProxySocketListener {
    type Io = UnixStream;
    type Addr = ProxyPeer;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        todo!("{:?}", self.path)
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        todo!()
    }
}

/// `router` served on the proxy socket: each request carries the fixed
/// peer `0.0.0.0:0` as `ConnectInfo<PeerAddr>`, which isn't loopback and
/// which every proxied client shares for sign-in waits, and its
/// [`ProxyPeer`].
pub fn proxied(router: Router) -> Router {
    todo!("{router:?}")
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _, PermissionsExt as _};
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

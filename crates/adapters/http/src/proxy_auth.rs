//! Reverse-proxy sign-in (§10.1, decision 214). A proxy vouches for the
//! admin only on a connection to the proxy socket from the configured
//! account; no address, loopback's included, and no forwarded network
//! metadata is trusted.

use std::sync::atomic::AtomicBool;

use axum::extract::Request;
use axum::http::HeaderName;

const REMOTE_USER: HeaderName = HeaderName::from_static("remote-user");

/// Who can vouch for the admin, and the account name it must send.
#[derive(Debug)]
pub struct ProxyAuth {
    admin_user: String,
    /// The user ID the proxy connects to the proxy socket as.
    account: u32,
    /// Whether another account's `Remote-User` has been logged, which is
    /// said once, not at each request.
    warned: AtomicBool,
}

/// `admin-user` isn't 1 to 128 visible ASCII characters without a comma.
#[derive(Debug)]
pub struct InvalidProxyAdminUser;

/// An identity assertion the connection and header checks accepted for
/// this request.
#[derive(Clone, Copy)]
pub(crate) struct Proof(());

impl ProxyAuth {
    /// The proxy connecting as the user `account` vouches for the admin by
    /// sending `admin_user`.
    pub fn new(admin_user: String, account: u32) -> Result<Self, InvalidProxyAdminUser> {
        todo!("{admin_user} {account}")
    }

    pub(crate) fn proof(&self, request: &Request) -> Option<Proof> {
        todo!("{request:?} {:?}", self.warned)
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;

    use axum::body::Body;
    use axum::extract::ConnectInfo;

    use super::*;
    use crate::{PeerAddr, ProxyPeer};

    const PROXY: u32 = 1000;

    fn proxy() -> ProxyAuth {
        ProxyAuth::new("demo-admin".to_owned(), PROXY).unwrap()
    }

    fn request(users: &[&str]) -> Request {
        let mut request = Request::builder();
        for user in users {
            request = request.header(REMOTE_USER, *user);
        }
        request.body(Body::empty()).unwrap()
    }

    fn on_socket(users: &[&str], uid: u32) -> Request {
        let mut request = request(users);
        request.extensions_mut().insert(ProxyPeer { uid });
        request
    }

    #[test]
    fn only_the_proxys_account_on_the_socket_can_vouch_for_the_admin() {
        let proxy = proxy();
        assert!(proxy.proof(&on_socket(&["demo-admin"], PROXY)).is_some());
        assert!(
            proxy
                .proof(&on_socket(&["demo-admin"], PROXY + 1))
                .is_none()
        );
        assert!(proxy.proof(&on_socket(&["demo-admin"], 0)).is_none());
        // Loopback over TCP is any process on this machine.
        let mut over_tcp = request(&["demo-admin"]);
        over_tcp
            .extensions_mut()
            .insert(ConnectInfo(PeerAddr(SocketAddr::from((
                [127, 0, 0, 1],
                50000,
            )))));
        assert!(proxy.proof(&over_tcp).is_none());
        assert!(proxy.proof(&request(&["demo-admin"])).is_none());
    }

    #[test]
    fn the_proxy_must_send_the_admins_account_once_and_exactly() {
        let proxy = proxy();
        for users in [
            &[][..],
            &["Demo-admin"],
            &["demo-admin "],
            &["another-user"],
            &["demo-admin", "demo-admin"],
            &["demo-admin,demo-admin"],
        ] {
            assert!(proxy.proof(&on_socket(users, PROXY)).is_none(), "{users:?}");
        }
    }

    #[test]
    fn the_admins_account_name_is_one_exact_name() {
        assert!(ProxyAuth::new("a".repeat(128), PROXY).is_ok());
        assert!(ProxyAuth::new("a".to_owned(), PROXY).is_ok());
        for user in [
            "",
            "demo admin",
            "demo,admin",
            "démó-admin",
            &"a".repeat(129),
        ] {
            assert!(ProxyAuth::new(user.to_owned(), PROXY).is_err(), "{user}");
        }
    }
}

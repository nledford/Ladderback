//! Reverse-proxy sign-in (§10.1, decision 214). A proxy vouches for the
//! admin only on a connection to the proxy socket from the configured
//! account; no address, loopback's included, and no forwarded network
//! metadata is trusted.

use std::sync::atomic::{AtomicBool, Ordering};

use axum::extract::Request;
use axum::http::HeaderName;

const REMOTE_USER: HeaderName = HeaderName::from_static("remote-user");

/// Who connected to the proxy socket, as the system says at accept
/// (`SO_PEERCRED` on Linux, `getpeereid` on macOS).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProxyPeer {
    pub uid: u32,
}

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
        if !(1..=128).contains(&admin_user.len())
            || !admin_user
                .bytes()
                .all(|b| b.is_ascii_graphic() && b != b',')
        {
            return Err(InvalidProxyAdminUser);
        }
        Ok(Self {
            admin_user,
            account,
            warned: AtomicBool::new(false),
        })
    }

    /// The proof that the proxy vouches for the admin on `request`: it came
    /// over the proxy socket from the proxy's account, with exactly one
    /// `Remote-User`, the admin's account name. Another account's
    /// `Remote-User` on the socket is ignored, and said once in the log.
    pub(crate) fn proof(&self, request: &Request) -> Option<Proof> {
        let peer: &ProxyPeer = request.extensions().get()?;
        let mut values = request.headers().get_all(REMOTE_USER).iter();
        let first = values.next()?;
        if peer.uid != self.account {
            if !self.warned.swap(true, Ordering::Relaxed) {
                log::warn!(
                    "Remote-User ignored on the proxy socket from uid {}: only uid {} is the trusted proxy",
                    peer.uid,
                    self.account
                );
            }
            return None;
        }
        match values.next() {
            None if first.as_bytes() == self.admin_user.as_bytes() => Some(Proof(())),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;

    use axum::body::Body;
    use axum::extract::ConnectInfo;

    use super::*;
    use crate::PeerAddr;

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
    fn another_accounts_remote_user_is_logged_once() {
        crate::tests::captured_log::capture_the_log();
        let proxy = proxy();
        assert!(
            proxy
                .proof(&on_socket(&["demo-admin"], PROXY + 1))
                .is_none()
        );
        let first = crate::tests::captured_log::logged_here();
        assert_eq!(first.len(), 1, "{first:?}");
        assert!(
            proxy
                .proof(&on_socket(&["demo-admin"], PROXY + 2))
                .is_none()
        );
        let again = crate::tests::captured_log::logged_here();
        assert!(
            again.is_empty(),
            "a second request logs nothing new: {again:?}"
        );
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

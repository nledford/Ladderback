//! systemd's notification socket (`sd_notify(3)`; §16, decision 196): the
//! systemd unit is `Type=notify` with a watchdog, so the daemon says
//! `READY=1` once it listens and `WATCHDOG=1` while its scheduler's pulse
//! is fresh, and systemd restarts a daemon whose scheduler stopped. Sent
//! over std's `UnixDatagram` to the socket `NOTIFY_SOCKET` names: a path,
//! or on Linux an abstract name after `@`. Nothing else is ever sent, so
//! no secret can be (I4).

use std::ffi::OsStr;
use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::net::{SocketAddr, UnixDatagram};

/// The variable systemd names its notification socket in.
pub const NOTIFY_SOCKET: &str = "NOTIFY_SOCKET";

/// systemd's notification socket, as the daemon's service unit gives it.
#[derive(Debug)]
pub struct SystemdNotify {
    socket: UnixDatagram,
    address: SocketAddr,
}

impl SystemdNotify {
    /// The socket [`NOTIFY_SOCKET`] names: none when it is unset, as for a
    /// daemon systemd didn't start, and an error when it names none this
    /// daemon can send to.
    pub fn from_env() -> Option<io::Result<Self>> {
        std::env::var_os(NOTIFY_SOCKET).map(|socket| Self::at(&socket))
    }

    /// The socket at `socket`: a path, or an abstract name after `@`.
    pub fn at(socket: &OsStr) -> io::Result<Self> {
        let address = match socket.as_bytes().strip_prefix(b"@") {
            Some(name) => abstract_address(name)?,
            None => SocketAddr::from_pathname(socket)?,
        };
        Ok(Self {
            socket: UnixDatagram::unbound()?,
            address,
        })
    }

    /// Tells systemd the daemon is ready: it listens.
    pub fn ready(&self) -> io::Result<()> {
        self.send("READY=1")
    }

    /// Feeds systemd's watchdog: the scheduler's pulse is fresh.
    pub fn watchdog(&self) -> io::Result<()> {
        self.send("WATCHDOG=1")
    }

    fn send(&self, state: &str) -> io::Result<()> {
        self.socket
            .send_to_addr(state.as_bytes(), &self.address)
            .map(|_| ())
    }
}

/// The abstract socket `name` names, on Linux, where systemd may name one.
#[cfg(target_os = "linux")]
fn abstract_address(name: &[u8]) -> io::Result<SocketAddr> {
    use std::os::linux::net::SocketAddrExt as _;
    SocketAddr::from_abstract_name(name)
}

/// No abstract sockets here: systemd runs only on Linux.
#[cfg(not(target_os = "linux"))]
fn abstract_address(_name: &[u8]) -> io::Result<SocketAddr> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `listening` was sent next.
    fn heard(listening: &UnixDatagram) -> String {
        let mut buffer = [0_u8; 64];
        let read = listening.recv(&mut buffer).unwrap();
        String::from_utf8(buffer.get(..read).unwrap().to_vec()).unwrap()
    }

    #[test]
    fn ready_and_the_watchdog_reach_the_socket_at_a_path() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("notify");
        let listening = UnixDatagram::bind(&path).unwrap();
        let notify = SystemdNotify::at(path.as_os_str()).unwrap();
        notify.ready().unwrap();
        notify.watchdog().unwrap();
        assert_eq!(heard(&listening), "READY=1");
        assert_eq!(heard(&listening), "WATCHDOG=1");
    }

    #[test]
    fn a_socket_nothing_listens_at_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        let notify = SystemdNotify::at(folder.path().join("none").as_os_str()).unwrap();
        assert!(notify.ready().is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_abstract_socket_is_reached_by_its_name() {
        use std::os::linux::net::SocketAddrExt as _;

        let name = format!("ladderback-notify-test-{}", std::process::id());
        let listening =
            UnixDatagram::bind_addr(&SocketAddr::from_abstract_name(name.as_bytes()).unwrap())
                .unwrap();
        let notify = SystemdNotify::at(OsStr::new(&format!("@{name}"))).unwrap();
        notify.ready().unwrap();
        assert_eq!(heard(&listening), "READY=1");
    }
}

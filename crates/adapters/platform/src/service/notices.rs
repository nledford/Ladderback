//! What the daemon tells systemd, which runs it (operations §12; §16,
//! decision 201): `READY=1` and `WATCHDOG=1`, each a datagram to the socket
//! `NOTIFY_SOCKET` names, as `sd_notify(3)` sends it, with std's
//! `UnixDatagram` and no library. A path names a socket in the file system;
//! a name starting with `@` names one in Linux's abstract namespace, which
//! only Linux has. The watchdog is the one `WATCHDOG_USEC` gives, for this
//! process only when `WATCHDOG_PID` names it or is unset, as
//! `sd_watchdog_enabled(3)` reads them. Each datagram goes on a socket of its
//! own that never waits: a manager that can't take it now hasn't heard it.
//! launchd sets none of these, and so is told nothing.

use std::ffi::OsString;
use std::path::PathBuf;

use app::ports::{NotHeard, Notice, ServiceNotices};
use domain::SignedDuration;

/// The socket systemd listens on.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Socket {
    /// A socket in the file system, at an absolute path.
    Path(PathBuf),
    /// A socket in Linux's abstract namespace, by its name without the `@`.
    #[cfg(target_os = "linux")]
    Abstract(Vec<u8>),
}

/// Tells systemd, at the socket it named, what the daemon has to say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemdNotices {
    socket: Socket,
    watchdog: Option<SignedDuration>,
}

impl SystemdNotices {
    /// What tells the manager whose variables `env` reads, for the process
    /// `pid`: `None` when `NOTIFY_SOCKET` is unset, empty, or names a socket
    /// this platform can't reach (an abstract one off Linux, a `vsock:`
    /// address). The watchdog is `WATCHDOG_USEC`'s microseconds, none when
    /// it is unset, zero or not a number, or when `WATCHDOG_PID` names
    /// another process or is not a number.
    pub fn from_environment(env: impl Fn(&str) -> Option<OsString>, pid: u32) -> Option<Self> {
        let named = env("NOTIFY_SOCKET")?;
        let first = *named.as_encoded_bytes().first()?;
        let socket = match first {
            b'/' => Socket::Path(PathBuf::from(named)),
            #[cfg(target_os = "linux")]
            b'@' => Socket::Abstract(named.as_encoded_bytes().get(1..)?.to_vec()),
            _ => return None,
        };
        let number = |name: &str| env(name)?.to_str()?.parse::<u64>().ok();
        let for_this_process =
            env("WATCHDOG_PID").is_none_or(|_| number("WATCHDOG_PID") == Some(u64::from(pid)));
        let watchdog = number("WATCHDOG_USEC")
            .filter(|_| for_this_process)
            .filter(|&micros| micros > 0)
            .and_then(|micros| i64::try_from(micros).ok())
            .map(SignedDuration::from_micros);
        Some(Self { socket, watchdog })
    }

    /// What tells the manager listening at the socket `path`, which keeps
    /// `watchdog`.
    pub fn at(path: PathBuf, watchdog: Option<SignedDuration>) -> Self {
        Self {
            socket: Socket::Path(path),
            watchdog,
        }
    }
}

impl ServiceNotices for SystemdNotices {
    fn tell(&self, notice: Notice) -> Result<(), NotHeard> {
        let message: &[u8] = match notice {
            Notice::Ready => b"READY=1",
            Notice::Alive => b"WATCHDOG=1",
        };
        send(&self.socket, message).map_err(|error| NotHeard {
            detail: error.to_string(),
        })
    }

    fn watchdog(&self) -> Option<SignedDuration> {
        self.watchdog
    }
}

/// Sends `message` to `socket` as one datagram, on a socket of its own that
/// never waits.
#[cfg(unix)]
fn send(socket: &Socket, message: &[u8]) -> std::io::Result<()> {
    use std::os::unix::net::UnixDatagram;

    let sender = UnixDatagram::unbound()?;
    sender.set_nonblocking(true)?;
    let sent = match socket {
        Socket::Path(path) => sender.send_to(message, path)?,
        #[cfg(target_os = "linux")]
        Socket::Abstract(name) => {
            use std::os::linux::net::SocketAddrExt;
            let address = std::os::unix::net::SocketAddr::from_abstract_name(name)?;
            sender.send_to_addr(message, &address)?
        }
    };
    if sent == message.len() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "sent {sent} of {} bytes",
            message.len()
        )))
    }
}

/// No platform but Unix has the socket systemd listens on.
#[cfg(not(unix))]
fn send_other(_: &Socket, _: &[u8]) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(not(unix))]
use send_other as send;

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::os::unix::net::UnixDatagram;
    use std::sync::{Arc, Mutex};

    use app::contract;
    use app::contract::service_notices::ServiceNoticesHarness;

    use super::*;

    fn variables(set: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let set: Vec<(String, OsString)> = set
            .iter()
            .map(|(name, value)| ((*name).to_owned(), OsString::from(value)))
            .collect();
        move |name| {
            set.iter()
                .find(|(set, _)| set == name)
                .map(|(_, value)| value.clone())
        }
    }

    const PID: u32 = 4242;

    #[test]
    fn no_socket_named_is_no_manager_to_tell() {
        assert_eq!(SystemdNotices::from_environment(variables(&[]), PID), None);
        assert_eq!(
            SystemdNotices::from_environment(variables(&[("NOTIFY_SOCKET", "")]), PID),
            None
        );
        for unreachable in ["vsock:2:1234", "run/systemd/notify"] {
            assert_eq!(
                SystemdNotices::from_environment(
                    variables(&[
                        ("NOTIFY_SOCKET", unreachable),
                        ("WATCHDOG_USEC", "90000000")
                    ]),
                    PID
                ),
                None,
                "{unreachable}"
            );
        }
    }

    #[test]
    fn a_path_names_a_socket_in_the_file_system() {
        let notices = SystemdNotices::from_environment(
            variables(&[("NOTIFY_SOCKET", "/run/user/1000/systemd/notify")]),
            PID,
        );
        assert_eq!(
            notices,
            Some(SystemdNotices::at(
                PathBuf::from("/run/user/1000/systemd/notify"),
                None
            ))
        );
    }

    /// An abstract socket's name starts with `@`, which only Linux has.
    #[test]
    fn an_abstract_name_is_a_socket_on_linux_alone() {
        let notices = SystemdNotices::from_environment(
            variables(&[("NOTIFY_SOCKET", "@/org/freedesktop/systemd1/notify/42")]),
            PID,
        );
        #[cfg(target_os = "linux")]
        assert_eq!(
            notices.map(|notices| notices.socket),
            Some(Socket::Abstract(
                b"/org/freedesktop/systemd1/notify/42".to_vec()
            ))
        );
        #[cfg(not(target_os = "linux"))]
        assert_eq!(notices, None);
    }

    #[test]
    fn the_watchdog_is_watchdog_usec_for_this_process() {
        let watchdog = |set: &[(&str, &str)]| {
            let mut all = vec![("NOTIFY_SOCKET", "/run/notify")];
            all.extend_from_slice(set);
            SystemdNotices::from_environment(variables(&all), PID)
                .unwrap()
                .watchdog()
        };
        let ninety = Some(SignedDuration::from_secs(90));
        assert_eq!(watchdog(&[("WATCHDOG_USEC", "90000000")]), ninety);
        assert_eq!(
            watchdog(&[("WATCHDOG_USEC", "90000000"), ("WATCHDOG_PID", "4242")]),
            ninety
        );
        assert_eq!(
            watchdog(&[("WATCHDOG_USEC", "1")]),
            Some(SignedDuration::from_micros(1))
        );
        for no_watchdog in [
            vec![],
            vec![("WATCHDOG_USEC", "0")],
            vec![("WATCHDOG_USEC", "ninety")],
            vec![("WATCHDOG_USEC", "-5")],
            vec![("WATCHDOG_USEC", "18446744073709551615")],
            vec![("WATCHDOG_PID", "4242")],
            vec![("WATCHDOG_USEC", "90000000"), ("WATCHDOG_PID", "4243")],
            vec![("WATCHDOG_USEC", "90000000"), ("WATCHDOG_PID", "me")],
        ] {
            assert_eq!(watchdog(&no_watchdog), None, "{no_watchdog:?}");
        }
    }

    /// A socket bound in a scratch folder, as systemd's.
    struct Listening {
        folder: tempfile::TempDir,
        socket: Mutex<Option<UnixDatagram>>,
    }

    impl Listening {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let listening = Self {
                folder,
                socket: Mutex::new(None),
            };
            listening.come_back();
            listening
        }

        fn path(&self) -> PathBuf {
            self.folder.path().join("notify")
        }
    }

    impl ServiceNoticesHarness for Listening {
        fn notices(&self, watchdog: Option<SignedDuration>) -> Arc<dyn ServiceNotices> {
            Arc::new(SystemdNotices::at(self.path(), watchdog))
        }

        fn heard(&self) -> Vec<Notice> {
            let socket = self.socket.lock().unwrap();
            let socket = socket.as_ref().unwrap();
            let mut heard = Vec::new();
            let mut buffer = [0_u8; 256];
            while let Ok(length) = socket.recv(&mut buffer) {
                heard.push(match &buffer[..length] {
                    b"READY=1" => Notice::Ready,
                    b"WATCHDOG=1" => Notice::Alive,
                    other => panic!("heard {:?}", String::from_utf8_lossy(other)),
                });
            }
            heard
        }

        fn go_away(&self) {
            *self.socket.lock().unwrap() = None;
            std::fs::remove_file(self.path()).unwrap();
        }

        fn come_back(&self) {
            let socket = UnixDatagram::bind(self.path()).unwrap();
            socket.set_nonblocking(true).unwrap();
            *self.socket.lock().unwrap() = Some(socket);
        }
    }

    #[test]
    fn systemd_notices_meet_the_contract() {
        contract::service_notices::run(&Listening::new());
    }

    /// A manager whose socket is full hasn't heard: the send never waits.
    #[test]
    fn a_full_socket_is_not_waited_on() {
        let listening = Listening::new();
        let notices = listening.notices(None);
        let told = (0..100_000)
            .map(|_| notices.tell(Notice::Alive))
            .find(Result::is_err);
        assert!(told.is_some(), "every send was taken");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_abstract_socket_hears_its_notices() {
        use std::os::linux::net::SocketAddrExt;
        use std::os::unix::net::SocketAddr;

        let name = format!("ladderback-notify-test-{}", std::process::id());
        let address = SocketAddr::from_abstract_name(name.as_bytes()).unwrap();
        let socket = UnixDatagram::bind_addr(&address).unwrap();
        let notices = SystemdNotices::from_environment(
            variables(&[("NOTIFY_SOCKET", &format!("@{name}"))]),
            PID,
        )
        .unwrap();
        notices.tell(Notice::Ready).unwrap();
        let mut buffer = [0_u8; 64];
        let length = socket.recv(&mut buffer).unwrap();
        assert_eq!(&buffer[..length], b"READY=1");
    }
}

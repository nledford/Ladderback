//! Reverse-proxy sign-in as the configuration gives it (§10.1, decision
//! 214): the proxy proves itself by its connection, on Ladderback's proxy
//! socket as one operating-system account, never by an IP address.

use super::names::is_absolute_path;
use super::{InvalidValue, ValueKind};

/// The longest path the proxy socket takes: macOS keeps a Unix socket's
/// path in 104 bytes, its closing NUL among them, and Linux in 108.
pub const MAX_PROXY_SOCKET_BYTES: usize = 103;

/// The longest account name a `unix:` entry takes, past the 32 bytes
/// Linux's `useradd` allows and the short names macOS gives.
pub const MAX_PROXY_ACCOUNT_BYTES: usize = 64;

/// The `[serve.proxy-auth]` table: which account the proxy runs as, the
/// `Remote-User` it names the admin by, and where its socket is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxyAuthSettings {
    /// The one `unix:` entry of `trusted-proxies`.
    pub account: ProxyAccount,
    /// The account name the proxy sends for the admin. The HTTP adapter
    /// checks it before it starts serving.
    pub admin_user: String,
    /// `socket`, when it isn't the default in the data folder.
    pub socket: Option<ProxySocketPath>,
    /// `socket-group`: the group the socket is shared with, as a name.
    pub socket_group: Option<String>,
}

/// The operating-system account a trusted proxy connects to the proxy
/// socket as: a user ID, or a name looked up at start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProxyAccount {
    Uid(u32),
    Name(String),
}

impl ProxyAccount {
    /// The account an entry of `trusted-proxies` names, `unix:<account>`:
    /// digits only are a user ID; otherwise a name of ASCII letters,
    /// digits, `_`, `.` and `-`, not starting with `-`. An IP address, or
    /// anything else, is refused as [`ValueKind::TrustedProxy`].
    pub fn parse_entry(text: &str) -> Result<Self, InvalidValue> {
        let invalid = || InvalidValue::new(ValueKind::TrustedProxy, text);
        let account = text.strip_prefix("unix:").ok_or_else(invalid)?;
        if account.bytes().all(|b| b.is_ascii_digit()) {
            // Empty, or past `u32::MAX`, it isn't a user ID.
            return account.parse().map(Self::Uid).map_err(|_| invalid());
        }
        let named = account.len() <= MAX_PROXY_ACCOUNT_BYTES
            && !account.starts_with('-')
            && account
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'));
        if named {
            Ok(Self::Name(account.to_owned()))
        } else {
            Err(invalid())
        }
    }

    /// The entry as `trusted-proxies` holds it.
    pub fn entry(&self) -> String {
        match self {
            Self::Uid(uid) => format!("unix:{uid}"),
            Self::Name(name) => format!("unix:{name}"),
        }
    }
}

/// An absolute path of at most [`MAX_PROXY_SOCKET_BYTES`] for the proxy
/// socket. Its folder isn't checked here: the daemon finds it at start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxySocketPath(String);

impl ProxySocketPath {
    pub fn parse(text: &str) -> Result<Self, InvalidValue> {
        if is_absolute_path(text) && text.len() <= MAX_PROXY_SOCKET_BYTES {
            Ok(Self(text.to_owned()))
        } else {
            Err(InvalidValue::new(ValueKind::ProxySocket, text))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unix_entry_names_an_account_by_id_or_name() {
        for (text, account) in [
            ("unix:0", ProxyAccount::Uid(0)),
            ("unix:4294967295", ProxyAccount::Uid(u32::MAX)),
            ("unix:caddy", ProxyAccount::Name("caddy".to_owned())),
            ("unix:www-data", ProxyAccount::Name("www-data".to_owned())),
            ("unix:_caddy.1", ProxyAccount::Name("_caddy.1".to_owned())),
            (
                &format!("unix:{}", "a".repeat(MAX_PROXY_ACCOUNT_BYTES)),
                ProxyAccount::Name("a".repeat(MAX_PROXY_ACCOUNT_BYTES)),
            ),
        ] {
            let parsed = ProxyAccount::parse_entry(text).unwrap();
            assert_eq!(parsed, account, "{text}");
            assert_eq!(parsed.entry(), text);
        }
    }

    #[test]
    fn an_address_or_a_malformed_account_is_not_a_trusted_proxy() {
        for text in [
            "127.0.0.1",
            "::1",
            "192.0.2.10",
            "unix:",
            "Unix:caddy",
            "caddy",
            "unix:4294967296",
            "unix:-caddy",
            "unix:two words",
            "unix:café",
            "unix:a/b",
            &format!("unix:{}", "a".repeat(MAX_PROXY_ACCOUNT_BYTES + 1)),
        ] {
            assert_eq!(
                ProxyAccount::parse_entry(text),
                Err(InvalidValue::new(ValueKind::TrustedProxy, text)),
                "{text}"
            );
        }
    }

    #[test]
    fn a_proxy_socket_is_an_absolute_path_a_socket_can_have() {
        let longest = format!("/{}", "s".repeat(MAX_PROXY_SOCKET_BYTES - 1));
        for text in ["/run/ladderback/ladderback.sock", &longest] {
            assert_eq!(ProxySocketPath::parse(text).unwrap().as_str(), text);
        }
        let too_long = format!("/{}", "s".repeat(MAX_PROXY_SOCKET_BYTES));
        for text in ["", "ladderback.sock", "./ladderback.sock", &too_long] {
            assert_eq!(
                ProxySocketPath::parse(text),
                Err(InvalidValue::new(ValueKind::ProxySocket, text)),
                "{text}"
            );
        }
    }
}

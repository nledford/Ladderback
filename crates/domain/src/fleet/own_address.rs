//! Whether the page came in at the hub's own address (§16, decision 195,
//! amending decisions 121 and 193): the address its built-in TLS answers
//! to with its own certificate, so a token for it can pin that certificate.
//! Behind a reverse proxy the page's address is the proxy's, whose
//! certificate is a certificate authority's (decision 120), and a pinned
//! token for it could never verify.
//!
//! Only the page's `Host` tells the two apart, and only strictly: its host
//! is one of the names the certificate carries and its port is the one the
//! hub listens on. A proxy forwarding the hub's exact name and port is the
//! one case it can't see; its pinned guess fails closed (decision 186), and
//! the form's Change corrects it.

use super::route::{HTTPS_PORT, host_and_port, port_number};
use super::token::HubScheme;

/// The hub's own address: the port its built-in TLS listens on and the
/// names its certificate carries, an IPv6 address without brackets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubOwnAddress {
    port: u16,
    names: Vec<String>,
}

impl HubOwnAddress {
    /// The address of a hub listening on `port` whose certificate carries
    /// `names`.
    #[must_use]
    pub fn new(port: u16, names: Vec<String>) -> Self {
        Self { port, names }
    }

    /// Whether a page reached over `scheme` at `host`, as its `Host` header
    /// carries it (`name[:port]`, an IPv6 address in brackets), came in at
    /// this address. A plain `http://` page never did: it shows no
    /// certificate to pin.
    #[must_use]
    pub fn matches(&self, scheme: HubScheme, host: &str) -> bool {
        let Ok((name, port)) = host_and_port(host) else {
            return false;
        };
        scheme == HubScheme::Https
            && port.map_or(Ok(HTTPS_PORT), port_number) == Ok(self.port)
            && self.names.iter().any(|own| own.eq_ignore_ascii_case(name))
    }
}

#[cfg(test)]
mod tests;

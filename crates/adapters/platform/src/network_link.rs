//! The machine's network link (technical design §5, decision 80): the kind
//! of interface each IP family's default route leaves by, which a
//! location's rule is evaluated against. The kernel's routing tables and
//! `/sys/class/net` on Linux; `route -n get -inet default` and `-inet6
//! default`, `networksetup -listallhardwareports` and `ifconfig
//! <interface>` on macOS. The name of the Wi-Fi network an interface has
//! joined, asked only when a rule lists names: NetworkManager over D-Bus on
//! Linux, and `system_profiler -json SPAirPortDataType` on macOS. No error
//! repeats a name: it says where the machine is.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use app::ports::{NetworkLink, PlatformError};
use async_trait::async_trait;
use domain::planning::{
    CurrentNetworkName, DefaultRoute, DefaultRoutes, Family, InterfaceKind, Link, RouteState,
};

use crate::network;
use crate::source::{self, Program, attribute, unrecognized};

/// `RTF_UP` and `RTF_REJECT` of Linux's `route.h` and `ipv6_route.h`.
const RTF_UP: u32 = 0x1;
const RTF_REJECT: u32 = 0x200;

/// What `/proc/net/route` names as the interface of a route out of none.
const NO_INTERFACE: &str = "*";

/// `ARPHRD_ETHER` of Linux's `if_arp.h`.
const ARPHRD_ETHER: &str = "1";

/// The longest interface name the kernel takes (`IFNAMSIZ`, less its end).
const MAX_INTERFACE_NAME: usize = 15;

/// How long `system_profiler` may take: 4 to 9 s were seen (decision 80).
const PROFILE_TIMEOUT: Duration = Duration::from_secs(15);

/// The most bytes of `system_profiler`'s report read: it lists the networks
/// around too, so it runs to tens of KiB.
const MAX_PROFILE_BYTES: u64 = 1024 * 1024;

/// What macOS writes for a network's name it withholds.
const REDACTED: &str = "<redacted>";

/// Where NetworkManager is asked for the name: the system bus, or a bus at
/// an address (a stand-in's, in the tests).
#[derive(Clone, Debug)]
enum Bus {
    System,
    At(String),
}

/// Where an error says the name was read from.
impl std::fmt::Display for Bus {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::System => formatter.write_str("NetworkManager on the system bus"),
            Self::At(address) => write!(formatter, "NetworkManager on {address}"),
        }
    }
}

/// Reads `/proc/net/route`, `/proc/net/ipv6_route` and `/sys/class/net`,
/// or files and a folder laid out like them.
#[derive(Clone, Debug)]
pub struct KernelLink {
    route: PathBuf,
    ipv6_route: PathBuf,
    interfaces: PathBuf,
    timeout: Duration,
    bus: Bus,
}

impl KernelLink {
    pub fn system() -> Self {
        Self::at("/proc/net/route", "/proc/net/ipv6_route", "/sys/class/net")
    }

    /// Reads the IPv4 routes from `route`, the IPv6 ones from `ipv6_route`,
    /// and the interfaces from `interfaces`.
    pub fn at(
        route: impl Into<PathBuf>,
        ipv6_route: impl Into<PathBuf>,
        interfaces: impl Into<PathBuf>,
    ) -> Self {
        Self {
            route: route.into(),
            ipv6_route: ipv6_route.into(),
            interfaces: interfaces.into(),
            timeout: source::TIMEOUT,
            bus: Bus::System,
        }
    }

    /// Asks the NetworkManager on the bus at `address` for the network's
    /// name, in place of the one on the system bus.
    pub fn with_bus(self, address: impl Into<String>) -> Self {
        Self {
            bus: Bus::At(address.into()),
            ..self
        }
    }

    /// How long a read may take before its answer is given up.
    pub fn with_timeout(self, timeout: Duration) -> Self {
        Self { timeout, ..self }
    }
}

#[async_trait]
impl NetworkLink for KernelLink {
    async fn link(&self) -> Result<Link, PlatformError> {
        let reader = self.clone();
        source::blocking(self.route.display(), self.timeout, move || {
            reader.routes().map(|routes| routes.link())
        })
        .await
    }

    /// The kernel's tables, then NetworkManager, under one bound; a read
    /// given up names the one it was waiting on.
    async fn network_name(
        &self,
        family: Option<Family>,
    ) -> Result<Option<CurrentNetworkName>, PlatformError> {
        let given_up_at = tokio::time::Instant::now() + self.timeout;
        let reader = self.clone();
        let wifi = source::blocking(self.route.display(), self.timeout, move || {
            reader.wifi_interface(family)
        });
        let Some(interface) = wifi.await? else {
            return Ok(None);
        };
        let bus = self.bus.clone();
        let left = given_up_at.saturating_duration_since(tokio::time::Instant::now());
        source::blocking(&self.bus, left, move || {
            network_manager::current_network(&bus, &interface)
        })
        .await
    }
}

/// A default route as a routing table lists it, before its interface is
/// looked at.
struct Listed {
    metric: u32,
    interface: String,
    /// An `unreachable`, `blackhole` or `prohibit` route.
    leads_nowhere: bool,
}

impl KernelLink {
    /// Each family's default route of lowest metric that carries traffic,
    /// from both tables.
    fn routes(&self) -> Result<DefaultRoutes, PlatformError> {
        let Some(ipv4) = source::table(&self.route)? else {
            return Err(PlatformError::Unreadable {
                from: self.route.display().to_string(),
                detail: "no such file".to_owned(),
            });
        };
        let mut listed: Vec<(Family, Listed)> = ipv4_defaults(&self.route, &ipv4)?
            .into_iter()
            .map(|route| (Family::Ipv4, route))
            .collect();
        // A machine with IPv6 switched off has no table for it.
        if let Some(ipv6) = source::table(&self.ipv6_route)? {
            listed.extend(
                ipv6_defaults(&self.ipv6_route, &ipv6)?
                    .into_iter()
                    .map(|route| (Family::Ipv6, route)),
            );
        }
        let routes = listed
            .into_iter()
            .map(|(family, route)| self.default_route(family, route))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(DefaultRoutes::choose(routes))
    }

    /// Whether `route` carries traffic: it leads somewhere, out of an
    /// interface that is up and has a carrier (decision 63's rule). A route
    /// left behind by an interface that is gone, which `/sys/class/net`
    /// no longer lists, carries nothing either, like one out of a down one.
    fn default_route(&self, family: Family, route: Listed) -> Result<DefaultRoute, PlatformError> {
        let state = if route.leads_nowhere {
            RouteState::LeadsNowhere
        } else {
            match self.kind(&route.interface)? {
                Some(kind)
                    if network::interface_online(&self.interfaces.join(&route.interface))? =>
                {
                    RouteState::Carries(kind)
                }
                Some(_) | None => RouteState::InterfaceDown,
            }
        };
        Ok(DefaultRoute {
            family,
            metric: route.metric,
            interface: route.interface,
            state,
        })
    }

    /// The interface `family`'s default route leaves by, or for `None` the
    /// link's one interface, when it is a Wi-Fi one, whose network's name
    /// NetworkManager is asked for; `None` when it isn't Wi-Fi. The kernel
    /// says what the interface is, and NetworkManager is asked only for a
    /// Wi-Fi one, so a wired machine without NetworkManager has no network,
    /// as on macOS. No such route is an error, not "no network": the link
    /// was read a moment ago, and a rule's `except` must not hold on a
    /// route that has just gone.
    fn wifi_interface(&self, family: Option<Family>) -> Result<Option<String>, PlatformError> {
        let routes = self.routes()?;
        let Some(outgoing) = routes.interface(family) else {
            return Err(PlatformError::Unreadable {
                from: self.route.display().to_string(),
                detail: no_interface_to_name(family, routes.link()).to_owned(),
            });
        };
        Ok((outgoing.kind == InterfaceKind::WiFi).then(|| outgoing.interface.clone()))
    }

    /// The kind of the interface named `name`; `None` when there is no such
    /// interface.
    fn kind(&self, name: &str) -> Result<Option<InterfaceKind>, PlatformError> {
        let entry = self.interfaces.join(name);
        let found = match std::fs::symlink_metadata(&entry) {
            Ok(found) => found,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(PlatformError::Unreadable {
                    from: entry.display().to_string(),
                    detail: error.to_string(),
                });
            }
        };
        // cfg80211 links `phy80211` for every wireless interface; the older
        // wireless extensions make a `wireless` folder.
        if entry.join("phy80211").exists() || entry.join("wireless").exists() {
            return Ok(Some(InterfaceKind::WiFi));
        }
        let Some(kind) = attribute(&entry, "type")? else {
            return Err(unrecognized(&entry, "no type"));
        };
        if kind != ARPHRD_ETHER {
            return Ok(Some(InterfaceKind::Other));
        }
        // A bridge, a veth pair or a bond is linked from under
        // `devices/virtual/`; a port of the machine's from under its bus.
        let virtual_interface = found.file_type().is_symlink()
            && std::fs::read_link(&entry)
                .map_err(|error| PlatformError::Unreadable {
                    from: entry.display().to_string(),
                    detail: error.to_string(),
                })?
                .to_string_lossy()
                .contains("devices/virtual/");
        Ok(Some(if virtual_interface {
            InterfaceKind::Other
        } else {
            InterfaceKind::Wired
        }))
    }
}

/// An interface name as a route names it, refused when it could leave the
/// folder of interfaces or is longer than the kernel allows.
fn interface_name(from: &Path, name: &str) -> Result<String, PlatformError> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.len() > MAX_INTERFACE_NAME
    {
        return Err(unrecognized(from, &format!("interface {name}")));
    }
    Ok(name.to_owned())
}

/// The IPv4 default routes that are up, from `/proc/net/route`. The kernel
/// lists an `unreachable` or `prohibit` route with `RTF_REJECT`, and a
/// `blackhole` one without it, all out of no interface (`*`).
fn ipv4_defaults(from: &Path, table: &str) -> Result<Vec<Listed>, PlatformError> {
    let mut listed = Vec::new();
    // The first line names the columns.
    for line in table.lines().skip(1).filter(|line| !line.trim().is_empty()) {
        let fields: Vec<&str> = line.split('\t').map(str::trim).collect();
        let [
            interface,
            destination,
            _gateway,
            flags,
            _refcnt,
            _use,
            metric,
            mask,
            ..,
        ] = fields.as_slice()
        else {
            return Err(unrecognized(from, line));
        };
        if *destination != "00000000" || *mask != "00000000" {
            continue;
        }
        let flags = u32::from_str_radix(flags, 16).map_err(|_| unrecognized(from, line))?;
        let metric: u32 = metric.parse().map_err(|_| unrecognized(from, line))?;
        if flags & RTF_UP == 0 {
            continue;
        }
        listed.push(Listed {
            metric,
            leads_nowhere: flags & RTF_REJECT != 0 || *interface == NO_INTERFACE,
            interface: interface_name(from, interface)?,
        });
    }
    Ok(listed)
}

/// The IPv6 default routes that are up, from `/proc/net/ipv6_route`. The
/// kernel lists an `unreachable`, `blackhole` or `prohibit` route with
/// `RTF_REJECT`, out of `lo`.
fn ipv6_defaults(from: &Path, table: &str) -> Result<Vec<Listed>, PlatformError> {
    let mut listed = Vec::new();
    for line in table.lines().filter(|line| !line.trim().is_empty()) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let [
            destination,
            length,
            _source,
            _source_length,
            _next_hop,
            metric,
            _refcnt,
            _use,
            flags,
            interface,
        ] = fields.as_slice()
        else {
            return Err(unrecognized(from, line));
        };
        if destination.bytes().any(|byte| byte != b'0') || *length != "00" {
            continue;
        }
        let flags = u32::from_str_radix(flags, 16).map_err(|_| unrecognized(from, line))?;
        let metric = u32::from_str_radix(metric, 16).map_err(|_| unrecognized(from, line))?;
        if flags & RTF_UP == 0 {
            continue;
        }
        listed.push(Listed {
            metric,
            leads_nowhere: flags & RTF_REJECT != 0,
            interface: interface_name(from, interface)?,
        });
    }
    Ok(listed)
}

/// Asks `route -n get -inet default` and `-inet6 default`, `networksetup
/// -listallhardwareports`, `ifconfig <interface>` and `system_profiler -json
/// SPAirPortDataType` on macOS, or programs that answer as they do.
#[derive(Clone, Debug)]
pub struct RouteLink {
    route: Program,
    ports: Program,
    media: Program,
    profile: Program,
}

/// `route`'s flag for a route of no use: `reject` and `blackhole` routes.
const ROUTE_REJECT: &str = "REJECT";
const ROUTE_BLACKHOLE: &str = "BLACKHOLE";
/// `route`'s flag for a route that is up.
const ROUTE_UP: &str = "UP";

impl RouteLink {
    pub fn system() -> Self {
        Self::running(
            ("/sbin/route", ["-n", "get"].as_slice()),
            (
                "/usr/sbin/networksetup",
                ["-listallhardwareports"].as_slice(),
            ),
            ("/sbin/ifconfig", [].as_slice()),
            (
                "/usr/sbin/system_profiler",
                ["-json", "SPAirPortDataType"].as_slice(),
            ),
        )
    }

    /// Runs `route` with `-inet default`, then `-inet6 default`, after its
    /// arguments, then `ports` for the link and `media`, with the interface
    /// after its arguments, for a port that isn't Wi-Fi, or `profile` for
    /// the network's name, each a program and its arguments, with no
    /// environment, and reads what they print as `route -n get`,
    /// `networksetup -listallhardwareports`, `ifconfig <interface>` and
    /// `system_profiler -json SPAirPortDataType` print it. `profile` has
    /// 15 s and 1 MiB.
    pub fn running<A: Into<OsString> + Clone>(
        route: (impl Into<PathBuf>, &[A]),
        ports: (impl Into<PathBuf>, &[A]),
        media: (impl Into<PathBuf>, &[A]),
        profile: (impl Into<PathBuf>, &[A]),
    ) -> Self {
        Self {
            route: Program::new(route.0, route.1.iter().cloned()),
            ports: Program::new(ports.0, ports.1.iter().cloned()),
            media: Program::new(media.0, media.1.iter().cloned()),
            profile: Program::new(profile.0, profile.1.iter().cloned())
                .with_limits(PROFILE_TIMEOUT, MAX_PROFILE_BYTES),
        }
    }

    /// Each family's default route, the one `route` says the family's
    /// traffic leaves by. `media` is asked whether a port that isn't Wi-Fi
    /// is wired only when `wired_or_other`; without it such a port is other,
    /// which is all the network's name needs.
    async fn routes(&self, wired_or_other: bool) -> Result<DefaultRoutes, PlatformError> {
        let mut listed = Vec::with_capacity(2);
        for family in [Family::Ipv4, Family::Ipv6] {
            if let Some(route) = self.listed(family).await? {
                listed.push(route);
            }
        }
        let ports = if listed.iter().any(|(_, _, state)| state.is_none()) {
            self.ports.output().await?
        } else {
            String::new()
        };
        // Both families often leave by one interface: its kind is read once.
        let mut kinds: Vec<(String, InterfaceKind)> = Vec::with_capacity(2);
        let mut routes = Vec::with_capacity(listed.len());
        for (family, interface, state) in listed {
            let state = match state {
                Some(state) => state,
                None => match kinds.iter().find(|(name, _)| *name == interface) {
                    Some((_, kind)) => RouteState::Carries(*kind),
                    None => {
                        let kind = self.kind(&ports, &interface, wired_or_other).await?;
                        kinds.push((interface.clone(), kind));
                        RouteState::Carries(kind)
                    }
                },
            };
            routes.push(DefaultRoute {
                family,
                // `route` gives the one route a family's traffic takes.
                metric: 0,
                interface,
                state,
            });
        }
        Ok(DefaultRoutes::choose(routes))
    }

    /// `family`'s default route as `route` prints it: its interface, and
    /// `Some` state when it carries nothing, `None` when it leaves by an
    /// interface that is up, whose kind is still to be read. `None` when
    /// the family has no default route, which `route` says by printing
    /// nothing (and "not in table" on stderr) and exiting 0; a `route` that
    /// fails gives no answer.
    async fn listed(
        &self,
        family: Family,
    ) -> Result<Option<(Family, String, Option<RouteState>)>, PlatformError> {
        let which = match family {
            Family::Ipv4 => "-inet",
            Family::Ipv6 => "-inet6",
        };
        let extra = [OsStr::new(which), OsStr::new("default")];
        let route = self.route.output_with(&extra).await?;
        if route.trim().is_empty() {
            return Ok(None);
        }
        let field = |name: &str| {
            route
                .lines()
                .find_map(|line| line.trim().strip_prefix(name))
                .map(str::trim)
                .filter(|value| !value.is_empty())
        };
        let from = self.route.path.as_path();
        let interface = field("interface:").ok_or_else(|| unrecognized(from, "no interface"))?;
        let flags = field("flags:")
            .and_then(|flags| flags.strip_prefix('<'))
            .and_then(|flags| flags.strip_suffix('>'))
            .ok_or_else(|| unrecognized(from, "no flags"))?;
        let flagged = |flag: &str| flags.split(',').any(|set| set == flag);
        let state = if flagged(ROUTE_REJECT) || flagged(ROUTE_BLACKHOLE) {
            Some(RouteState::LeadsNowhere)
        } else if flagged(ROUTE_UP) {
            None
        } else {
            Some(RouteState::InterfaceDown)
        };
        Ok(Some((family, interface.to_owned(), state)))
    }

    /// The kind of `interface`, from `ports`, what `networksetup` listed,
    /// and for a port that isn't Wi-Fi, when `wired_or_other`, its medium.
    async fn kind(
        &self,
        ports: &str,
        interface: &str,
        wired_or_other: bool,
    ) -> Result<InterfaceKind, PlatformError> {
        Ok(
            match hardware_port(self.ports.path.as_path(), ports, interface)? {
                Port::WiFi => InterfaceKind::WiFi,
                Port::Other if wired_or_other => {
                    let media = self.media.output_with(&[interface.as_ref()]).await?;
                    if ethernet_medium(&media) {
                        InterfaceKind::Wired
                    } else {
                        InterfaceKind::Other
                    }
                }
                Port::Other | Port::Absent => InterfaceKind::Other,
            },
        )
    }
}

#[async_trait]
impl NetworkLink for RouteLink {
    async fn link(&self) -> Result<Link, PlatformError> {
        self.routes(true).await.map(|routes| routes.link())
    }

    /// `None` when `family`'s default route, or the link's one interface,
    /// isn't the Wi-Fi port. No such route is an error, as on Linux.
    async fn network_name(
        &self,
        family: Option<Family>,
    ) -> Result<Option<CurrentNetworkName>, PlatformError> {
        let routes = self.routes(false).await?;
        let Some(outgoing) = routes.interface(family) else {
            return Err(PlatformError::Unreadable {
                from: self.route.path.display().to_string(),
                detail: no_interface_to_name(family, routes.link()).to_owned(),
            });
        };
        if outgoing.kind != InterfaceKind::WiFi {
            return Ok(None);
        }
        let profile = self.profile.output().await?;
        current_network(self.profile.path.as_path(), &profile, &outgoing.interface)
    }
}

/// Why `family`'s interface, or for `None` the link's one, can't be named.
fn no_interface_to_name(family: Option<Family>, link: Link) -> &'static str {
    match (family, link) {
        (_, Link::NoRoute) => "no default route",
        (None, _) => "the IPv4 and IPv6 default routes leave by different interfaces",
        (Some(_), _) => "no default route in that family",
    }
}

/// The name of the network the Wi-Fi port `interface` has joined, from what
/// `system_profiler -json SPAirPortDataType` prints: `None` when the port's
/// block has no current network, and an error when there is no block for it. A name absent from that block, empty, longer than 32
/// bytes, `<redacted>` or not text is withheld: an error, never `None`, so a
/// rule's `except` can't hold on a name the platform kept back (decision 80).
/// No error repeats what was read: the report names the networks around.
fn current_network(
    from: &Path,
    profile: &str,
    interface: &str,
) -> Result<Option<CurrentNetworkName>, PlatformError> {
    use serde_json::Value;
    let report: Value =
        serde_json::from_str(profile).map_err(|_| unrecognized(from, "a report not JSON"))?;
    let blocks = report
        .get("SPAirPortDataType")
        .and_then(Value::as_array)
        .ok_or_else(|| unrecognized(from, "no SPAirPortDataType"))?;
    let mut matching = blocks
        .iter()
        .filter_map(|block| block.get("spairport_airport_interfaces"))
        .filter_map(Value::as_array)
        .flatten()
        .filter(|entry| entry.get("_name").and_then(Value::as_str) == Some(interface));
    let (Some(entry), None) = (matching.next(), matching.next()) else {
        return Err(unrecognized(
            from,
            &format!("not one block for the interface {interface}"),
        ));
    };
    let Some(current) = entry.get("spairport_current_network_information") else {
        return Ok(None);
    };
    match current.get("_name").and_then(Value::as_str) {
        Some(REDACTED) => Err(unrecognized(from, "the network's name redacted")),
        Some(name) => CurrentNetworkName::new(name.as_bytes())
            .map(Some)
            .ok_or_else(|| unrecognized(from, "a network's name empty or over 32 bytes")),
        None => Err(unrecognized(from, "no network's name as text")),
    }
}

/// What `networksetup -listallhardwareports` says of an interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Port {
    /// The Wi-Fi port.
    WiFi,
    /// Another hardware port: wired when its medium is Ethernet. Its name
    /// says nothing reliable ("USB 10/100/1G/2.5G LAN" is one, #452).
    Other,
    /// No hardware port, as a tunnel.
    Absent,
}

/// What `networksetup -listallhardwareports` says of `interface`, and an
/// error when it lists no port at all.
fn hardware_port(from: &Path, ports: &str, interface: &str) -> Result<Port, PlatformError> {
    let mut port = None;
    let mut seen = false;
    for line in ports.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix("Hardware Port:") {
            port = Some(name.trim());
            seen = true;
        } else if let Some(device) = line.strip_prefix("Device:")
            && device.trim() == interface
        {
            return Ok(match port {
                Some("Wi-Fi" | "AirPort") => Port::WiFi,
                _ => Port::Other,
            });
        }
    }
    if seen {
        Ok(Port::Absent)
    } else {
        Err(unrecognized(from, "no hardware port"))
    }
}

/// Whether `ifconfig <interface>` says the interface's medium is Ethernet:
/// its first `media:` line names a `…base…` medium (`1000baseT`,
/// `2500Base-T`, `10Gbase-T`), as the medium set (by hand) or the one active,
/// which `ifconfig` adds in brackets when the two differ: `autoselect
/// (2500Base-T <full-duplex>)` negotiated, `1000baseT <full-duplex> (none)`
/// set by hand on a port with no link. Every Ethernet medium a Mac's port
/// can have is such a one in xnu's `bsd/net/if_media.h`
/// (`IFM_SUBTYPE_ETHERNET_DESCRIPTIONS`), and no 802.11 medium is. Not
/// Ethernet: `autoselect` with no medium (Wi-Fi, a Thunderbolt port) or with
/// `(none)` (an Ethernet port with no link: nothing says its kind), `none`
/// (a port with no link), `<unknown type>` (a bridge), no `media:` line (a
/// tunnel). `status:` isn't read: a medium says what kind of port it is, as
/// the kernel's type does on Linux, whatever its carrier.
fn ethernet_medium(ifconfig: &str) -> bool {
    let Some(media) = ifconfig
        .lines()
        .find_map(|line| line.trim_start().strip_prefix("media:"))
    else {
        return false;
    };
    let (set, active) = media
        .split_once('(')
        .map_or((media, None), |(set, active)| (set, Some(active)));
    base_medium(set) || active.is_some_and(base_medium)
}

/// Whether `media`'s first word is a `…base…` medium: it starts with a digit
/// and contains `base` in any case.
fn base_medium(media: &str) -> bool {
    media.split_whitespace().next().is_some_and(|medium| {
        medium.starts_with(|c: char| c.is_ascii_digit())
            && medium
                .as_bytes()
                .windows(4)
                .any(|word| word.eq_ignore_ascii_case(b"base"))
    })
}

/// NetworkManager's answer, over D-Bus: its read-only properties only
/// (`DBus.Properties.Get`), which its bus policy lets an unprivileged process
/// read (decision 80). No error repeats a property's value or the service's
/// own message, only the D-Bus error's name.
#[cfg(target_os = "linux")]
mod network_manager {
    use std::time::Duration;

    use app::ports::PlatformError;
    use dbus::blocking::stdintf::org_freedesktop_dbus::Properties;
    use dbus::blocking::{Connection, Proxy};
    use dbus::channel::{BusType, Channel};
    use domain::planning::CurrentNetworkName;

    use super::Bus;

    const SERVICE: &str = "org.freedesktop.NetworkManager";
    const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
    const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
    const ACCESS_POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";

    /// `NM_DEVICE_TYPE_WIFI` of NetworkManager's D-Bus API.
    const DEVICE_TYPE_WIFI: u32 = 2;

    /// The most devices looked through: a machine has a handful.
    const MAX_DEVICES: usize = 256;

    /// How long one call may take; the whole read is bounded by the
    /// reader's timeout as well.
    const CALL_TIMEOUT: Duration = Duration::from_secs(2);

    /// The name of the Wi-Fi network the interface `interface` has joined,
    /// `None` when its access point is none (`/`).
    pub(super) fn current_network(
        bus: &Bus,
        interface: &str,
    ) -> Result<Option<CurrentNetworkName>, PlatformError> {
        let from = bus.to_string();
        let failed = |error: dbus::Error| PlatformError::Unreadable {
            from: from.clone(),
            detail: crate::source::detail(error.name().unwrap_or("a D-Bus error with no name")),
        };
        let unknown = |what: &str| PlatformError::Unrecognized {
            from: from.clone(),
            detail: what.to_owned(),
        };
        let connection = connect(bus).map_err(failed)?;
        let object = |path: dbus::Path<'static>| -> Proxy<'_, &Connection> {
            connection.with_proxy(SERVICE, path, CALL_TIMEOUT)
        };
        let devices: Vec<dbus::Path<'static>> = object("/org/freedesktop/NetworkManager".into())
            .get(SERVICE, "Devices")
            .map_err(failed)?;
        if devices.len() > MAX_DEVICES {
            return Err(unknown(&format!("more than {MAX_DEVICES} devices")));
        }
        let mut found = None;
        for device in devices {
            let name: String = object(device.clone())
                .get(DEVICE, "Interface")
                .map_err(failed)?;
            if name == interface {
                if found.is_some() {
                    return Err(unknown(&format!(
                        "two devices for the interface {interface}"
                    )));
                }
                found = Some(device);
            }
        }
        let Some(device) = found else {
            return Err(unknown(&format!("no device for the interface {interface}")));
        };
        let kind: u32 = object(device.clone())
            .get(DEVICE, "DeviceType")
            .map_err(failed)?;
        if kind != DEVICE_TYPE_WIFI {
            return Err(unknown(&format!("the interface {interface} is not Wi-Fi")));
        }
        let access_point: dbus::Path<'static> = object(device)
            .get(WIRELESS, "ActiveAccessPoint")
            .map_err(failed)?;
        if &*access_point == "/" {
            return Ok(None);
        }
        let ssid: Vec<u8> = object(access_point)
            .get(ACCESS_POINT, "Ssid")
            .map_err(failed)?;
        CurrentNetworkName::new(&ssid)
            .map(Some)
            .ok_or_else(|| unknown("a network's name empty or over 32 bytes"))
    }

    /// A connection of its own to `bus`, closed when dropped.
    fn connect(bus: &Bus) -> Result<Connection, dbus::Error> {
        let channel = match bus {
            Bus::System => Channel::get_private(BusType::System)?,
            Bus::At(address) => {
                let mut channel = Channel::open_private(address)?;
                channel.register()?;
                channel
            }
        };
        Ok(Connection::from(channel))
    }
}

/// NetworkManager is a Linux service: elsewhere the kernel's reader has no
/// name to give.
#[cfg(not(target_os = "linux"))]
mod network_manager_not_linux {
    use app::ports::PlatformError;
    use domain::planning::CurrentNetworkName;

    use super::Bus;

    pub(super) fn current_network(
        bus: &Bus,
        _interface: &str,
    ) -> Result<Option<CurrentNetworkName>, PlatformError> {
        Err(PlatformError::Unreadable {
            from: bus.to_string(),
            detail: "NetworkManager is read only on Linux".to_owned(),
        })
    }
}

#[cfg(not(target_os = "linux"))]
use network_manager_not_linux as network_manager;

/// This machine's network link: `route` and `networksetup` on macOS, the
/// kernel's elsewhere.
pub fn system_link() -> Arc<dyn NetworkLink> {
    if cfg!(target_os = "macos") {
        Arc::new(RouteLink::system())
    } else {
        Arc::new(KernelLink::system())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ifconfig <interface>` as macOS 27 prints it for a port whose `media:`
    /// line is `media`, its addresses made up.
    fn ifconfig(media: &str, status: &str) -> String {
        format!(
            "en10: flags=8863<UP,BROADCAST,SMART,RUNNING,SIMPLEX,MULTICAST> mtu 1500\n\toptions=6464<VLAN_MTU,TSO4,TSO6,CHANNEL_IO,PARTIAL_CSUM,ZEROINVERT_CSUM>\n\tether 02:00:00:00:00:0a\n\tinet 192.0.2.10 netmask 0xffffff00 broadcast 192.0.2.255\n\tnd6 options=201<PERFORMNUD,DAD>\n\tmedia: {media}\n\tstatus: {status}\n"
        )
    }

    /// The medium in brackets after `autoselect` is the one negotiated; a
    /// medium set by hand stands alone, with the active one, `(none)` with no
    /// link, in brackets after it. Either is Ethernet when it names a
    /// `…base…` medium, in either case, as every medium a Mac's Ethernet
    /// port can have does in xnu's `bsd/net/if_media.h`. Whether the port
    /// is up isn't read: the medium says what kind of port it is, as the
    /// kernel's type does on Linux, whatever its carrier.
    #[test]
    fn a_medium_that_names_a_base_medium_is_ethernet() {
        for (media, status) in [
            ("autoselect (2500Base-T <full-duplex>)", "active"),
            (
                "autoselect (1000baseT <full-duplex,flow-control>)",
                "active",
            ),
            ("autoselect (10Gbase-T <full-duplex>)", "active"),
            ("autoselect (100baseTX <full-duplex>)", "active"),
            ("autoselect (5000BASE-T)", "active"),
            ("1000baseT <full-duplex>", "active"),
            ("1000baseT <full-duplex> (none)", "inactive"),
        ] {
            assert!(
                ethernet_medium(&ifconfig(media, status)),
                "{media}, {status}"
            );
        }
    }

    /// What this Mac's ports that aren't Ethernet print, and what isn't a
    /// medium at all: no answer says Ethernet but a `…base…` medium.
    #[test]
    fn any_other_medium_is_not_ethernet() {
        for media in [
            // Wi-Fi, a Thunderbolt port, an Ethernet port with no link, a
            // port that has none, a bridge.
            "autoselect",
            "autoselect <full-duplex>",
            "autoselect (none)",
            "none",
            "<unknown type>",
            // An 802.11 medium, an Ethernet medium of xnu's that names no
            // `base`, and text that only looks like one.
            "autoselect (DS11)",
            "homePNA",
            "base",
            "autoselect (base-T)",
            "autoselect (2500Bas)",
            "",
            "autoselect (",
            "(",
        ] {
            assert!(!ethernet_medium(&ifconfig(media, "active")), "{media:?}");
        }
        for text in [
            "",
            "en10: flags=8863<UP> mtu 1500\n\tstatus: active\n",
            "\tsupported media: 1000baseT\n",
            "status: active (1000baseT)\n",
            "\tmedia:",
            "media: autoselect\n\tmedia: 1000baseT\n",
            "media: ２５００Base-T\n",
        ] {
            assert!(!ethernet_medium(text), "{text:?}");
        }
    }
}

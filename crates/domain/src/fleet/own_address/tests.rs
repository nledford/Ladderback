use super::*;

/// A hub listening on 9898, its certificate naming loopback's names, its
/// LAN address and one allowed host.
fn own() -> HubOwnAddress {
    HubOwnAddress::new(
        9898,
        [
            "127.0.0.1",
            "192.168.1.10",
            "::1",
            "hub.example.lan",
            "localhost",
        ]
        .map(str::to_owned)
        .to_vec(),
    )
}

#[test]
fn the_hubs_own_name_and_port_is_its_own_address() {
    assert!(own().matches(HubScheme::Https, "hub.example.lan:9898"));
    // A name is matched in any case, as DNS reads it.
    assert!(own().matches(HubScheme::Https, "Hub.Example.LAN:9898"));
}

#[test]
fn a_proxys_name_is_not_the_hubs_own_address() {
    assert!(!own().matches(HubScheme::Https, "ladder.example.com:9898"));
    assert!(!own().matches(HubScheme::Https, "ladder.example.com"));
}

#[test]
fn the_hubs_name_on_another_port_is_not_its_own_address() {
    // A proxy reusing the hub's name on its own port, the default one
    // included.
    assert!(!own().matches(HubScheme::Https, "hub.example.lan:443"));
    assert!(!own().matches(HubScheme::Https, "hub.example.lan"));
    assert!(!own().matches(HubScheme::Https, "hub.example.lan:9899"));
}

#[test]
fn a_host_without_a_port_means_https_default_port() {
    let at_443 = HubOwnAddress::new(443, vec!["hub.example.lan".to_owned()]);
    assert!(at_443.matches(HubScheme::Https, "hub.example.lan"));
    assert!(!at_443.matches(HubScheme::Https, "hub.example.lan:9898"));
}

#[test]
fn an_ip_literal_the_certificate_names_is_the_hubs_own_address() {
    assert!(own().matches(HubScheme::Https, "192.168.1.10:9898"));
    assert!(!own().matches(HubScheme::Https, "192.168.1.11:9898"));
    assert!(!own().matches(HubScheme::Https, "192.168.1.10:443"));
}

#[test]
fn an_ipv6_address_in_brackets_is_matched_without_them() {
    assert!(own().matches(HubScheme::Https, "[::1]:9898"));
    assert!(!own().matches(HubScheme::Https, "[::1]:443"));
    assert!(!own().matches(HubScheme::Https, "[::2]:9898"));
    // Without brackets, a `Host` can't carry an IPv6 address and a port.
    assert!(!own().matches(HubScheme::Https, "::1:9898"));
}

#[test]
fn a_plain_http_page_is_never_at_the_hubs_own_address() {
    assert!(!own().matches(HubScheme::Http, "hub.example.lan:9898"));
    assert!(!own().matches(HubScheme::Http, "127.0.0.1:9898"));
}

#[test]
fn a_malformed_host_is_not_the_hubs_own_address() {
    for host in [
        "",
        ":9898",
        "hub.example.lan:",
        "hub.example.lan:0",
        "hub.example.lan:x",
        "[hub]:9898",
    ] {
        assert!(!own().matches(HubScheme::Https, host), "{host}");
    }
}

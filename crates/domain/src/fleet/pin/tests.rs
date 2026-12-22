use super::*;

const HUB: &str = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
const RECOVERY: &str = "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c";
const CERT: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

fn key(hex: &str) -> PublicKey {
    PublicKey::from_hex(hex).unwrap()
}

fn pin() -> HubPin {
    HubPin::new(
        key(HUB),
        TokenTls::Pinned(Fingerprint::from_digest([0x5a; 32])),
        key(RECOVERY),
        HubAddress::parse("https://hub.example:9898").unwrap(),
    )
}

fn text(lines: &[&str]) -> String {
    lines.iter().map(|line| format!("{line}\n")).collect()
}

#[test]
fn a_new_pin_starts_at_the_first_generation_and_no_recovery() {
    let pin = pin();
    assert_eq!(pin.recovery_number, 0);
    assert_eq!(pin.generation, 1);
    assert_eq!(pin.hub_key, key(HUB));
    assert_eq!(pin.recovery_key, key(RECOVERY));
    assert_eq!(pin.address.as_str(), "https://hub.example:9898");
}

#[test]
fn a_pin_is_written_as_name_value_lines() {
    let mut pin = pin();
    pin.tls = TokenTls::Pinned(Fingerprint::from_digest(
        <[u8; 32]>::try_from((0..32u8).map(|i| (i % 16) * 0x11).collect::<Vec<_>>()).unwrap(),
    ));
    pin.recovery_number = 3;
    pin.generation = 7;
    assert_eq!(
        pin.to_text(),
        text(&[
            &format!("hub-key = {HUB}"),
            "tls = 00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff",
            &format!("recovery-key = {RECOVERY}"),
            "recovery-number = 3",
            "generation = 7",
            "address = https://hub.example:9898",
        ])
    );
}

#[test]
fn a_pin_reads_back_what_it_wrote() {
    let mut behind_a_proxy = pin();
    behind_a_proxy.tls = TokenTls::Ca;
    behind_a_proxy.recovery_number = u32::MAX;
    behind_a_proxy.generation = 0;
    for pin in [pin(), behind_a_proxy] {
        assert_eq!(HubPin::parse(&pin.to_text()), Ok(pin.clone()));
    }
    assert!(pin().to_text().contains("\ntls = 5a5a"));
    let mut ca = pin();
    ca.tls = TokenTls::Ca;
    assert!(ca.to_text().contains("\ntls = ca\n"));
}

/// The consent line grants commands only to the hub key whose fingerprint
/// it names; following a recovery hands over to another hub key, which
/// starts with no consent.
#[test]
fn consent_is_bound_to_the_pinned_hub_key_and_following_a_recovery_drops_it() {
    let mut pin = pin();
    assert!(!pin.consents_to_commands());
    assert_eq!(pin.set_commands_consent(true), Ok(true));
    assert!(pin.consents_to_commands());
    let expected = format!("consent = {}\n", Fingerprint::of_key(&key(HUB)).full_hex());
    assert!(pin.to_text().contains(&expected), "{}", pin.to_text());
    assert_eq!(HubPin::parse(&pin.to_text()), Ok(pin.clone()));

    let other = format!(
        "consent = {}\n",
        Fingerprint::of_key(&key(RECOVERY)).full_hex()
    );
    let for_another = HubPin::parse(&pin.to_text().replacen(&expected, &other, 1)).unwrap();
    assert!(!for_another.consents_to_commands());

    pin.follow(recovery(2)).unwrap();
    assert!(!pin.consents_to_commands());
    assert!(!pin.to_text().contains("consent ="));
    assert_eq!(pin.set_commands_consent(true), Ok(true));
    assert_eq!(pin.set_commands_consent(true), Ok(false));
    assert_eq!(pin.set_commands_consent(false), Ok(true));
    assert!(!pin.consents_to_commands());
    assert!(!pin.to_text().contains("consent ="));
}

/// The pin's consent answers only for the hub it pins: neither another
/// hub's key nor a pin that holds no consent lets a hub command it.
#[test]
fn a_pin_consents_only_to_the_commands_of_the_hub_it_pins() {
    let mut pin = pin();
    assert!(!pin.consents_to_commands_of(&key(HUB)));
    pin.set_commands_consent(true).unwrap();
    assert!(pin.consents_to_commands_of(&key(HUB)));
    assert!(!pin.consents_to_commands_of(&key(RECOVERY)));
}

/// A `consent` that isn't a fingerprint, or is given twice, is refused.
#[test]
fn a_consent_line_that_cant_be_read_or_is_given_twice_is_refused() {
    let good = pin().to_text();
    let one = format!("{good}consent = nope\n");
    assert_eq!(
        HubPin::parse(&one),
        Err(PinRefused::Unreadable { name: "consent" })
    );
    let printed = Fingerprint::of_key(&key(HUB)).full_hex();
    let twice = format!("{good}consent = {printed}\nconsent = {printed}\n");
    assert_eq!(
        HubPin::parse(&twice),
        Err(PinRefused::Repeated { name: "consent" })
    );
}

/// Decision 120: a reader ignores names it doesn't know and keeps them when
/// it rewrites the file, so a newer agent's pin survives an older agent.
#[test]
fn names_this_build_doesnt_know_are_kept_in_their_order() {
    let newer = text(&[
        "hub-release = 0.9.0",
        &format!("hub-key = {HUB}"),
        &format!("tls = {CERT}"),
        "statement-address = https://hub.example:443 pinned",
        &format!("recovery-key = {RECOVERY}"),
        "recovery-number = 2",
        "",
        "  generation   =   5  ",
        "address = https://hub.example:9898",
        "hub-release = 0.9.1",
        "empty =",
    ]);
    let pin = HubPin::parse(&newer).unwrap();
    assert_eq!(pin.generation, 5);
    assert_eq!(pin.recovery_number, 2);
    assert_eq!(
        pin.tls,
        TokenTls::Pinned(Fingerprint::from_digest([
            0, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
            0xff, 0, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff
        ]))
    );
    let written = pin.to_text();
    assert!(
        written.ends_with(&text(&[
            "address = https://hub.example:9898",
            "hub-release = 0.9.0",
            "statement-address = https://hub.example:443 pinned",
            "hub-release = 0.9.1",
            "empty = ",
        ])),
        "{written}"
    );
    assert_eq!(HubPin::parse(&written), Ok(pin));
}

/// Decision 120: a newer agent's pin may hold a few dozen addresses (the
/// person's own and the latest transport statement's) under names this
/// build doesn't know; it is read and kept whole.
#[test]
fn a_newer_pin_of_a_few_dozen_addresses_is_read_and_kept() {
    let mut newer = pin().to_text();
    for n in 0..48 {
        newer.push_str(&format!(
            "statement-address = https://hub-{n:02}.example:9898 pinned\n"
        ));
    }
    assert!(newer.len() > 2 * 1024, "{}", newer.len());
    let read = HubPin::parse(&newer).unwrap();
    assert_eq!(read.to_text(), newer);
}

#[test]
fn a_pin_with_windows_line_breaks_and_no_last_one_is_read() {
    let crlf = pin().to_text().replace('\n', "\r\n");
    assert_eq!(HubPin::parse(&crlf), Ok(pin()));
    let unended = pin().to_text();
    assert_eq!(HubPin::parse(unended.trim_end()), Ok(pin()));
}

#[test]
fn a_line_that_isnt_a_name_and_value_is_refused_by_its_number() {
    let good = pin().to_text();
    for bad in [
        "no equals sign",
        "= value",
        "Hub-Key = value",
        "hub key = value",
        "hub_key = value",
        "名前 = value",
    ] {
        let text = format!("{good}\n{bad}\n");
        assert_eq!(
            HubPin::parse(&text),
            Err(PinRefused::Malformed { line: 8 }),
            "{bad:?}"
        );
    }
}

#[test]
fn a_known_name_given_twice_is_refused() {
    let text = format!("{}generation = 9\n", pin().to_text());
    assert_eq!(
        HubPin::parse(&text),
        Err(PinRefused::Repeated { name: "generation" })
    );
}

#[test]
fn every_known_name_but_none_is_needed() {
    let whole = pin().to_text();
    for name in KNOWN {
        let without: String = whole
            .lines()
            .filter(|line| !line.starts_with(&format!("{name} =")))
            .map(|line| format!("{line}\n"))
            .collect();
        assert_eq!(
            HubPin::parse(&without),
            Err(PinRefused::Missing { name }),
            "{name}"
        );
    }
}

#[test]
fn a_value_that_cant_be_read_is_refused_by_its_name() {
    let small_order = "0000000000000000000000000000000000000000000000000000000000000000";
    for (name, value) in [
        ("hub-key", small_order),
        ("hub-key", "not hex"),
        ("tls", "CA"),
        ("tls", CERT.get(1..).unwrap()),
        ("recovery-key", HUB.get(2..).unwrap()),
        ("recovery-number", "-1"),
        ("recovery-number", "+1"),
        ("recovery-number", "18446744073709551616"),
        ("generation", "one"),
        ("generation", ""),
        ("address", "ftp://hub.example"),
    ] {
        let text: String = pin()
            .to_text()
            .lines()
            .map(|line| {
                if line.starts_with(&format!("{name} =")) {
                    format!("{name} = {value}\n")
                } else {
                    format!("{line}\n")
                }
            })
            .collect();
        let name = KNOWN.into_iter().find(|known| *known == name).unwrap();
        assert_eq!(
            HubPin::parse(&text),
            Err(PinRefused::Unreadable { name }),
            "{name} = {value}"
        );
    }
}

#[test]
fn a_pin_past_the_most_bytes_is_refused_unread() {
    let mut text = pin().to_text();
    text.push_str(&"x".repeat(MAX_PIN_BYTES - text.len() - 4));
    text.push_str(" = \n");
    assert_eq!(text.len(), MAX_PIN_BYTES);
    assert!(HubPin::parse(&text).is_ok());
    text.push('\n');
    assert_eq!(HubPin::parse(&text), Err(PinRefused::TooLong));
}

/// A pin is written back as `name = value` lines, which a pin of compact
/// `name=value` lines outgrows: one that would be written past the most
/// bytes is refused when it is read, so every pin read can be written and
/// read again.
#[test]
fn a_pin_that_would_be_written_past_the_most_bytes_is_refused() {
    let mut text = pin().to_text();
    let mut n = 0;
    while text.len() + 12 <= MAX_PIN_BYTES {
        text.push_str(&format!("x{n:07}=1\n"));
        n += 1;
    }
    assert!(text.len() <= MAX_PIN_BYTES, "{}", text.len());
    assert_eq!(HubPin::parse(&text), Err(PinRefused::TooLong));
    let mut fits = pin().to_text();
    while fits.len() + 14 <= MAX_PIN_BYTES {
        fits.push_str(&format!("x{n:07} = 1\n"));
        n += 1;
    }
    let read = HubPin::parse(&fits).unwrap();
    assert_eq!(read.to_text(), fits);
}

fn address(text: &str) -> HubAddress {
    HubAddress::parse(text).unwrap()
}

/// Decision 120: the address the person gives a paired machine is kept in
/// `hub-pin` beside the token's, written after it and read back.
#[test]
fn an_address_the_person_gave_is_written_after_the_tokens_and_read_back() {
    let mut pin = pin();
    assert!(
        pin.give_address(address("https://hub-new.example:9898"))
            .unwrap()
    );
    let written = pin.to_text();
    assert!(
        written.ends_with(&text(&[
            "address = https://hub.example:9898",
            "given-address = https://hub-new.example:9898",
        ])),
        "{written}"
    );
    assert_eq!(HubPin::parse(&written), Ok(pin.clone()));
    assert_eq!(
        pin.given_address,
        Some(address("https://hub-new.example:9898"))
    );
}

/// Decision 120: the agent tries the address the person gave, then the
/// token's, which no later address removes.
#[test]
fn the_address_the_person_gave_is_tried_before_the_tokens() {
    let mut pin = pin();
    let tried = |pin: &HubPin| -> Vec<String> {
        pin.addresses()
            .map(|address| address.as_str().to_owned())
            .collect()
    };
    assert_eq!(tried(&pin), ["https://hub.example:9898"]);
    assert!(
        pin.give_address(address("https://hub-new.example:9898"))
            .unwrap()
    );
    assert_eq!(
        tried(&pin),
        ["https://hub-new.example:9898", "https://hub.example:9898"]
    );
    assert!(
        pin.give_address(address("https://hub-newer.example:9898"))
            .unwrap()
    );
    assert_eq!(
        tried(&pin),
        ["https://hub-newer.example:9898", "https://hub.example:9898"]
    );
}

/// Giving the address already kept changes nothing, and giving the
/// token's own address drops the other, so no address is tried twice.
#[test]
fn giving_an_address_already_kept_changes_nothing() {
    let mut pin = pin();
    assert!(
        !pin.give_address(address("https://hub.example:9898"))
            .unwrap()
    );
    assert_eq!(pin, self::pin());
    assert!(
        pin.give_address(address("https://hub-new.example:9898"))
            .unwrap()
    );
    assert!(
        !pin.give_address(address("https://hub-new.example:9898"))
            .unwrap()
    );
    assert!(
        pin.give_address(address("https://hub.example:9898"))
            .unwrap()
    );
    assert_eq!(pin, self::pin());
    assert!(!pin.to_text().contains("given-address"));
}

#[test]
fn a_given_address_that_cant_be_read_or_is_given_twice_is_refused() {
    let good = pin().to_text();
    assert_eq!(
        HubPin::parse(&format!("{good}given-address = ftp://hub.example\n")),
        Err(PinRefused::Unreadable {
            name: "given-address"
        })
    );
    assert_eq!(
        HubPin::parse(&format!(
            "{good}given-address = https://a.example\ngiven-address = https://b.example\n"
        )),
        Err(PinRefused::Repeated {
            name: "given-address"
        })
    );
}

/// A pin a given address would make too long to read again keeps what it
/// had, so a machine never writes a pin it can't read.
#[test]
fn an_address_that_would_make_the_pin_too_long_is_refused() {
    let mut text = pin().to_text();
    let mut n = 0;
    while text.len() + 14 <= MAX_PIN_BYTES {
        text.push_str(&format!("x{n:07} = 1\n"));
        n += 1;
    }
    let mut full = HubPin::parse(&text).unwrap();
    assert_eq!(
        full.give_address(address("https://hub-new.example:9898")),
        Err(PinRefused::TooLong)
    );
    assert_eq!(full.given_address, None);
    assert_eq!(full.to_text(), text);
}

/// A given address that brings the pin to exactly [`MAX_PIN_BYTES`] fits.
#[test]
fn an_address_that_makes_the_pin_exactly_the_most_bytes_is_kept() {
    let given = address("https://hub-new.example:9898");
    let mut with_given = pin();
    with_given.give_address(given.clone()).unwrap();
    let given_bytes = with_given.to_text().len() - pin().to_text().len();
    let mut text = pin().to_text();
    let mut n = 0;
    while MAX_PIN_BYTES - given_bytes - text.len() > 40 {
        text.push_str(&format!("x{n:07} = 1\n"));
        n += 1;
    }
    let rest = MAX_PIN_BYTES - given_bytes - text.len();
    text.push_str(&format!("y = {}\n", "1".repeat(rest - 5)));
    let mut full = HubPin::parse(&text).unwrap();
    assert_eq!(full.give_address(given), Ok(true));
    assert_eq!(full.to_text().len(), MAX_PIN_BYTES);
}

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

/// When a token paired the machine is kept in `hub-pin`, after the
/// addresses, and read back; a pin kept before it was says none (#1665).
#[test]
fn when_a_token_paired_is_written_after_the_addresses_and_read_back() {
    let mut pin = pin();
    pin.mark_paired(at("2027-01-15T08:00:00.25Z")).unwrap();
    assert_eq!(pin.paired_at, Some(at("2027-01-15T08:00:00.25Z")));
    let written = pin.to_text();
    assert!(
        written.ends_with(&text(&[
            "address = https://hub.example:9898",
            "paired-at = 2027-01-15T08:00:00.25Z",
        ])),
        "{written}"
    );
    assert_eq!(HubPin::parse(&written), Ok(pin.clone()));
    pin.give_address(address("https://hub-new.example:9898"))
        .unwrap();
    assert!(
        pin.to_text().ends_with(&text(&[
            "given-address = https://hub-new.example:9898",
            "paired-at = 2027-01-15T08:00:00.25Z",
        ])),
        "{}",
        pin.to_text()
    );
    assert_eq!(HubPin::parse(&pin.to_text()), Ok(pin));
    assert_eq!(
        HubPin::parse(&self::pin().to_text()).unwrap().paired_at,
        None
    );
}

#[test]
fn a_paired_at_that_cant_be_read_or_is_given_twice_is_refused() {
    let good = pin().to_text();
    assert_eq!(
        HubPin::parse(&format!("{good}paired-at = yesterday\n")),
        Err(PinRefused::Unreadable { name: "paired-at" })
    );
    assert_eq!(
        HubPin::parse(&format!(
            "{good}paired-at = 2027-01-15T08:00:00Z\npaired-at = 2027-01-15T09:00:00Z\n"
        )),
        Err(PinRefused::Repeated { name: "paired-at" })
    );
}

fn name(text: &str) -> Hostname {
    Hostname::parse(text).unwrap()
}

/// The name the hub registered the machine under is kept in `hub-pin`,
/// after when it paired, and read back; a pin kept before it was says none,
/// and another name replaces it (#2179).
#[test]
fn the_name_the_machine_paired_under_is_written_after_when_it_paired_and_read_back() {
    let mut pin = pin();
    assert_eq!(pin.paired_as(), None);
    pin.mark_paired(at("2027-01-15T08:00:00Z")).unwrap();
    assert_eq!(pin.pair_as(name("Nick's laptop")), Ok(true));
    assert_eq!(pin.paired_as(), Some(&name("Nick's laptop")));
    let written = pin.to_text();
    assert!(
        written.ends_with(&text(&[
            "paired-at = 2027-01-15T08:00:00Z",
            "paired-as = Nick's laptop",
        ])),
        "{written}"
    );
    assert_eq!(HubPin::parse(&written), Ok(pin.clone()));
    assert_eq!(pin.pair_as(name("Nick's laptop")), Ok(false));
    assert_eq!(pin.pair_as(name("e2e-laptop")), Ok(true));
    assert_eq!(
        HubPin::parse(&pin.to_text()).unwrap().paired_as(),
        Some(&name("e2e-laptop"))
    );
}

/// A name with `=` in it is read back whole, as only the first `=` of a
/// line ends its name.
#[test]
fn a_name_with_an_equals_sign_is_read_back_whole() {
    let mut pin = pin();
    pin.pair_as(name("a = b")).unwrap();
    assert_eq!(
        HubPin::parse(&pin.to_text()).unwrap().paired_as(),
        Some(&name("a = b"))
    );
}

#[test]
fn a_paired_as_given_twice_is_refused() {
    let good = pin().to_text();
    for twice in [
        "paired-as = a\npaired-as = b\n",
        "paired-as = a\npaired-as = a\u{200b}b\n",
        "paired-as = a\u{200b}b\npaired-as = a\n",
    ] {
        assert_eq!(
            HubPin::parse(&format!("{good}{twice}")),
            Err(PinRefused::Repeated { name: "paired-as" }),
            "{twice:?}"
        );
    }
}

/// A `paired-as` this build doesn't read as a hostname, as a later build's
/// rules may name one, reads as no name rather than costing the machine
/// its pin, is said, and is written back as it was until the machine
/// pairs under another (#2179).
#[test]
fn a_paired_as_this_build_cant_read_is_no_name() {
    let text = format!("{}paired-as = a\u{200b}b\n", pin().to_text());
    let mut read = HubPin::parse(&text).unwrap();
    assert_eq!(read.paired_as(), None);
    assert_eq!(read.paired_as_unread(), Some("a\u{200b}b"));
    assert_eq!(read.to_text(), text);
    assert_eq!(read.pair_as(name("laptop")), Ok(true));
    assert_eq!(read.paired_as_unread(), None);
    assert_eq!(
        read.to_text(),
        format!("{}paired-as = laptop\n", pin().to_text())
    );
}

/// A name that would make the pin too long to read again is refused, and
/// the pin kept as it was.
#[test]
fn a_name_that_would_make_the_pin_too_long_is_refused() {
    let mut text = pin().to_text();
    let mut n = 0;
    while text.len() + 14 <= MAX_PIN_BYTES {
        text.push_str(&format!("x{n:07} = 1\n"));
        n += 1;
    }
    let mut full = HubPin::parse(&text).unwrap();
    assert_eq!(full.pair_as(name("laptop")), Err(PinRefused::TooLong));
    assert_eq!(full.paired_as(), None);
    assert_eq!(full.to_text(), text);
}

/// A pin that when it paired would make too long to read again keeps what
/// it had, so a machine never writes a pin it can't read.
#[test]
fn when_it_paired_that_would_make_the_pin_too_long_is_refused() {
    let mut text = pin().to_text();
    let mut n = 0;
    while text.len() + 14 <= MAX_PIN_BYTES {
        text.push_str(&format!("x{n:07} = 1\n"));
        n += 1;
    }
    let mut full = HubPin::parse(&text).unwrap();
    assert_eq!(
        full.mark_paired(at("2027-01-15T08:00:00Z")),
        Err(PinRefused::TooLong)
    );
    assert_eq!(full.paired_at, None);
    assert_eq!(full.to_text(), text);
}

/// The pairing is fresh from when it paired for 15 minutes, not after,
/// and not at a time before it, as on a clock set back; a pin that
/// doesn't say when it paired is never fresh (#1665).
#[test]
fn a_pairing_is_fresh_for_15_minutes_from_when_it_paired() {
    let paired = at("2027-01-15T08:00:00Z");
    let mut pin = pin();
    assert!(!pin.fresh_at(paired));
    pin.mark_paired(paired).unwrap();
    assert!(pin.fresh_at(paired));
    assert!(pin.fresh_at(at("2027-01-15T08:14:59.999999999Z")));
    assert!(!pin.fresh_at(at("2027-01-15T08:15:00Z")));
    assert!(!pin.fresh_at(at("2027-01-15T07:59:59.999999999Z")));
    assert_eq!(FRESH_PAIRING, SignedDuration::from_mins(15));
}

/// When it paired that brings the pin to exactly [`MAX_PIN_BYTES`] fits.
#[test]
fn when_it_paired_that_makes_the_pin_exactly_the_most_bytes_is_kept() {
    let paired = at("2027-01-15T08:00:00Z");
    let mut with_paired = pin();
    with_paired.mark_paired(paired).unwrap();
    let paired_bytes = with_paired.to_text().len() - pin().to_text().len();
    let mut text = pin().to_text();
    let mut n = 0;
    while MAX_PIN_BYTES - paired_bytes - text.len() > 40 {
        text.push_str(&format!("x{n:07} = 1\n"));
        n += 1;
    }
    let rest = MAX_PIN_BYTES - paired_bytes - text.len();
    text.push_str(&format!("y = {}\n", "1".repeat(rest - 5)));
    let mut full = HubPin::parse(&text).unwrap();
    assert_eq!(full.mark_paired(paired), Ok(()));
    assert_eq!(full.paired_at, Some(paired));
    assert_eq!(full.to_text().len(), MAX_PIN_BYTES);
}

const NEW_HUB: &str = "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025";

/// Recovery `number`, handing over to keys of its own.
fn recovery(number: u32) -> Followed {
    Followed {
        number,
        hub_key: key(NEW_HUB),
        recovery_key: key(HUB),
        from: key(RECOVERY),
    }
}

/// Following a recovery takes its keys and number, and starts the
/// generation floor again, so a floor a leaked key raised is gone; the
/// addresses, when it paired and the names this build doesn't know stay
/// (decision 120, "Rotation, recovery and the handover chain").
#[test]
fn following_a_recovery_takes_its_keys_and_number_and_starts_the_floor_again() {
    let mut pin = HubPin::parse(&format!("{}x-later = kept\n", pin().to_text())).unwrap();
    pin.generation = u64::MAX;
    pin.give_address(address("https://hub-new.example:9898"))
        .unwrap();
    pin.mark_paired(at("2027-01-15T08:00:00Z")).unwrap();
    let before = pin.clone();
    assert_eq!(pin.follow(recovery(4)), Ok(()));
    assert_eq!(
        pin,
        HubPin {
            hub_key: key(NEW_HUB),
            recovery_key: key(HUB),
            recovery_number: 4,
            generation: 1,
            followed_from: Some((key(RECOVERY), key(HUB), 4)),
            ..before
        }
    );
    assert!(
        pin.to_text().ends_with("x-later = kept\n"),
        "{}",
        pin.to_text()
    );
}

/// The text of a pin with `room` bytes left before [`MAX_PIN_BYTES`].
fn pin_text_with_room(room: usize) -> String {
    let mut text = pin().to_text();
    let mut n = 0;
    while MAX_PIN_BYTES - room - text.len() > 40 {
        text.push_str(&format!("x{n:07} = 1\n"));
        n += 1;
    }
    let rest = MAX_PIN_BYTES - room - text.len();
    text.push_str(&format!("y = {}\n", "1".repeat(rest - 5)));
    text
}

/// How many bytes following recovery `number` adds to [`pin`]'s text.
fn grows_by(number: u32) -> usize {
    let mut followed = pin();
    followed.follow(recovery(number)).unwrap();
    followed.to_text().len() - pin().to_text().len()
}

/// A recovery whose number would write the pin past the most bytes is
/// refused, and the pin kept as it was.
#[test]
fn a_recovery_that_would_make_the_pin_too_long_is_refused() {
    let text = pin_text_with_room(grows_by(u32::MAX) - 1);
    let mut full = HubPin::parse(&text).unwrap();
    assert_eq!(full.follow(recovery(u32::MAX)), Err(PinRefused::TooLong));
    assert_eq!(full.to_text(), text);
}

/// A recovery that brings the pin to exactly [`MAX_PIN_BYTES`] fits.
#[test]
fn a_recovery_that_makes_the_pin_exactly_the_most_bytes_is_followed() {
    let mut full = HubPin::parse(&pin_text_with_room(grows_by(u32::MAX))).unwrap();
    assert_eq!(full.follow(recovery(u32::MAX)), Ok(()));
    assert_eq!(full.recovery_number, u32::MAX);
    assert_eq!(full.to_text().len(), MAX_PIN_BYTES);
}

fn fingerprint(byte: u8) -> Fingerprint {
    Fingerprint::from_digest([byte; 32])
}

/// Decision 186: a new TLS key proved at the token's address is pinned
/// there alone; the address the person gave keeps the key it had, written
/// as `given-tls`, and both read back.
#[test]
fn a_new_tls_key_at_the_tokens_address_is_pinned_there_alone() {
    let token = address("https://hub.example:9898");
    let given = address("https://hub-new.example:9898");
    let mut pin = pin();
    pin.give_address(given.clone()).unwrap();
    assert_eq!(pin.repin(&token, fingerprint(0x6b)), Ok(true));
    assert_eq!(pin.tls_at(&token), TokenTls::Pinned(fingerprint(0x6b)));
    assert_eq!(pin.tls_at(&given), TokenTls::Pinned(fingerprint(0x5a)));
    assert_eq!(pin.tls, TokenTls::Pinned(fingerprint(0x6b)));
    let written = pin.to_text();
    assert!(
        written.contains(&format!("given-tls = {}\n", fingerprint(0x5a).full_hex())),
        "{written}"
    );
    assert_eq!(HubPin::parse(&written), Ok(pin));
}

/// Decision 186: a new TLS key proved at the address the person gave is
/// pinned there alone, and the token's address keeps its key.
#[test]
fn a_new_tls_key_at_the_given_address_is_pinned_there_alone() {
    let token = address("https://hub.example:9898");
    let given = address("https://hub-new.example:9898");
    let mut pin = pin();
    pin.give_address(given.clone()).unwrap();
    assert_eq!(pin.repin(&given, fingerprint(0x6b)), Ok(true));
    assert_eq!(pin.tls_at(&given), TokenTls::Pinned(fingerprint(0x6b)));
    assert_eq!(pin.tls_at(&token), TokenTls::Pinned(fingerprint(0x5a)));
    assert_eq!(HubPin::parse(&pin.to_text()), Ok(pin.clone()));
    // Pinning the token's address to the same key leaves no `given-tls`.
    assert_eq!(pin.repin(&token, fingerprint(0x6b)), Ok(true));
    assert_eq!(pin.tls_at(&given), TokenTls::Pinned(fingerprint(0x6b)));
    assert!(!pin.to_text().contains("given-tls"), "{}", pin.to_text());
}

/// With no given address, every address but the token's has the pin's
/// TLS, and pinning the key already pinned changes nothing.
#[test]
fn pinning_the_key_already_pinned_changes_nothing() {
    let token = address("https://hub.example:9898");
    let mut pin = pin();
    assert_eq!(pin.repin(&token, fingerprint(0x5a)), Ok(false));
    assert_eq!(pin, self::pin());
    assert_eq!(
        pin.tls_at(&address("https://other.example")),
        TokenTls::Pinned(fingerprint(0x5a))
    );
}

/// With no given address, a new key at the token's address becomes the
/// pin's `tls` alone: no `given-tls` is written for an address the pin
/// doesn't hold.
#[test]
fn a_new_tls_key_with_no_given_address_writes_no_given_tls() {
    let mut pin = pin();
    assert_eq!(
        pin.repin(&address("https://hub.example:9898"), fingerprint(0x6b)),
        Ok(true)
    );
    assert_eq!(pin.tls, TokenTls::Pinned(fingerprint(0x6b)));
    assert!(!pin.to_text().contains("given-tls"), "{}", pin.to_text());
}

/// Decision 186: nothing follows a hub to an address the pin doesn't hold,
/// and an address behind a CA certificate is never pinned.
#[test]
fn no_new_address_and_no_ca_address_is_pinned() {
    let mut pin = pin();
    assert_eq!(
        pin.repin(&address("https://elsewhere.example"), fingerprint(0x6b)),
        Ok(false)
    );
    assert_eq!(pin, self::pin());
    let mut behind_a_proxy = self::pin();
    behind_a_proxy.tls = TokenTls::Ca;
    let before = behind_a_proxy.clone();
    assert_eq!(
        behind_a_proxy.repin(&address("https://hub.example:9898"), fingerprint(0x6b)),
        Ok(false)
    );
    assert_eq!(behind_a_proxy, before);
}

/// A newly given address starts at the pin's TLS, not at the key the
/// address it replaces was pinned to.
#[test]
fn a_newly_given_address_starts_at_the_pins_tls() {
    let given = address("https://hub-new.example:9898");
    let newer = address("https://hub-newer.example:9898");
    let mut pin = pin();
    pin.give_address(given.clone()).unwrap();
    pin.repin(&given, fingerprint(0x6b)).unwrap();
    assert!(pin.give_address(newer.clone()).unwrap());
    assert_eq!(pin.tls_at(&newer), TokenTls::Pinned(fingerprint(0x5a)));
    assert!(!pin.to_text().contains("given-tls"), "{}", pin.to_text());
}

#[test]
fn a_given_tls_that_cant_be_read_or_is_given_twice_is_refused() {
    let good = pin().to_text();
    assert_eq!(
        HubPin::parse(&format!("{good}given-tls = ca\n")),
        Err(PinRefused::Unreadable { name: "given-tls" })
    );
    let hex = fingerprint(1).full_hex();
    assert_eq!(
        HubPin::parse(&format!("{good}given-tls = {hex}\ngiven-tls = {hex}\n")),
        Err(PinRefused::Repeated { name: "given-tls" })
    );
}

/// A `given-tls` with no `given-address`, or whose `given-address` is the
/// token's own, would pin a key at no address or overrule `tls` at the
/// token's, and no build writes either: it is refused (decision 186).
#[test]
fn a_given_tls_with_no_given_address_of_its_own_is_refused() {
    let good = pin().to_text();
    let hex = fingerprint(0x6b).full_hex();
    let refused = Err(PinRefused::Contradicts { name: "given-tls" });
    assert_eq!(
        HubPin::parse(&format!("{good}given-tls = {hex}\n")),
        refused
    );
    assert_eq!(
        HubPin::parse(&format!(
            "{good}given-address = https://hub.example:9898\ngiven-tls = {hex}\n"
        )),
        refused
    );
    let given = format!("{good}given-address = https://hub-new.example:9898\n");
    assert!(HubPin::parse(&format!("{given}given-tls = {hex}\n")).is_ok());
    assert!(HubPin::parse(&format!("{good}given-address = https://hub.example:9898\n")).is_ok());
}

/// A pin read with the token's own address as its given address holds the
/// token's alone: a new key there is its `tls`, kept at that address, and
/// the pin it writes reads back.
#[test]
fn a_new_tls_key_with_the_tokens_address_given_is_pinned_at_it() {
    let token = address("https://hub.example:9898");
    let text = format!("{}given-address = {}\n", pin().to_text(), token.as_str());
    let mut pin = HubPin::parse(&text).unwrap();
    assert_eq!(pin.repin(&token, fingerprint(0x6b)), Ok(true));
    assert_eq!(pin.tls_at(&token), TokenTls::Pinned(fingerprint(0x6b)));
    assert!(!pin.to_text().contains("given-tls"), "{}", pin.to_text());
    assert_eq!(HubPin::parse(&pin.to_text()), Ok(pin));
}

/// A new key that would write the pin past the most bytes is refused, and
/// the pin kept as it was.
#[test]
fn a_new_tls_key_that_would_make_the_pin_too_long_is_refused() {
    let given = address("https://hub-new.example:9898");
    let mut with_given = pin();
    with_given.give_address(given.clone()).unwrap();
    let mut grown = with_given.clone();
    grown
        .repin(&address("https://hub.example:9898"), fingerprint(0x6b))
        .unwrap();
    let grows = grown.to_text().len() - with_given.to_text().len();
    let mut text = with_given.to_text();
    let mut n = 0;
    while MAX_PIN_BYTES - (grows - 1) - text.len() > 40 {
        text.push_str(&format!("x{n:07} = 1\n"));
        n += 1;
    }
    let rest = MAX_PIN_BYTES - (grows - 1) - text.len();
    text.push_str(&format!("y = {}\n", "1".repeat(rest - 5)));
    let mut full = HubPin::parse(&text).unwrap();
    assert_eq!(
        full.repin(&address("https://hub.example:9898"), fingerprint(0x6b)),
        Err(PinRefused::TooLong)
    );
    assert_eq!(full.to_text(), text);
}

/// A pin behind a CA certificate checks every address against the CA,
/// whatever key its text pins at the given address.
#[test]
fn a_pin_behind_a_ca_certificate_checks_every_address_against_the_ca() {
    let mut pin = pin();
    pin.tls = TokenTls::Ca;
    let text = format!(
        "{}given-address = https://hub-new.example:9898\ngiven-tls = {}\n",
        pin.to_text(),
        fingerprint(0x6b).full_hex()
    );
    let read = HubPin::parse(&text).unwrap();
    assert_eq!(
        read.tls_at(&address("https://hub-new.example:9898")),
        TokenTls::Ca
    );
}

/// A recovery numbered `number` from `old` to `new`, as a hub's list
/// carries it; the pin checks no signature.
fn handed(number: u32, old: &str, new: &str) -> Recovery {
    Recovery {
        number,
        made_at: crate::fleet::EpochSeconds::from_seconds(1_800_000_000),
        old_recovery_key: key(old),
        new_recovery_key: key(new),
        new_hub_key: key(NEW_HUB),
        handover_signature: crate::fleet::Signature::from_bytes([0; 64]).unwrap(),
        rotation_signature: crate::fleet::Signature::from_bytes([0; 64]).unwrap(),
    }
}

/// The key a machine followed from is kept with the key it led to, read
/// back, and kept as the pin moves on (decision 212).
#[test]
fn the_key_followed_from_is_kept_with_the_key_it_led_to() {
    let mut pin = pin();
    assert_eq!(pin.followed_from(), None);
    pin.follow(recovery(4)).unwrap();
    assert_eq!(pin.followed_from(), Some(key(RECOVERY)));
    let text = pin.to_text();
    assert!(
        text.contains(&format!("followed-from = {RECOVERY} {HUB} 4\n")),
        "{text}"
    );
    assert_eq!(HubPin::parse(&text), Ok(pin.clone()));
    // Following on binds it to the next key.
    pin.follow(Followed {
        number: 5,
        hub_key: key(NEW_HUB),
        recovery_key: key(CERT),
        from: key(HUB),
    })
    .unwrap();
    assert_eq!(pin.followed_from(), Some(key(HUB)));
}

/// A `followed-from` an older build wrote back after it followed on leads
/// to another key than the pinned one: it is ignored, so the newer build
/// takes no recovery of its own hub for a fork.
#[test]
fn a_key_followed_from_that_led_to_another_key_is_ignored() {
    let stale = format!("{}followed-from = {CERT} {NEW_HUB} 2\n", pin().to_text());
    let kept = HubPin::parse(&stale).unwrap();
    assert_eq!(kept.followed_from(), None);
    assert_eq!(kept.to_text(), stale);
    assert_eq!(
        HubPin::parse(&format!("{stale}followed-from = {CERT} {HUB} 2\n")),
        Err(PinRefused::Repeated {
            name: "followed-from"
        })
    );
    assert_eq!(
        HubPin::parse(&format!("{}followed-from = {CERT}\n", pin().to_text())),
        Err(PinRefused::Unreadable {
            name: "followed-from"
        })
    );
}

/// A machine paired with a token after a recovery learns the key it
/// followed from out of the list of the hub that proved its key: the key
/// that signed the last recovery handing over to the pinned one.
#[test]
fn the_key_followed_from_is_learned_from_the_hubs_own_list() {
    let mut pin = pin();
    // No recovery hands over to the pinned key: nothing is learned.
    assert_eq!(
        pin.learn_followed_from(&[handed(1, CERT, NEW_HUB)]),
        Ok(false)
    );
    assert_eq!(pin.followed_from(), None);
    let list = [
        handed(1, HUB, CERT),
        handed(2, CERT, RECOVERY),
        handed(3, RECOVERY, NEW_HUB),
    ];
    assert_eq!(pin.learn_followed_from(&list), Ok(true));
    assert_eq!(pin.followed_from(), Some(key(CERT)));
    assert_eq!(pin.followed_number(), Some(2));
    // Once kept, a list says nothing new.
    let other = [handed(2, HUB, RECOVERY)];
    assert_eq!(pin.learn_followed_from(&other), Ok(false));
    assert_eq!(pin.followed_from(), Some(key(CERT)));
}

/// The first forked recovery is kept whole with when it was seen, read
/// back, kept as the pin follows on, and let go of only on request.
#[test]
fn the_first_forked_recovery_is_kept_until_it_ends() {
    let mut pin = pin();
    assert_eq!(pin.fork(), None);
    let fork = handed(7, RECOVERY, CERT);
    let seen = at("2027-01-15T08:00:00Z");
    assert_eq!(pin.keep_fork(fork.clone(), seen), Ok(true));
    let kept = KeptFork {
        recovery: fork.clone(),
        seen_at: seen,
    };
    assert_eq!(pin.fork(), Some(&kept));
    let text = pin.to_text();
    assert!(
        text.contains("\nfork = 7 1800000000 ") && text.ends_with(", 2027-01-15T08:00:00Z\n"),
        "{text}"
    );
    assert_eq!(HubPin::parse(&text), Ok(pin.clone()));
    // A second fork changes nothing.
    let later = at("2027-01-16T08:00:00Z");
    assert_eq!(
        pin.keep_fork(handed(8, RECOVERY, NEW_HUB), later),
        Ok(false)
    );
    assert_eq!(pin.fork(), Some(&kept));
    // Following a recovery keeps it.
    pin.follow(recovery(4)).unwrap();
    assert_eq!(pin.fork(), Some(&kept));
    assert!(pin.end_fork());
    assert_eq!(pin.fork(), None);
    assert!(!pin.end_fork());
    assert!(!pin.to_text().contains("fork ="), "{}", pin.to_text());
}

/// A fork line that isn't a recovery and a time, or is given twice, is
/// refused by its name.
#[test]
fn a_fork_that_cant_be_read_or_is_given_twice_is_refused() {
    let mut forked = pin();
    forked
        .keep_fork(handed(7, RECOVERY, CERT), at("2027-01-15T08:00:00Z"))
        .unwrap();
    let line = forked
        .to_text()
        .lines()
        .find(|line| line.starts_with("fork = "))
        .unwrap()
        .to_owned();
    let unreadable = Err(PinRefused::Unreadable { name: "fork" });
    for value in [
        line.replace(", 2027-01-15T08:00:00Z", ""),
        line.replace(", 2027-01-15T08:00:00Z", ", yesterday"),
        line.replace("fork = 7 ", "fork = seven "),
    ] {
        assert_eq!(
            HubPin::parse(&format!("{}{value}\n", pin().to_text())),
            unreadable,
            "{value}"
        );
    }
    assert_eq!(
        HubPin::parse(&format!("{}{line}\n", forked.to_text())),
        Err(PinRefused::Repeated { name: "fork" })
    );
}

/// A fork that would write the pin past the most bytes is refused, and the
/// pin kept as it was.
#[test]
fn a_fork_that_would_make_the_pin_too_long_is_refused() {
    let text = pin_text_with_room(10);
    let mut full = HubPin::parse(&text).unwrap();
    assert_eq!(
        full.keep_fork(handed(7, RECOVERY, CERT), at("2027-01-15T08:00:00Z")),
        Err(PinRefused::TooLong)
    );
    assert_eq!(full.to_text(), text);
    assert_eq!(
        full.learn_followed_from(&[handed(1, HUB, RECOVERY)]),
        Err(PinRefused::TooLong)
    );
    assert_eq!(full.to_text(), text);
}

/// Recovery `number` from `old` to `new`, handing the hub to `hub`.
fn handed_to(number: u32, old: &str, new: &str, hub: &str) -> Recovery {
    Recovery {
        new_hub_key: key(hub),
        ..handed(number, old, new)
    }
}

/// A pin that followed recovery 4 from `RECOVERY` to `HUB`'s key.
fn followed_four() -> HubPin {
    let mut pin = pin();
    pin.follow(recovery(4)).unwrap();
    pin
}

/// The number of the recovery the machine followed from is kept with the
/// key, so a fork is told under it, not under the pin's own number.
#[test]
fn the_number_of_the_recovery_followed_is_kept_with_its_key() {
    let pin = followed_four();
    assert_eq!(pin.followed_number(), Some(4));
    let mut stale = pin.clone();
    stale.recovery_key = key(CERT);
    assert_eq!(stale.followed_number(), None);
    for value in [
        format!("{RECOVERY} {HUB}"),
        format!("{RECOVERY} {HUB} four"),
        format!("{RECOVERY} {HUB} 4 5"),
    ] {
        assert_eq!(
            HubPin::parse(&format!(
                "{}followed-from = {value}\n",
                self::pin().to_text()
            )),
            Err(PinRefused::Unreadable {
                name: "followed-from"
            }),
            "{value}"
        );
    }
}

/// A fork is a recovery from the key followed from to another key, but for
/// the one a token ended; a pin that followed from nothing finds none.
#[test]
fn a_fork_is_found_but_for_the_one_a_token_ended() {
    let other = handed(7, RECOVERY, CERT);
    let yes = |_: &PublicKey, _: &SignedBytes, _: &Signature| true;
    let no = |_: &PublicKey, _: &SignedBytes, _: &Signature| false;
    assert_eq!(pin().fork_in(std::slice::from_ref(&other), yes), None);
    let mut pin = followed_four();
    assert_eq!(
        pin.fork_in(std::slice::from_ref(&other), yes),
        Some(other.clone())
    );
    assert_eq!(pin.fork_in(std::slice::from_ref(&other), no), None);
    pin.keep_fork(other.clone(), at("2027-01-15T08:00:00Z"))
        .unwrap();
    assert!(pin.end_fork());
    assert_eq!(pin.fork_in(std::slice::from_ref(&other), yes), None);
    // Another recovery from that key is still a fork.
    let third = handed(8, RECOVERY, NEW_HUB);
    assert_eq!(pin.fork_in(&[other, third.clone()], yes), Some(third));
}

/// Two hubs the machine followed neither of are kept as the fork and the
/// recovery beside it, read back; a token from either pairs it again.
#[test]
fn two_hubs_followed_neither_of_are_kept_and_either_pairs_it_again() {
    let mut pin = pin();
    let fork = handed_to(9, RECOVERY, CERT, CERT);
    let beside = handed_to(3, RECOVERY, NEW_HUB, NEW_HUB);
    assert!(!pin.pairs_with(&key(CERT)));
    assert_eq!(
        pin.keep_fork_beside(
            fork.clone(),
            Some(beside.clone()),
            at("2027-01-15T08:00:00Z")
        ),
        Ok(true)
    );
    assert_eq!(pin.fork_beside(), Some(&beside));
    let text = pin.to_text();
    assert!(text.contains("\nfork-beside = 3 "), "{text}");
    assert_eq!(HubPin::parse(&text), Ok(pin.clone()));
    assert!(pin.pairs_with(&key(HUB)));
    assert!(pin.pairs_with(&key(CERT)));
    assert!(pin.pairs_with(&key(NEW_HUB)));
    assert!(!pin.pairs_with(&key(RECOVERY)));
    // A fork-beside alone, or one that can't be read, is refused.
    let line = text
        .lines()
        .find(|line| line.starts_with("fork-beside = "))
        .unwrap();
    assert_eq!(
        HubPin::parse(&format!("{}{line}\n", self::pin().to_text())),
        Err(PinRefused::Contradicts {
            name: "fork-beside"
        })
    );
    assert_eq!(
        HubPin::parse(&format!("{text}fork-beside = 3\n").replacen(line, "", 1)),
        Err(PinRefused::Unreadable {
            name: "fork-beside"
        })
    );
    assert_eq!(
        HubPin::parse(&format!("{text}{line}\n")),
        Err(PinRefused::Repeated {
            name: "fork-beside"
        })
    );
}

/// Once the machine follows one of two hubs it followed neither of, the
/// fork it keeps is the other's, whichever it kept first.
#[test]
fn following_one_of_two_hubs_keeps_the_other_as_the_fork() {
    let first = handed_to(9, RECOVERY, CERT, CERT);
    let second = handed_to(3, RECOVERY, NEW_HUB, NEW_HUB);
    let seen = at("2027-01-15T08:00:00Z");
    let kept = |recovery: &Recovery| KeptFork {
        recovery: recovery.clone(),
        seen_at: seen,
    };
    // It follows the hub whose recovery the fork kept.
    let mut pin = pin();
    pin.keep_fork_beside(first.clone(), Some(second.clone()), seen)
        .unwrap();
    pin.settle_fork(std::slice::from_ref(&first));
    assert_eq!(pin.fork(), Some(&kept(&second)));
    assert_eq!(pin.fork_beside(), None);
    // It follows the other.
    let mut pin = self::pin();
    pin.keep_fork_beside(first.clone(), Some(second.clone()), seen)
        .unwrap();
    pin.settle_fork(std::slice::from_ref(&second));
    assert_eq!(pin.fork(), Some(&kept(&first)));
    assert_eq!(pin.fork_beside(), None);
    // A fork with nothing beside it stays as it is.
    let mut pin = self::pin();
    pin.keep_fork(first.clone(), seen).unwrap();
    pin.settle_fork(std::slice::from_ref(&first));
    assert_eq!(pin.fork(), Some(&kept(&first)));
}

/// A token from the pinned hub ends the fork and remembers the other
/// hub's recovery, read back, never raised again.
#[test]
fn a_fork_a_token_ended_is_remembered() {
    let mut pin = followed_four();
    let other = handed_to(9, RECOVERY, CERT, CERT);
    pin.keep_fork_beside(
        other.clone(),
        Some(handed(3, RECOVERY, NEW_HUB)),
        at("2027-01-15T08:00:00Z"),
    )
    .unwrap();
    assert!(pin.end_fork());
    assert_eq!(pin.fork_beside(), None);
    assert!(!pin.pairs_with(&key(CERT)));
    let text = pin.to_text();
    assert!(
        text.contains(&format!("\nfork-ended = {RECOVERY} {CERT}\n")),
        "{text}"
    );
    assert_eq!(HubPin::parse(&text), Ok(pin.clone()));
    assert!(!pin.end_fork());
    for value in [RECOVERY.to_owned(), format!("{RECOVERY} nope")] {
        assert_eq!(
            HubPin::parse(&format!("{}fork-ended = {value}\n", self::pin().to_text())),
            Err(PinRefused::Unreadable { name: "fork-ended" }),
            "{value}"
        );
    }
    assert_eq!(
        HubPin::parse(&format!("{text}fork-ended = {RECOVERY} {CERT}\n")),
        Err(PinRefused::Repeated { name: "fork-ended" })
    );
}

/// A token from the other hub of a fork makes a new pin that remembers the
/// hub the person stops: the one the machine followed, or the one beside
/// the fork; a token from the hub beside it stops the fork's.
#[test]
fn a_new_pin_from_the_other_hub_remembers_the_one_stopped() {
    let seen = at("2027-01-15T08:00:00Z");
    let fork = handed_to(9, RECOVERY, CERT, CERT);
    let beside = handed_to(3, RECOVERY, NEW_HUB, NEW_HUB);
    let new_pin = |hub: &str| {
        HubPin::new(
            key(hub),
            TokenTls::Ca,
            key(CERT),
            HubAddress::parse("https://hub.example:9898").unwrap(),
        )
    };
    let ended = |pin: &HubPin| {
        pin.to_text()
            .lines()
            .find_map(|line| line.strip_prefix("fork-ended = ").map(str::to_owned))
    };
    // Case A: it followed recovery 4 to HUB's key; the fork's hub is kept.
    let mut followed = followed_four();
    followed.keep_fork(fork.clone(), seen).unwrap();
    let mut moved = new_pin(CERT);
    moved.moved_from(&followed);
    assert_eq!(ended(&moved), Some(format!("{RECOVERY} {HUB}")));
    // Case B: it followed neither; the fork's hub is kept, or the other.
    let mut neither = pin();
    neither
        .keep_fork_beside(fork.clone(), Some(beside.clone()), seen)
        .unwrap();
    let mut moved = new_pin(CERT);
    moved.moved_from(&neither);
    assert_eq!(ended(&moved), Some(format!("{RECOVERY} {NEW_HUB}")));
    let mut moved = new_pin(NEW_HUB);
    moved.moved_from(&neither);
    assert_eq!(ended(&moved), Some(format!("{RECOVERY} {CERT}")));
    // A pin with no fork leaves nothing to remember.
    let mut moved = new_pin(CERT);
    moved.moved_from(&pin());
    assert_eq!(ended(&moved), None);
}

/// A new pin made for the fork's hub remembers the branch the machine
/// followed when it kept the fork, read back with the fork, not the one it
/// followed on to since: a fork the person ended isn't raised again.
#[test]
fn a_new_pin_remembers_the_branch_followed_when_the_fork_was_kept() {
    let seen = at("2027-01-15T08:00:00Z");
    let yes = |_: &PublicKey, _: &SignedBytes, _: &Signature| true;
    // P is RECOVERY, A is HUB, B is CERT and A2 is NEW_HUB.
    let fork = handed_to(9, RECOVERY, CERT, CERT);
    let followed_a = handed(4, RECOVERY, HUB);
    let recovered_again = Followed {
        number: 5,
        hub_key: key(NEW_HUB),
        recovery_key: key(NEW_HUB),
        from: key(HUB),
    };
    let moved_to_b = |before: &HubPin| {
        let mut moved = HubPin::new(
            key(CERT),
            TokenTls::Ca,
            key(CERT),
            HubAddress::parse("https://hub.example:9898").unwrap(),
        );
        moved.moved_from(before);
        moved
            .learn_followed_from(std::slice::from_ref(&fork))
            .unwrap();
        moved
    };
    let ended = Some((key(RECOVERY), key(HUB)));
    // It followed P→A when it kept the fork P→B.
    let mut followed = followed_four();
    followed.keep_fork(fork.clone(), seen).unwrap();
    assert_eq!(HubPin::parse(&followed.to_text()), Ok(followed.clone()));
    followed.follow(recovered_again).unwrap();
    let moved = moved_to_b(&followed);
    assert_eq!(moved.fork_ended, ended);
    assert_eq!(moved.fork_in(std::slice::from_ref(&followed_a), yes), None);
    // It followed neither, then P→A, the recovery beside the fork.
    let mut neither = pin();
    neither
        .keep_fork_beside(fork.clone(), Some(followed_a.clone()), seen)
        .unwrap();
    neither.follow(recovery(4)).unwrap();
    neither.settle_fork(std::slice::from_ref(&followed_a));
    neither.follow(recovered_again).unwrap();
    assert_eq!(moved_to_b(&neither).fork_ended, ended);
    // It followed neither, then P→A, the fork's recovery.
    let mut neither = pin();
    neither
        .keep_fork_beside(followed_a.clone(), Some(fork.clone()), seen)
        .unwrap();
    neither.follow(recovery(4)).unwrap();
    neither.settle_fork(std::slice::from_ref(&followed_a));
    assert_eq!(HubPin::parse(&neither.to_text()), Ok(neither.clone()));
    neither.follow(recovered_again).unwrap();
    assert_eq!(moved_to_b(&neither).fork_ended, ended);
}

/// The two hubs of a fork, as everything that tells the person names them:
/// the hub followed, or the one beside the fork when it follows neither,
/// then the fork's, and when the machine first saw them (decision 212).
#[test]
fn a_forked_recovery_names_the_hub_followed_or_the_one_beside_it_then_the_forks() {
    let seen = at("2027-01-15T08:00:00Z");
    let fork = handed_to(7, RECOVERY, CERT, CERT);
    let hubs = |hub: &str, number, other: &str, other_number, follows_neither| ForkedHubs {
        hub: key(hub),
        number,
        other: key(other),
        other_number,
        seen_at: seen,
        follows_neither,
    };
    assert_eq!(pin().forked_hubs(), None);
    // It follows recovery 4 to NEW_HUB's key.
    let mut followed = followed_four();
    followed.keep_fork(fork.clone(), seen).unwrap();
    assert_eq!(
        followed.forked_hubs(),
        Some(hubs(NEW_HUB, 4, CERT, 7, false))
    );
    // A later recovery of the hub it follows: its number.
    let mut later = followed.clone();
    later
        .follow(Followed {
            number: 5,
            hub_key: key(HUB),
            recovery_key: key(CERT),
            from: key(HUB),
        })
        .unwrap();
    assert_eq!(later.forked_hubs(), Some(hubs(HUB, 5, CERT, 7, false)));
    // A followed-from bound to another key: the pin's own number.
    let mut stale = followed;
    stale.recovery_key = key(CERT);
    stale.recovery_number = 6;
    assert_eq!(stale.forked_hubs(), Some(hubs(NEW_HUB, 6, CERT, 7, false)));
    // It follows neither: the hub beside the fork comes first.
    let beside = handed_to(3, RECOVERY, NEW_HUB, NEW_HUB);
    let other = handed_to(9, RECOVERY, CERT, CERT);
    let mut neither = pin();
    neither
        .keep_fork_beside(other.clone(), Some(beside), seen)
        .unwrap();
    assert_eq!(neither.forked_hubs(), Some(hubs(NEW_HUB, 3, CERT, 9, true)));
    // It then follows the fork's hub: the other is the one beside it.
    neither
        .follow(Followed {
            number: 9,
            hub_key: key(CERT),
            recovery_key: key(CERT),
            from: key(RECOVERY),
        })
        .unwrap();
    neither.settle_fork(std::slice::from_ref(&other));
    assert_eq!(
        neither.forked_hubs(),
        Some(hubs(CERT, 9, NEW_HUB, 3, false))
    );
}

/// A machine paired with a token after a recovery pins recovery number 0
/// and learns the number it followed from its hub's list: a fork names
/// that number, never the 0 (decisions 137 and 212).
#[test]
fn a_forked_recovery_after_a_token_names_the_number_followed() {
    let mut pin = pin();
    assert_eq!(pin.recovery_number, 0);
    assert!(
        pin.learn_followed_from(&[handed(3, CERT, RECOVERY)])
            .unwrap()
    );
    pin.keep_fork(
        handed_to(7, CERT, NEW_HUB, NEW_HUB),
        at("2027-01-15T08:00:00Z"),
    )
    .unwrap();
    let hubs = pin.forked_hubs().unwrap();
    assert_eq!(
        (hubs.hub, hubs.number, hubs.other, hubs.other_number),
        (key(HUB), 3, key(NEW_HUB), 7)
    );
}

/// A fork kept after following recovery 4 to `HUB`'s recovery key: the
/// fork hands over to `CERT`'s.
fn forked_four(seen: Timestamp) -> HubPin {
    let mut pin = followed_four();
    pin.keep_fork(handed_to(9, RECOVERY, CERT, CERT), seen)
        .unwrap();
    pin
}

/// A fork's identity is the two recovery keys it handed over to, in
/// ascending order, then when it was first seen: the one beside it, the
/// branch followed, or the fork's own key twice for a `fork` line kept with
/// neither (decision 212).
#[test]
fn a_forks_identity_is_its_two_recovery_keys_in_order_and_when_it_was_seen() {
    let seen = at("2027-01-15T08:00:00Z");
    let id = |low: &str, high: &str| ForkId {
        keys: (key(low), key(high)),
        seen_at: seen,
    };
    assert_eq!(pin().fork_id(), None);
    // The branch followed: to HUB, beside the fork's CERT.
    assert_eq!(forked_four(seen).fork_id(), Some(id(CERT, HUB)));
    // The same, the fork's key the higher of the two.
    let mut higher = followed_four();
    higher
        .keep_fork(handed_to(9, RECOVERY, NEW_HUB, CERT), seen)
        .unwrap();
    assert_eq!(higher.fork_id(), Some(id(HUB, NEW_HUB)));
    // The recovery beside the fork, when it follows neither.
    let mut neither = pin();
    neither
        .keep_fork_beside(
            handed_to(9, RECOVERY, CERT, CERT),
            Some(handed_to(3, RECOVERY, NEW_HUB, NEW_HUB)),
            seen,
        )
        .unwrap();
    assert_eq!(neither.fork_id(), Some(id(CERT, NEW_HUB)));
    // Neither kept: a `fork` line written by hand.
    let mut alone = pin();
    alone
        .keep_fork(handed_to(9, RECOVERY, CERT, CERT), seen)
        .unwrap();
    assert_eq!(alone.fork_id(), Some(id(CERT, CERT)));
    // Another instant is another fork.
    assert_ne!(
        forked_four(at("2027-01-15T08:00:01Z")).fork_id(),
        Some(id(CERT, HUB))
    );
}

/// Settling which of two hubs the machine follows keeps the fork's
/// identity, whichever it follows, so a settled fork isn't told again.
#[test]
fn settling_a_fork_keeps_its_identity() {
    let seen = at("2027-01-15T08:00:00Z");
    let fork = handed_to(9, RECOVERY, CERT, CERT);
    let beside = handed_to(3, RECOVERY, NEW_HUB, NEW_HUB);
    for followed in [&fork, &beside] {
        let mut pin = pin();
        pin.keep_fork_beside(fork.clone(), Some(beside.clone()), seen)
            .unwrap();
        let before = pin.fork_id();
        assert!(before.is_some());
        pin.settle_fork(std::slice::from_ref(followed));
        assert_eq!(pin.fork_beside(), None, "settled");
        assert_eq!(pin.fork_id(), before, "{followed:?}");
    }
}

/// `fork-told` is written after the fork, read back, and counts while it
/// names the fork kept: the fork is then no longer to tell, and marking it
/// again changes nothing.
#[test]
fn a_fork_told_is_written_read_back_and_marked_once() {
    let seen = at("2027-01-15T08:00:00Z");
    let mut pin = forked_four(seen);
    let id = pin.fork_id().unwrap();
    assert_eq!(pin.fork_to_tell(), Some((id, pin.forked_hubs().unwrap())));
    assert_eq!(pin.mark_fork_told(id), Ok(true));
    let text = pin.to_text();
    assert!(
        text.ends_with(&format!("fork-told = {CERT} {HUB} 2027-01-15T08:00:00Z\n")),
        "{text}"
    );
    let read = HubPin::parse(&text).unwrap();
    assert_eq!(read, pin);
    assert_eq!(read.fork_to_tell(), None);
    let marked = pin.clone();
    assert_eq!(pin.mark_fork_told(id), Ok(false), "already told");
    assert_eq!(pin, marked);
}

/// Marking another fork than the one kept changes nothing: a token may
/// have ended the fork read, and another been kept since, at the same
/// instant.
#[test]
fn marking_another_fork_told_changes_nothing() {
    let seen = at("2027-01-15T08:00:00Z");
    let mut pin = forked_four(seen);
    let mut other = followed_four();
    other
        .keep_fork(handed_to(8, RECOVERY, NEW_HUB, NEW_HUB), seen)
        .unwrap();
    let other = other.fork_id().unwrap();
    let before = pin.clone();
    assert_eq!(pin.mark_fork_told(other), Ok(false));
    assert_eq!(pin, before);
    assert!(pin.fork_to_tell().is_some());
    assert_eq!(self::pin().mark_fork_told(other), Ok(false), "no fork kept");
}

/// A `fork-told` of another fork, of another instant, or with no fork
/// counts as untold and isn't written back; an unreadable
/// value reads as none and never refuses the pin.
#[test]
fn a_stale_or_unreadable_fork_told_reads_as_untold() {
    let seen = at("2027-01-15T08:00:00Z");
    let forked = forked_four(seen).to_text();
    for value in [
        format!("{CERT} {NEW_HUB} 2027-01-15T08:00:00Z"),
        format!("{CERT} {HUB} 2027-01-15T08:00:01Z"),
    ] {
        let pin = HubPin::parse(&format!("{forked}fork-told = {value}\n")).unwrap();
        assert!(pin.fork_to_tell().is_some(), "{value}");
        assert!(!pin.to_text().contains("fork-told"), "dropped: {value}");
    }
    for value in [
        "nope".to_owned(),
        format!("{CERT} {HUB}"),
        format!("{CERT} {HUB} noon"),
        format!("{CERT} nope 2027-01-15T08:00:00Z"),
        format!("{CERT} {HUB} 2027-01-15T08:00:00Z extra"),
    ] {
        let pin = HubPin::parse(&format!("{forked}fork-told = {value}\n")).unwrap();
        assert!(pin.fork_to_tell().is_some(), "{value}");
        assert!(!pin.to_text().contains("fork-told"), "{value}");
    }
    let told = format!("fork-told = {CERT} {HUB} 2027-01-15T08:00:00Z\n");
    let unforked = HubPin::parse(&format!("{}{told}", pin().to_text())).unwrap();
    assert_eq!(unforked.fork_to_tell(), None);
    assert_eq!(unforked.to_text(), pin().to_text());
}

/// A token that ends the fork drops its `fork-told`, so a later fork, even
/// of the same keys and instant, is told.
#[test]
fn ending_a_fork_drops_its_fork_told() {
    let seen = at("2027-01-15T08:00:00Z");
    let mut pin = forked_four(seen);
    let id = pin.fork_id().unwrap();
    pin.mark_fork_told(id).unwrap();
    assert!(pin.end_fork());
    assert!(!pin.to_text().contains("fork-told"));
    pin.fork_ended = None;
    pin.keep_fork(handed_to(9, RECOVERY, CERT, CERT), seen)
        .unwrap();
    assert_eq!(pin.fork_id(), Some(id));
    assert!(pin.fork_to_tell().is_some());
}

/// A pin with a fork, at exactly the most bytes, has no room for the mark:
/// it is refused and the pin kept as it was.
#[test]
fn a_full_pin_refuses_the_mark_and_stays_as_it_was() {
    let seen = at("2027-01-15T08:00:00Z");
    let mut text = forked_four(seen).to_text();
    text.push_str(&"x".repeat(MAX_PIN_BYTES - text.len() - 4));
    text.push_str(" = \n");
    assert_eq!(text.len(), MAX_PIN_BYTES);
    let mut pin = HubPin::parse(&text).unwrap();
    let id = pin.fork_id().unwrap();
    let before = pin.clone();
    assert_eq!(pin.mark_fork_told(id), Err(PinRefused::TooLong));
    assert_eq!(pin, before);
    assert!(pin.fork_to_tell().is_some());
}

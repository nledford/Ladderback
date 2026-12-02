use super::*;

fn text(bytes: [u8; 32]) -> String {
    SeedText::of(&SigningSeed::from_bytes(bytes))
        .expose()
        .to_owned()
}

#[test]
fn a_seed_of_zeros_is_52_zeros() {
    assert_eq!(text([0; 32]), "0".repeat(52));
}

/// Each character is the next five bits, most significant first, and the
/// last holds the seed's last bit followed by four zero bits.
#[test]
fn each_character_is_the_next_five_bits_in_crockfords_alphabet() {
    assert_eq!(text([0xff; 32]), format!("{}G", "Z".repeat(51)));
    let mut first = [0; 32];
    first[0] = 0b0000_1000;
    assert_eq!(text(first), format!("1{}", "0".repeat(51)));
    let mut second = [0; 32];
    second[0] = 0b0000_0100;
    assert_eq!(text(second), format!("0G{}", "0".repeat(50)));
    let mut last = [0; 32];
    last[31] = 1;
    assert_eq!(text(last), format!("{}G", "0".repeat(51)));
    let mut ten = [0; 32];
    // 0b01010_10110: 10 is A, 22 is P (Crockford skips I, L and O).
    ten[0] = 0b0101_0101;
    ten[1] = 0b1000_0000;
    assert!(text(ten).starts_with("AP"), "{}", text(ten));
}

#[test]
fn the_seed_shows_in_13_groups_of_four_in_order() {
    let seed = SeedText::of(&SigningSeed::from_bytes([0xff; 32]));
    let groups: Vec<&str> = seed.groups().collect();
    assert_eq!(groups.len(), SEED_GROUPS);
    assert_eq!(groups.first(), Some(&"ZZZZ"));
    assert_eq!(groups.last(), Some(&"ZZZG"));
    assert_eq!(groups.concat(), seed.expose());
}

#[test]
fn the_seed_text_never_shows_in_debug() {
    let seed = SeedText::of(&SigningSeed::from_bytes([0xff; 32]));
    assert_eq!(format!("{seed:?}"), "SeedText(***)");
}

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + second).unwrap()
}

#[test]
fn the_kit_is_shown_in_a_browser_for_seven_days_from_when_the_seed_was_made() {
    let week = KIT_IN_BROWSER_FOR.as_secs();
    assert!(kit_shown_in_browser(at(0), at(0)));
    assert!(kit_shown_in_browser(at(0), at(week - 1)));
    assert!(!kit_shown_in_browser(at(0), at(week)));
    assert!(!kit_shown_in_browser(at(0), at(week + 1)));
    assert_eq!(week, 7 * 24 * 60 * 60);
}

#[test]
fn a_seed_made_after_now_is_not_shown_in_a_browser() {
    assert!(!kit_shown_in_browser(at(1), at(0)));
}

#[test]
fn each_way_is_read_back_from_its_name() {
    for way in KitWay::ALL {
        assert_eq!(KitWay::parse(way.name()), Some(way));
    }
    assert_eq!(KitWay::Page.name(), "page");
    assert_eq!(KitWay::Download.name(), "download");
    assert_eq!(KitWay::Command.name(), "command");
    assert_eq!(KitWay::parse("Page"), None);
    assert_eq!(KitWay::parse(""), None);
}

#[test]
fn a_user_name_is_one_word_of_at_most_64_bytes() {
    assert_eq!(
        OsUserName::parse("nick").map(|n| n.0),
        Some("nick".to_owned())
    );
    assert!(OsUserName::parse(&"a".repeat(MAX_OS_USER_BYTES)).is_some());
    assert_eq!(OsUserName::parse(&"a".repeat(MAX_OS_USER_BYTES + 1)), None);
    assert_eq!(OsUserName::parse(""), None);
    assert_eq!(OsUserName::parse("two words"), None);
    assert_eq!(OsUserName::parse("tab\tbed"), None);
    assert_eq!(OsUserName::parse("bell\u{7}"), None);
}

#[test]
fn the_viewer_is_named_admin_or_by_the_user() {
    assert_eq!(KitViewer::Admin.name(), "admin");
    let user = OsUserName::parse("nick").unwrap();
    assert_eq!(KitViewer::OsUser(user).name(), "nick");
}

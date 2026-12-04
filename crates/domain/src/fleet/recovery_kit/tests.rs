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

/// A seed whose groups are told apart: `0123`, `4567`, … in Crockford's
/// alphabet, from the bits that give each character.
fn counting_seed() -> SeedText {
    // 52 characters of 5 bits, the n-th being n mod 32; the last holds one
    // bit of the seed and four of padding, so its value is a multiple of 16.
    let mut bits: Vec<bool> = (0..52_u32)
        .flat_map(|n| (0..5).rev().map(move |bit| ((n % 32) >> bit) & 1 == 1))
        .collect();
    bits.truncate(256);
    let mut bytes = [0_u8; 32];
    for (index, bit) in bits.iter().enumerate() {
        if *bit {
            bytes[index / 8] |= 0x80 >> (index % 8);
        }
    }
    SeedText::of(&SigningSeed::from_bytes(bytes))
}

fn group(number: u8) -> SeedGroup {
    SeedGroup::new(number).unwrap()
}

fn typed(text: &str) -> TypedGroup {
    TypedGroup::parse(text.to_owned()).unwrap()
}

#[test]
fn a_group_is_numbered_from_1_to_13() {
    assert_eq!(SeedGroup::new(0), None);
    assert_eq!(SeedGroup::new(1).map(SeedGroup::number), Some(1));
    assert_eq!(SeedGroup::new(13).map(SeedGroup::number), Some(13));
    assert_eq!(SeedGroup::new(14), None);
    let seed = counting_seed();
    assert_eq!(seed.group(group(1)), "0123");
    assert_eq!(seed.group(group(2)), "4567");
    assert_eq!(seed.group(group(7)), "RSTV");
    assert_eq!(seed.group(group(13)), seed.groups().last().unwrap());
}

/// The draw is spread over the 13 groups alike: the lowest draw asks for
/// the first, the highest for the last, and each group has its share.
#[test]
fn a_drawn_group_is_any_of_the_13_alike() {
    assert_eq!(SeedGroup::drawn(RandomDraw::LOWEST).number(), 1);
    assert_eq!(SeedGroup::drawn(RandomDraw::HIGHEST).number(), 13);
    let share = u64::MAX / 13;
    for index in 0..13_u64 {
        let first = RandomDraw::new(index * share + 13);
        let last = RandomDraw::new((index + 1) * share);
        let number = u8::try_from(index + 1).unwrap();
        assert_eq!(SeedGroup::drawn(first).number(), number, "{index}");
        assert_eq!(SeedGroup::drawn(last).number(), number, "{index}");
    }
}

#[test]
fn a_typed_group_is_read_in_any_case_with_spaces_and_hyphens_ignored() {
    let seed = counting_seed();
    for text in [
        "RSTV", "rstv", "RsTv", " RS-TV ", "R S T V", "\tRSTV\n", "-RSTV-",
    ] {
        assert!(typed(text).is_group_of(&seed, group(7)), "{text:?}");
    }
    for text in ["RST", "RSTVW", "RSTW", "4567", "", "R_STV", "RST V7"] {
        assert!(!typed(text).is_group_of(&seed, group(7)), "{text:?}");
    }
    assert!(!typed("RSTV").is_group_of(&seed, group(6)));
}

#[test]
fn a_typed_group_reads_crockfords_aliases() {
    let seed = counting_seed();
    // Group 1 is `0123`: O for 0, I and L for 1, in either case.
    for text in [
        "O123", "o123", "0I23", "0i23", "0L23", "0l23", "oL23", "OI23",
    ] {
        assert!(typed(text).is_group_of(&seed, group(1)), "{text:?}");
    }
    // Group 5 is `GHJK`: U isn't Crockford's, and an alias reads nothing
    // but its digit.
    assert!(typed("ghjk").is_group_of(&seed, group(5)));
    assert!(!typed("GHJU").is_group_of(&seed, group(5)));
    assert!(!typed("1123").is_group_of(&seed, group(1)));
}

#[test]
fn a_typed_group_is_at_most_64_bytes_and_never_shown() {
    assert!(TypedGroup::parse("a".repeat(MAX_TYPED_GROUP_BYTES)).is_some());
    assert!(TypedGroup::parse("a".repeat(MAX_TYPED_GROUP_BYTES + 1)).is_none());
    assert_eq!(format!("{:?}", typed("RSTV")), "TypedGroup(***)");
}

fn session(byte: u8) -> SessionDigest {
    SessionDigest::from_bytes([byte; 32])
}

/// A session's asked group stands for 10 minutes and is its own: another
/// session's ask, or a new ask of its own, doesn't change what another
/// one was asked.
#[test]
fn an_asked_group_is_the_sessions_own_for_ten_minutes() {
    let mut asks = KitGroupAsks::default();
    asks.asked(session(1), group(7), at(0));
    asks.asked(session(2), group(3), at(1));
    assert_eq!(asks.of(&session(1), at(0)), Some(group(7)));
    assert_eq!(asks.of(&session(2), at(1)), Some(group(3)));
    assert_eq!(asks.of(&session(3), at(1)), None);
    let lapse = KIT_GROUP_ASKED_FOR.as_secs();
    assert_eq!(lapse, 10 * 60);
    assert_eq!(asks.of(&session(1), at(lapse - 1)), Some(group(7)));
    assert_eq!(asks.of(&session(1), at(lapse)), None);
    assert_eq!(asks.of(&session(2), at(lapse)), Some(group(3)));
    asks.asked(session(2), group(9), at(lapse));
    assert_eq!(asks.of(&session(2), at(lapse)), Some(group(9)));
}

/// An ask is taken out only by the group it asked for, while it stands,
/// and only once: a group typed back for an ask made before confirms
/// nothing.
#[test]
fn an_ask_is_taken_out_by_its_own_group_once() {
    let mut asks = KitGroupAsks::default();
    asks.asked(session(1), group(7), at(0));
    asks.asked(session(1), group(2), at(1));
    asks.asked(session(2), group(7), at(1));
    assert!(!asks.taken(&session(1), group(7), at(2)), "asked before");
    assert!(!asks.taken(&session(3), group(7), at(2)), "never asked");
    assert!(asks.taken(&session(1), group(2), at(2)));
    assert!(!asks.taken(&session(1), group(2), at(2)), "taken already");
    assert_eq!(asks.of(&session(2), at(2)), Some(group(7)));
    let lapse = KIT_GROUP_ASKED_FOR.as_secs();
    assert!(!asks.taken(&session(2), group(7), at(lapse + 1)), "lapsed");
}

/// The page confirms no more once 5 wrong groups were typed back, whatever
/// was asked or taken meanwhile.
#[test]
fn five_wrong_groups_close_the_page() {
    let mut asks = KitGroupAsks::default();
    assert_eq!(MAX_WRONG_KIT_GROUPS, 5);
    for _ in 1..MAX_WRONG_KIT_GROUPS {
        asks.wrong_group();
        asks.asked(session(1), group(7), at(0));
        assert!(asks.taken(&session(1), group(7), at(0)));
        assert!(!asks.page_closed());
    }
    asks.wrong_group();
    assert!(asks.page_closed());
}

/// No more than 16 sessions' asks are kept: the oldest goes first, and a
/// session asked again counts once.
#[test]
fn at_most_16_asks_are_kept_the_oldest_going_first() {
    let mut asks = KitGroupAsks::default();
    for byte in 0..=16_u8 {
        asks.asked(session(byte), group(1), at(0));
        asks.asked(session(byte), group(2), at(0));
    }
    assert_eq!(asks.of(&session(0), at(0)), None);
    for byte in 1..=16_u8 {
        assert_eq!(asks.of(&session(byte), at(0)), Some(group(2)), "{byte}");
    }
}

/// The step-up that opened the kit covers its session's Download for 10
/// minutes, to the second, and that session's alone; opening it again
/// starts the 10 minutes over.
#[test]
fn an_opening_covers_its_sessions_download_for_ten_minutes() {
    let mut openings = KitOpenings::default();
    let lasts = KIT_OPENED_FOR.as_secs();
    assert_eq!(lasts, 10 * 60);
    assert!(!openings.covers(&session(1), at(0)), "never opened");
    openings.opened(session(1), at(0));
    openings.opened(session(2), at(60));
    assert!(openings.covers(&session(1), at(0)));
    assert!(openings.covers(&session(1), at(lasts - 1)), "just inside");
    assert!(!openings.covers(&session(3), at(1)), "another session");
    assert!(!openings.covers(&session(1), at(lasts)), "just past");
    assert!(openings.covers(&session(2), at(lasts)));
    openings.opened(session(2), at(lasts));
    assert!(openings.covers(&session(2), at(2 * lasts - 1)));
    assert!(!openings.covers(&session(2), at(2 * lasts)));
}

/// No more than 16 sessions' openings are kept: the oldest goes first, and
/// a session that opened the kit again counts once.
#[test]
fn at_most_16_openings_are_kept_the_oldest_going_first() {
    let mut openings = KitOpenings::default();
    for byte in 0..=16_u8 {
        openings.opened(session(byte), at(0));
        openings.opened(session(byte), at(1));
    }
    assert!(!openings.covers(&session(0), at(1)));
    for byte in 1..=16_u8 {
        assert!(openings.covers(&session(byte), at(1)), "{byte}");
    }
}

fn seed_bytes(seed: Option<SigningSeed>) -> Option<[u8; 32]> {
    seed.map(|seed| *seed.expose())
}

/// A seed reads back from the text its kit shows, every bit of it.
#[test]
fn a_seed_reads_back_from_its_kit() {
    for bytes in [
        [0; 32],
        [0xff; 32],
        core::array::from_fn(|i| u8::try_from(i).unwrap().wrapping_mul(37)),
    ] {
        let shown = SeedText::of(&SigningSeed::from_bytes(bytes));
        assert_eq!(seed_bytes(SeedText::read(shown.expose())), Some(bytes));
        let grouped: Vec<&str> = shown.groups().collect();
        assert_eq!(
            seed_bytes(SeedText::read(&grouped.join("-"))),
            Some(bytes),
            "in groups joined by hyphens"
        );
    }
}

/// A seed typed from paper under stress is read: small letters, spaces,
/// line breaks, and Crockford's aliases.
#[test]
fn a_seed_is_read_typed_loosely() {
    let bytes: [u8; 32] =
        core::array::from_fn(|i| u8::try_from(i).unwrap().wrapping_mul(37).wrapping_add(1));
    let shown = SeedText::of(&SigningSeed::from_bytes(bytes));
    let loose: String = shown
        .expose()
        .chars()
        .enumerate()
        .flat_map(|(at, c)| {
            let c = match c {
                '0' => 'o',
                '1' if at % 2 == 0 => 'i',
                '1' => 'L',
                c => c.to_ascii_lowercase(),
            };
            let gap = match at % 8 {
                3 => Some(' '),
                7 => Some('\n'),
                _ => None,
            };
            [Some(c), gap].into_iter().flatten()
        })
        .collect();
    assert_eq!(seed_bytes(SeedText::read(&loose)), Some(bytes));
    assert_eq!(
        seed_bytes(SeedText::read(&format!("\r\n {}\r\n", shown.expose()))),
        Some(bytes),
        "with a line break of either kind around it"
    );
}

/// Text of another length, with a character outside Crockford's alphabet, or
/// whose last character carries bits past the seed's 256 is no seed.
#[test]
fn other_text_is_no_seed() {
    let shown = SeedText::of(&SigningSeed::from_bytes([0xff; 32]));
    let text = shown.expose();
    assert!(SeedText::read(text).is_some());
    assert!(SeedText::read("").is_none());
    assert!(
        SeedText::read(text.get(..51).unwrap()).is_none(),
        "51 characters"
    );
    assert!(
        SeedText::read(&format!("{text}0")).is_none(),
        "53 characters"
    );
    assert!(
        SeedText::read(&format!("{}G", "0".repeat(51))).is_some(),
        "the last bit set, its padding zero"
    );
    for last in ['H', '1', 'Z'] {
        assert!(
            SeedText::read(&format!("{}{last}", "0".repeat(51))).is_none(),
            "padding bits set by {last}"
        );
    }
    for other in ['U', '_', '+', 'é'] {
        assert!(
            SeedText::read(&format!("{other}{}", text.get(1..).unwrap())).is_none(),
            "{other} is no Crockford character"
        );
    }
}

#[test]
fn the_characters_typed_leave_separators_out() {
    assert_eq!(SeedText::characters_in(""), 0);
    assert_eq!(SeedText::characters_in("ab-c d\r\n1"), 5);
    let shown = SeedText::of(&SigningSeed::from_bytes([7; 32]));
    let grouped: Vec<&str> = shown.groups().collect();
    assert_eq!(SeedText::characters_in(&grouped.join("-")), SEED_CHARACTERS);
}

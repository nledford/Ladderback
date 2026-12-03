use super::*;

/// RFC 8032 §7.1's keys of tests 1, 2 and 3.
const KEYS: [&str; 3] = [
    "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
    "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
    "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025",
];

fn key(index: usize) -> PublicKey {
    PublicKey::from_hex(KEYS.get(index % KEYS.len()).unwrap()).unwrap()
}

fn signature(byte: u8) -> Signature {
    Signature::from_bytes([byte; SIGNATURE_BYTES]).unwrap()
}

/// The recovery numbered `number`, from key `from` to key `from + 1`.
fn recovery(number: u32, from: usize) -> Recovery {
    Recovery {
        number,
        made_at: EpochSeconds::from_seconds(1_700_000_000_u64.saturating_add(u64::from(number))),
        old_recovery_key: key(from),
        new_recovery_key: key(from + 1),
        new_hub_key: key(from + 2),
        handover_signature: signature(1),
        rotation_signature: signature(2),
    }
}

/// `count` recoveries numbered from 1, each from the one before, each with
/// the hub key it replaced: the one the recovery before handed over to.
fn chain(count: u32) -> HubRecoveries {
    (1..=count).fold(HubRecoveries::default(), |kept, number| {
        let from = usize::try_from(number - 1).unwrap();
        kept.with(recovery(number, from), Some(key(from + 1)))
            .unwrap()
    })
}

/// The file holds one line a recovery, in a fixed form: a reader of another
/// release reads what this one wrote.
#[test]
fn the_file_text_is_one_fixed_line_a_recovery() {
    let kept = chain(1);
    let line = format!(
        "1 1700000001 {} {} {} {} {} {}\n",
        KEYS.first().unwrap(),
        KEYS.get(1).unwrap(),
        KEYS.get(2).unwrap(),
        "01".repeat(64),
        "02".repeat(64),
        KEYS.get(1).unwrap(),
    );
    assert_eq!(kept.to_text(), line);
    assert_eq!(HubRecoveries::parse(&line), Some(kept));
    assert_eq!(
        HubRecoveries::parse(line.trim_end()).map(|kept| kept.as_slice().len()),
        Some(1),
        "the last line break may be missing"
    );
}

/// A recovery whose `hub-key` the hub couldn't read keeps no replaced key:
/// its line ends at the second signature.
#[test]
fn a_recovery_with_no_replaced_key_ends_at_its_signatures() {
    let kept = HubRecoveries::default().with(recovery(1, 0), None).unwrap();
    let line = format!(
        "1 1700000001 {} {} {} {} {}\n",
        KEYS.first().unwrap(),
        KEYS.get(1).unwrap(),
        KEYS.get(2).unwrap(),
        "01".repeat(64),
        "02".repeat(64)
    );
    assert_eq!(kept.to_text(), line);
    assert_eq!(HubRecoveries::parse(&line), Some(kept));
    assert_ne!(HubRecoveries::parse(&line), Some(chain(1)));
}

/// The hub keys the kept recoveries replaced, oldest first, each with when
/// its recovery was made: the first one's where it was kept, then each
/// key a recovery handed over to and a later one replaced, its own field
/// or not. The current key isn't one, and a hub never recovered has none.
#[test]
fn the_replaced_hub_keys_are_each_recoverys_with_its_time() {
    let at = |number: u64| EpochSeconds::from_seconds(1_700_000_000 + number);
    let replaced = |kept: &HubRecoveries| -> Vec<_> {
        kept.replaced_hub_keys()
            .map(|(key, made_at)| (*key, made_at))
            .collect()
    };
    assert_eq!(replaced(&HubRecoveries::default()), []);
    assert_eq!(replaced(&chain(2)), [(key(1), at(1)), (key(2), at(2))]);
    let first_unread = HubRecoveries::default()
        .with(recovery(1, 0), None)
        .and_then(|kept| kept.with(recovery(2, 1), Some(key(2))))
        .unwrap();
    assert_eq!(replaced(&first_unread), [(key(2), at(2))]);
    let second_unread = HubRecoveries::default()
        .with(recovery(1, 0), Some(key(1)))
        .and_then(|kept| kept.with(recovery(2, 1), None))
        .unwrap();
    assert_eq!(replaced(&second_unread), [(key(1), at(1)), (key(2), at(2))]);
}

/// Past eight recoveries, the oldest goes with the key it replaced.
#[test]
fn the_oldest_recovery_goes_with_its_replaced_key() {
    let more = chain(MAX_RECOVERIES as u32)
        .with(recovery(9, 8), Some(key(9)))
        .unwrap();
    let first: Vec<_> = more
        .replaced_hub_keys()
        .take(2)
        .map(|(key, _)| *key)
        .collect();
    assert_eq!(first, [key(2), key(3)], "recovery 2's replaced key leads");
    assert_eq!(more.replaced_hub_keys().count(), MAX_RECOVERIES);
}

/// A recovery after the first one kept replaced the key the one before
/// handed over to: a line whose replaced key is any other is refused, and
/// so is the file that holds it.
#[test]
fn a_replaced_key_follows_the_last_recoverys_new_one() {
    let kept = chain(1);
    assert_eq!(
        kept.with(recovery(2, 1), Some(key(1))),
        Err(RecoveryRefused::Chain)
    );
    let followed = kept.with(recovery(2, 1), Some(key(2))).unwrap();
    assert_eq!(
        HubRecoveries::parse(&followed.to_text()),
        Some(followed.clone())
    );
    let text = followed.to_text();
    let (first, second) = text.trim_end().split_once('\n').unwrap();
    let (head, _) = second.rsplit_once(' ').unwrap();
    let damaged = format!("{first}\n{head} {}\n", KEYS.get(1).unwrap());
    assert_eq!(HubRecoveries::parse(&damaged), None);
}

#[test]
fn kept_recoveries_read_back_whole() {
    for count in [0, 1, 2, MAX_RECOVERIES as u32] {
        let kept = chain(count);
        assert_eq!(HubRecoveries::parse(&kept.to_text()), Some(kept));
    }
}

#[test]
fn the_next_number_is_one_above_the_last() {
    assert_eq!(HubRecoveries::default().next_number(), Some(1));
    assert_eq!(chain(1).next_number(), Some(2));
    assert_eq!(chain(3).next_number(), Some(4));
    let at_most = HubRecoveries::default()
        .with(recovery(u32::MAX, 0), None)
        .unwrap();
    assert_eq!(at_most.next_number(), None);
}

/// A recovery follows the last one kept: its number one above, its old
/// recovery key the one the last handed over to.
#[test]
fn a_recovery_follows_the_last() {
    let kept = chain(2);
    assert_eq!(
        kept.with(recovery(4, 2), None),
        Err(RecoveryRefused::Number),
        "a number skipped"
    );
    assert_eq!(
        kept.with(recovery(2, 1), None),
        Err(RecoveryRefused::Number),
        "a number again"
    );
    assert_eq!(
        kept.with(recovery(3, 0), None),
        Err(RecoveryRefused::Chain),
        "signed by a recovery key handed over before"
    );
    let next = kept.with(recovery(3, 2), None).unwrap();
    assert_eq!(next.last(), Some(&recovery(3, 2)));
    assert_eq!(next.as_slice().len(), 3);
}

/// The first recovery kept may carry any number: one onto an empty data
/// folder takes the Recovery Kit's (decision 185).
#[test]
fn the_first_recovery_may_start_at_any_number() {
    let kept = HubRecoveries::default().with(recovery(3, 0), None).unwrap();
    assert_eq!(kept.next_number(), Some(4));
}

#[test]
fn at_most_eight_are_kept_and_the_oldest_goes_first() {
    let full = chain(MAX_RECOVERIES as u32);
    assert_eq!(full.as_slice().len(), MAX_RECOVERIES);
    let more = full.with(recovery(9, 8), None).unwrap();
    let numbers: Vec<u32> = more.as_slice().iter().map(|kept| kept.number).collect();
    assert_eq!(numbers, (2..=9).collect::<Vec<_>>());
}

/// A file of nine recoveries that follow each other is refused whole, never
/// read as its last eight: a reader keeps what the file says or nothing.
#[test]
fn nine_chained_recoveries_are_refused_not_cut_to_eight() {
    let nine: String = (1..=9_u32)
        .map(|number| recovery(number, usize::try_from(number - 1).unwrap()).line(None))
        .collect();
    assert_eq!(nine.lines().count(), 9);
    assert_eq!(HubRecoveries::parse(&nine), None);
}

/// The most recoveries kept, at the largest numbers and times, fit the
/// bound a reader of `hub-recoveries` reads up to.
#[test]
fn the_most_recoveries_fit_their_file_bound() {
    let first = u32::MAX - u32::try_from(MAX_RECOVERIES).unwrap();
    let kept = (0..MAX_RECOVERIES).fold(HubRecoveries::default(), |kept, index| {
        let number = first + u32::try_from(index).unwrap() + 1;
        let recovery = Recovery {
            made_at: EpochSeconds::from_seconds(u64::MAX),
            ..recovery(number, index)
        };
        kept.with(recovery, Some(key(index + 1))).unwrap()
    });
    let text = kept.to_text();
    assert!(text.len() <= MAX_RECOVERIES_BYTES, "{}", text.len());
    assert_eq!(HubRecoveries::parse(&text), Some(kept));
}

#[test]
fn text_that_isnt_a_chain_of_recoveries_is_refused() {
    let text = chain(2).to_text();
    let mut lines = text.lines();
    let (first, second) = (lines.next().unwrap(), lines.next().unwrap());
    assert_eq!(
        HubRecoveries::parse(&format!("{second}\n{first}\n")),
        None,
        "out of order"
    );
    assert_eq!(HubRecoveries::parse(&format!("{first}\n{first}\n")), None);
    let nine: String = (0..9).map(|_| format!("{first}\n")).collect();
    assert_eq!(HubRecoveries::parse(&nine), None, "more than eight");
    for damaged in [
        format!("{first} 1"),
        first.replacen(' ', "  ", 1),
        first.to_uppercase(),
        first.replacen('1', "+1", 1),
        first.replacen(&"01".repeat(64), &"01".repeat(63), 1),
        format!("{first}\r"),
        format!("{first}\n\n"),
        first.rsplitn(3, ' ').nth(2).unwrap().to_owned(),
        format!("{first} "),
        format!(
            "{} {}",
            first.rsplit_once(' ').unwrap().0,
            KEYS.get(1).unwrap().get(..63).unwrap()
        ),
        format!("{} 1", first.rsplit_once(' ').unwrap().0),
    ] {
        assert_eq!(HubRecoveries::parse(&damaged), None, "{damaged:?}");
    }
    assert_eq!(
        HubRecoveries::parse(""),
        Some(HubRecoveries::default()),
        "an empty file keeps none"
    );
}

/// A signature whose `S` isn't below the group order is no signature.
#[test]
fn a_malleated_signature_is_refused() {
    let line = chain(1).to_text();
    let damaged = line.replacen(&"02".repeat(64), &"ff".repeat(64), 1);
    assert_eq!(HubRecoveries::parse(&damaged), None);
}

/// The two statements name what the recovery did, under the recovery
/// number, so a machine verifies each with the old recovery key.
#[test]
fn the_statements_carry_the_recovery() {
    let made = recovery(5, 0);
    assert_eq!(
        made.handover().to_bytes(),
        SignedMessage::RecoveryHandover {
            recovery_key: key(0),
            new_hub_key: key(2),
            recovery_number: 5,
            made_at: EpochSeconds::from_seconds(1_700_000_005),
        }
        .to_bytes()
    );
    assert_eq!(
        made.rotation().to_bytes(),
        SignedMessage::RecoveryRotation {
            old_recovery_key: key(0),
            new_recovery_key: key(1),
            recovery_number: 5,
            made_at: EpochSeconds::from_seconds(1_700_000_005),
        }
        .to_bytes()
    );
}

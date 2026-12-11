use std::net::IpAddr;

use jiff::SignedDuration;
use uuid::Uuid;

use super::*;
use crate::fleet::{AgentStatus, KEY_BYTES};

fn key(byte: u8) -> PublicKey {
    PublicKey::from_bytes([byte; KEY_BYTES]).unwrap()
}

fn id(n: u128) -> AgentId {
    AgentId::from_uuid(Uuid::from_u128(n))
}

fn name(text: &str) -> Hostname {
    Hostname::parse(text).unwrap()
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + seconds).unwrap()
}

fn machine(byte: u8) -> MachineFingerprint {
    MachineFingerprint::from_hex(&format!("{byte:02x}").repeat(32)).unwrap()
}

fn address(text: &str) -> IntakeFrom {
    IntakeFrom::Client(Client::of(text.parse::<IpAddr>().unwrap()))
}

fn request() -> IntakeRequest {
    IntakeRequest {
        agent_id: id(1),
        key: key(4),
        hostname: name("laptop"),
        kind: BindingKind::TlsExporter,
        from: address("192.0.2.1"),
        counter: 5,
        machine: Some(machine(0xa1)),
    }
}

/// Entry `n`, waiting since `entered`, from `from`.
fn entry(n: u8, entered: i64, from: IntakeFrom) -> IntakeEntry {
    IntakeEntry {
        agent_id: id(100 + u128::from(n)),
        key: key(100 + n),
        hostname: name(&format!("machine-{n}")),
        kind: BindingKind::TlsExporter,
        from,
        counter: 1,
        entered_at: at(entered),
        last_seen: at(entered),
        machine: None,
    }
}

/// `count` entries, each from an address of its own.
fn entries(count: u8) -> Vec<IntakeEntry> {
    (0..count)
        .map(|n| entry(n, -60, address(&format!("198.51.100.{n}"))))
        .collect()
}

fn view(entries: &[IntakeEntry]) -> IntakeView<'_> {
    IntakeView {
        entries,
        unreadable: 0,
        unreadable_own: false,
        registered: false,
        tombstone: None,
        key_tombstone: None,
    }
}

fn tombstone(agent: u128, held: PublicKey) -> Tombstone {
    Tombstone {
        agent_id: id(agent),
        hostname: name("laptop"),
        key: held,
        removed_at: at(-3600),
    }
}

fn record(agent: u128, hostname: &str) -> AgentRecord {
    AgentRecord {
        agent_id: id(agent),
        key: key(9),
        hostname: name(hostname),
        status: AgentStatus::Approved { at: at(-100) },
        counter: 9,
        last_seen: at(-50),
        zone: None,
        version: None,
    }
}

/// A machine the hub doesn't know enters the intake, waiting from now
/// under the ID, key, hostname, kind and address it came with.
#[test]
fn an_unknown_machine_enters_waiting_from_now() {
    let request = request();
    assert_eq!(
        decide_intake(&view(&[]), &request, at(0)),
        Ok(Intake::Entered(IntakeEntry {
            agent_id: request.agent_id,
            key: request.key,
            hostname: request.hostname.clone(),
            kind: request.kind,
            from: request.from,
            counter: request.counter,
            entered_at: at(0),
            last_seen: at(0),
            machine: request.machine,
        }))
    );
}

/// The same machine again keeps its place, the hostname it came with and
/// when it began waiting; the counter and when it was last seen move on.
#[test]
fn the_same_machine_again_keeps_its_place_and_its_name() {
    let first = IntakeEntry {
        agent_id: request().agent_id,
        key: request().key,
        hostname: name("laptop"),
        counter: 9,
        machine: request().machine,
        ..entry(0, -600, request().from)
    };
    let again = IntakeRequest {
        hostname: name("laptop-2"),
        counter: 12,
        ..request()
    };
    let held = [first.clone()];
    assert_eq!(
        decide_intake(&view(&held), &again, at(0)),
        Ok(Intake::Again(IntakeEntry {
            counter: 12,
            last_seen: at(0),
            ..first.clone()
        }))
    );
    let lower = IntakeRequest {
        counter: 3,
        ..again
    };
    assert_eq!(
        decide_intake(&view(&held), &lower, at(0)).map(|intake| intake.entry().counter),
        Ok(9)
    );
}

/// The 21st machine is turned away; rows the hub couldn't read hold their
/// places, so one unreadable row beside 19 entries fills the list too.
#[test]
fn the_list_is_full_at_twenty_unreadable_rows_counted() {
    let nineteen = entries(19);
    assert!(matches!(
        decide_intake(&view(&nineteen), &request(), at(0)),
        Ok(Intake::Entered(_))
    ));
    let twenty = entries(20);
    assert_eq!(
        decide_intake(&view(&twenty), &request(), at(0)),
        Err(IntakeRefusal::Full)
    );
    let one_unreadable = IntakeView {
        unreadable: 1,
        ..view(&nineteen)
    };
    assert_eq!(
        decide_intake(&one_unreadable, &request(), at(0)),
        Err(IntakeRefusal::Full)
    );
}

/// An entry the hub can't read under the machine's own ID and key is
/// refused, full list or not: the hub can't tell the machine from a copy
/// by a fingerprint it can't read, so it never takes the place over, and
/// the machine isn't told the list is full because of its own row.
#[test]
fn an_unreadable_entry_under_its_own_id_and_key_refuses_the_machine() {
    let nineteen = entries(19);
    let own_in_a_full_list = IntakeView {
        unreadable: 1,
        unreadable_own: true,
        ..view(&nineteen)
    };
    assert_eq!(
        decide_intake(&own_in_a_full_list, &request(), at(0)),
        Err(IntakeRefusal::Unreadable)
    );
    let own_alone = IntakeView {
        unreadable: 1,
        unreadable_own: true,
        ..view(&[])
    };
    assert_eq!(
        decide_intake(&own_alone, &request(), at(0)),
        Err(IntakeRefusal::Unreadable)
    );
}

/// A fifth machine from one address is turned away while one from another
/// address enters; machines behind a proxy share one address.
#[test]
fn the_list_is_full_at_four_from_one_address() {
    let from = request().from;
    let three: Vec<_> = (0..3).map(|n| entry(n, -60, from)).collect();
    assert!(matches!(
        decide_intake(&view(&three), &request(), at(0)),
        Ok(Intake::Entered(_))
    ));
    let four: Vec<_> = (0..4).map(|n| entry(n, -60, from)).collect();
    assert_eq!(
        decide_intake(&view(&four), &request(), at(0)),
        Err(IntakeRefusal::Full)
    );
    let elsewhere = IntakeRequest {
        from: address("203.0.113.7"),
        ..request()
    };
    assert!(matches!(
        decide_intake(&view(&four), &elsewhere, at(0)),
        Ok(Intake::Entered(_))
    ));
    let proxied: Vec<_> = (0..4).map(|n| entry(n, -60, IntakeFrom::Proxied)).collect();
    let behind = IntakeRequest {
        from: IntakeFrom::Proxied,
        ..request()
    };
    assert_eq!(
        decide_intake(&view(&proxied), &behind, at(0)),
        Err(IntakeRefusal::Full)
    );
}

/// A machine already waiting keeps its place when the list is full: it
/// isn't turned away for the places it holds itself.
#[test]
fn a_machine_already_waiting_is_taken_again_when_the_list_is_full() {
    let mut full = entries(19);
    full.push(IntakeEntry {
        agent_id: request().agent_id,
        key: request().key,
        from: request().from,
        machine: request().machine,
        ..entry(19, -60, request().from)
    });
    assert!(matches!(
        decide_intake(&view(&full), &request(), at(0)),
        Ok(Intake::Again(_))
    ));
}

/// Entries that lapsed hold no place, and a machine whose own entry lapsed
/// begins waiting again from now.
#[test]
fn lapsed_entries_hold_no_place() {
    let lapsed: Vec<_> = entries(20)
        .into_iter()
        .map(|entry| IntakeEntry {
            entered_at: at(-PENDING_LIFE.as_secs()),
            ..entry
        })
        .collect();
    assert!(matches!(
        decide_intake(&view(&lapsed), &request(), at(0)),
        Ok(Intake::Entered(_))
    ));
    let own = [IntakeEntry {
        agent_id: request().agent_id,
        key: request().key,
        machine: request().machine,
        ..entry(0, -PENDING_LIFE.as_secs(), request().from)
    }];
    assert_eq!(
        decide_intake(&view(&own), &request(), at(0)).map(|intake| intake.entry().entered_at),
        Ok(at(0))
    );
}

/// Another computer under a waiting machine's ID and key is refused, as a
/// paired machine's copy is (decision 150); one that tells no fingerprint
/// is taken, as nothing can be told.
#[test]
fn a_second_computer_under_a_waiting_id_and_key_is_refused() {
    let waiting = [IntakeEntry {
        agent_id: request().agent_id,
        key: request().key,
        machine: Some(machine(0xa1)),
        ..entry(0, -60, request().from)
    }];
    let copy = IntakeRequest {
        machine: Some(machine(0xb2)),
        ..request()
    };
    assert_eq!(
        decide_intake(&view(&waiting), &copy, at(0)),
        Err(IntakeRefusal::SecondComputer)
    );
    let untold = IntakeRequest {
        machine: None,
        ..request()
    };
    assert!(matches!(
        decide_intake(&view(&waiting), &untold, at(0)),
        Ok(Intake::Again(_))
    ));
}

/// An entry that told no fingerprint keeps the first one it tells, and a
/// computer with another is then refused as a second computer.
#[test]
fn an_entry_keeps_the_first_fingerprint_it_is_told() {
    let untold = [IntakeEntry {
        agent_id: request().agent_id,
        key: request().key,
        machine: None,
        ..entry(0, -60, request().from)
    }];
    let told = decide_intake(&view(&untold), &request(), at(0)).unwrap();
    assert_eq!(told.entry().machine, request().machine);
    let held = [told.entry().clone()];
    let copy = IntakeRequest {
        machine: Some(machine(0xb2)),
        ..request()
    };
    assert_eq!(
        decide_intake(&view(&held), &copy, at(0)),
        Err(IntakeRefusal::SecondComputer)
    );
}

/// Two machines under one ID with keys of their own both wait: the second
/// isn't a copy of the first, and the person tells them apart by key.
#[test]
fn another_key_under_a_waiting_id_enters_beside_it() {
    let waiting = [IntakeEntry {
        agent_id: request().agent_id,
        key: key(77),
        machine: Some(machine(0xb2)),
        ..entry(0, -60, address("203.0.113.9"))
    }];
    assert!(matches!(
        decide_intake(&view(&waiting), &request(), at(0)),
        Ok(Intake::Entered(_))
    ));
}

/// A machine the registry holds never waits: an approval or a token
/// pairing landed since its proof, and the next connection takes the
/// registry's path.
#[test]
fn a_registered_machine_is_not_taken() {
    let registered = IntakeView {
        registered: true,
        ..view(&[])
    };
    assert_eq!(
        decide_intake(&registered, &request(), at(0)),
        Err(IntakeRefusal::Registered)
    );
}

/// A machine a person removed on this hub doesn't wait again: under its
/// ID with the key the tombstone holds, it is told it was removed; under
/// its ID with another key, or with a removed key under a fresh ID, it is
/// refused as any proof is (plan review 2).
#[test]
fn a_tombstone_under_the_id_or_the_key_refuses_the_entry() {
    let same = tombstone(1, key(4));
    let by_id = IntakeView {
        tombstone: Some(&same),
        ..view(&[])
    };
    assert_eq!(
        decide_intake(&by_id, &request(), at(0)),
        Err(IntakeRefusal::Removed { this_key: true })
    );
    let other = tombstone(1, key(70));
    let other_key = IntakeView {
        tombstone: Some(&other),
        ..view(&[])
    };
    assert_eq!(
        decide_intake(&other_key, &request(), at(0)),
        Err(IntakeRefusal::Removed { this_key: false })
    );
    let elsewhere = tombstone(55, key(4));
    let by_key = IntakeView {
        key_tombstone: Some(&elsewhere),
        ..view(&[])
    };
    assert_eq!(
        decide_intake(&by_key, &request(), at(0)),
        Err(IntakeRefusal::Removed { this_key: false })
    );
}

/// The checks come in pairing's order: the registry, then the tombstones,
/// then a second computer, then the bounds.
#[test]
fn the_checks_come_in_pairings_order() {
    let same = tombstone(1, key(4));
    let removed_and_registered = IntakeView {
        registered: true,
        tombstone: Some(&same),
        ..view(&[])
    };
    assert_eq!(
        decide_intake(&removed_and_registered, &request(), at(0)),
        Err(IntakeRefusal::Registered)
    );
    let mut full = entries(19);
    full.push(IntakeEntry {
        agent_id: request().agent_id,
        key: request().key,
        machine: Some(machine(0xb2)),
        ..entry(19, -60, request().from)
    });
    let removed_and_full = IntakeView {
        tombstone: Some(&same),
        ..view(&full)
    };
    assert_eq!(
        decide_intake(&removed_and_full, &request(), at(0)),
        Err(IntakeRefusal::Removed { this_key: true })
    );
    let removed_and_unreadable = IntakeView {
        tombstone: Some(&same),
        unreadable: 1,
        unreadable_own: true,
        ..view(&[])
    };
    assert_eq!(
        decide_intake(&removed_and_unreadable, &request(), at(0)),
        Err(IntakeRefusal::Removed { this_key: true })
    );
    assert_eq!(
        decide_intake(&view(&full), &request(), at(0)),
        Err(IntakeRefusal::SecondComputer)
    );
}

/// An entry lapses exactly 7 days after it began waiting, not a moment
/// before.
#[test]
fn an_entry_lapses_seven_days_after_it_began_waiting() {
    let waiting = entry(0, 0, IntakeFrom::Proxied);
    let life = PENDING_LIFE.as_secs();
    assert!(!waiting.lapsed_at(at(life) - SignedDuration::from_millis(1)));
    assert!(waiting.lapsed_at(at(life)));
    assert!(waiting.lapsed_at(at(life + 1)));
    assert!(!waiting.lapsed_at(at(0)));
}

/// Each address reads back from the text the database keeps.
#[test]
fn an_address_reads_back_from_its_text() {
    for from in [
        address("192.0.2.1"),
        address("0.0.0.0"),
        address("255.255.255.255"),
        address("2001:db8::1"),
        address("ffff:ffff:ffff:ffff::"),
        IntakeFrom::Proxied,
    ] {
        assert_eq!(IntakeFrom::parse(&from.to_string()), Ok(from), "{from:?}");
    }
    assert_eq!(address("192.0.2.1").to_string(), "v4:3221225985");
    assert_eq!(address("2001:db8::1").to_string(), "v6:2306139568115548160");
    assert_eq!(IntakeFrom::Proxied.to_string(), "proxied");
}

/// Text that isn't one bucket's one spelling is refused, so the database
/// never counts one address under two texts.
#[test]
fn junk_is_no_address() {
    for junk in [
        "",
        "v4:",
        "v4:-1",
        "v4:+7",
        "v4:007",
        "v4:4294967296",
        "v6:18446744073709551616",
        "v6:x",
        "v5:1",
        "Proxied",
        " proxied",
        "proxied ",
        "junk",
    ] {
        assert_eq!(IntakeFrom::parse(junk), Err(InvalidIntakeFrom), "{junk:?}");
    }
}

/// An IPv4 address mapped into IPv6 counts as that IPv4 address, and IPv6
/// addresses count by their /64 network, which one host can fill.
#[test]
fn addresses_count_by_client() {
    assert_eq!(
        address("::ffff:192.0.2.1").to_string(),
        address("192.0.2.1").to_string()
    );
    assert_eq!(
        address("2001:db8:0:1::1").to_string(),
        address("2001:db8:0:1:ffff::2").to_string()
    );
    assert_ne!(
        address("2001:db8:0:1::1").to_string(),
        address("2001:db8:0:2::1").to_string()
    );
}

/// A connection whose address the hub sees counts by its client; one whose
/// address it doesn't, behind a proxy, counts in the proxy's one bucket.
#[test]
fn a_connection_counts_by_its_address_or_as_proxied() {
    let peer = "::ffff:192.0.2.1".parse::<IpAddr>().unwrap();
    assert_eq!(IntakeFrom::of(Some(peer)), address("192.0.2.1"));
    assert_eq!(IntakeFrom::of(None), IntakeFrom::Proxied);
}

/// Two waiting machines under one name, by its hostname key, are both
/// flagged, and so are two under one machine ID; a machine alone is not.
#[test]
fn shared_names_and_ids_are_flagged() {
    let laptop = IntakeEntry {
        hostname: name("laptop"),
        ..entry(0, -60, IntakeFrom::Proxied)
    };
    let stranger = IntakeEntry {
        hostname: name("Laptop"),
        ..entry(1, -30, IntakeFrom::Proxied)
    };
    let twin = IntakeEntry {
        agent_id: entry(2, 0, IntakeFrom::Proxied).agent_id,
        ..entry(3, -10, IntakeFrom::Proxied)
    };
    let nas = entry(2, -20, IntakeFrom::Proxied);
    let alone = entry(4, -5, IntakeFrom::Proxied);
    assert_eq!(
        intake_flags(&[laptop, stranger, nas, twin, alone], &[]),
        [
            IntakeFlags {
                shares_name: true,
                shares_id: false
            },
            IntakeFlags {
                shares_name: true,
                shares_id: false
            },
            IntakeFlags {
                shares_name: false,
                shares_id: true
            },
            IntakeFlags {
                shares_name: false,
                shares_id: true
            },
            IntakeFlags::default(),
        ]
    );
}

/// A waiting machine named as a registered machine is flagged as
/// sharing its name (§5, Q3); a registered machine's ID shares nothing,
/// since the intake never holds one.
#[test]
fn a_name_a_registered_machine_holds_is_flagged() {
    let laptop = IntakeEntry {
        hostname: name("LAPTOP"),
        ..entry(0, -60, IntakeFrom::Proxied)
    };
    let nas = entry(1, -60, IntakeFrom::Proxied);
    assert_eq!(
        intake_flags(
            &[laptop, nas],
            &[record(500, "laptop"), record(101, "elsewhere")]
        ),
        [
            IntakeFlags {
                shares_name: true,
                shares_id: false
            },
            IntakeFlags::default(),
        ]
    );
}

/// Each refusal of the intake is told to the machine by the code it acts
/// on: a full list as one of its own, which never says to pair again; a
/// second computer as decision 150 has it; a removal as a proof under the
/// removed ID or key is told. A machine registered since its proof is told
/// nothing.
#[test]
fn each_refusal_names_the_code_the_machine_is_told() {
    let code = |refusal: IntakeRefusal| refusal.code().map(|code| code.as_str().to_owned());
    assert_eq!(
        code(IntakeRefusal::Full).as_deref(),
        Some("waiting-list-full")
    );
    assert_eq!(
        code(IntakeRefusal::SecondComputer).as_deref(),
        Some("identity-conflict")
    );
    assert_eq!(
        code(IntakeRefusal::Unreadable).as_deref(),
        Some("identity-conflict")
    );
    assert_eq!(
        code(IntakeRefusal::Removed { this_key: true }).as_deref(),
        Some("machine-removed")
    );
    assert_eq!(
        code(IntakeRefusal::Removed { this_key: false }).as_deref(),
        Some("proof-refused")
    );
    assert_eq!(code(IntakeRefusal::Registered), None);
}

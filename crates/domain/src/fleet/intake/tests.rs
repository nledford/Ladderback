use std::net::IpAddr;

use jiff::SignedDuration;
use uuid::Uuid;

use super::*;
use crate::fleet::{AgentStatus, KEY_BYTES, Lookalike};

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
                shares_id: false,
                looks_like: None,
            },
            IntakeFlags {
                shares_name: true,
                shares_id: false,
                looks_like: None,
            },
            IntakeFlags {
                shares_name: false,
                shares_id: true,
                looks_like: None,
            },
            IntakeFlags {
                shares_name: false,
                shares_id: true,
                looks_like: None,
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
                shares_id: false,
                looks_like: None,
            },
            IntakeFlags::default(),
        ]
    );
}

/// A waiting machine whose name only looks like a registered machine's is
/// flagged with that machine, as a pending one is (decision 120); a name
/// whose skeleton differs is flagged with nothing.
#[test]
fn an_entry_whose_name_looks_like_a_registered_agents_is_flagged_with_it() {
    let rnacbook = IntakeEntry {
        hostname: name("rnacbook"),
        ..entry(0, -60, IntakeFrom::Proxied)
    };
    let nas = IntakeEntry {
        hostname: name("nas"),
        ..entry(1, -30, IntakeFrom::Proxied)
    };
    let flags = intake_flags(
        &[rnacbook, nas],
        &[record(500, "desktop"), record(501, "macbook")],
    );
    assert_eq!(
        flags,
        [
            IntakeFlags {
                looks_like: Some(Lookalike {
                    agent_id: id(501),
                    hostname: name("macbook"),
                    last_seen: at(-50),
                }),
                ..IntakeFlags::default()
            },
            IntakeFlags::default(),
        ]
    );
}

/// Two waiting machines whose names look alike flag each other; a
/// registered lookalike comes before a waiting one, and of waiting ones
/// the oldest comes first.
#[test]
fn entries_whose_names_look_alike_flag_each_other() {
    let laptop = IntakeEntry {
        hostname: name("laptop"),
        ..entry(0, -60, IntakeFrom::Proxied)
    };
    let cyrillic = IntakeEntry {
        hostname: name("l\u{430}ptop"),
        ..entry(1, -30, IntakeFrom::Proxied)
    };
    let third = IntakeEntry {
        hostname: name("Iaptop"),
        last_seen: at(-5),
        ..entry(2, -10, IntakeFrom::Proxied)
    };
    let of = |entry: &IntakeEntry| Lookalike {
        agent_id: entry.agent_id,
        hostname: entry.hostname.clone(),
        last_seen: entry.last_seen,
    };
    let looked: Vec<Option<Lookalike>> =
        intake_flags(&[laptop.clone(), cyrillic.clone(), third.clone()], &[])
            .into_iter()
            .map(|flags| flags.looks_like)
            .collect();
    assert_eq!(
        looked,
        [Some(of(&cyrillic)), Some(of(&laptop)), Some(of(&laptop))]
    );
    let registered: Vec<Option<AgentId>> = intake_flags(
        &[laptop, cyrillic],
        &[
            record(500, "nas"),
            record(501, "IAPTOP"),
            record(502, "lapt\u{43e}p"),
        ],
    )
    .into_iter()
    .map(|flags| flags.looks_like.map(|like| like.agent_id))
    .collect();
    assert_eq!(registered, [Some(id(501)), Some(id(501))]);
}

/// A machine whose name shares a hostname key with another, waiting or
/// registered, is flagged as sharing it, never as looking like it: it
/// looks like the next lookalike instead.
#[test]
fn an_entry_sharing_a_name_key_is_not_flagged_as_looking_like_it() {
    let laptop = IntakeEntry {
        hostname: name("Laptop"),
        ..entry(0, -60, IntakeFrom::Proxied)
    };
    let stranger = IntakeEntry {
        hostname: name("laptop"),
        ..entry(1, -30, IntakeFrom::Proxied)
    };
    let shared = |like: u128, hostname: &str| IntakeFlags {
        shares_name: true,
        shares_id: false,
        looks_like: Some(Lookalike {
            agent_id: id(like),
            hostname: name(hostname),
            last_seen: at(-50),
        }),
    };
    assert_eq!(
        intake_flags(&[laptop.clone(), stranger], &[record(501, "IAPTOP")]),
        [shared(501, "IAPTOP"), shared(501, "IAPTOP")]
    );
    assert_eq!(
        intake_flags(
            &[laptop],
            &[record(500, "LAPTOP"), record(502, "lapt\u{43e}p")]
        ),
        [shared(502, "lapt\u{43e}p")]
    );
}

/// An entry never looks like itself, nor like its twin under its ID and
/// name, which comes before it: it looks like the later lookalike.
#[test]
fn an_entry_never_looks_like_itself_or_its_twin_under_its_id_and_name() {
    let laptop = IntakeEntry {
        hostname: name("laptop"),
        ..entry(0, -60, IntakeFrom::Proxied)
    };
    let twin = IntakeEntry {
        key: key(77),
        ..laptop.clone()
    };
    let cyrillic = IntakeEntry {
        hostname: name("l\u{430}ptop"),
        ..entry(1, -30, IntakeFrom::Proxied)
    };
    let looked: Vec<Option<AgentId>> = intake_flags(&[laptop.clone(), twin, cyrillic.clone()], &[])
        .into_iter()
        .map(|flags| flags.looks_like.map(|like| like.agent_id))
        .collect();
    assert_eq!(
        looked,
        [
            Some(cyrillic.agent_id),
            Some(cyrillic.agent_id),
            Some(laptop.agent_id)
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

/// The machine `n` waiting from `entered`, named `hostname`.
fn named(n: u8, entered: i64, hostname: &str) -> IntakeEntry {
    IntakeEntry {
        hostname: name(hostname),
        ..entry(n, entered, IntakeFrom::Proxied)
    }
}

fn approval_view<'a>(
    entries: &'a [IntakeEntry],
    agents: &'a [AgentRecord],
) -> IntakeApprovalView<'a> {
    IntakeApprovalView {
        entries,
        agents,
        tombstone: None,
        key_tombstone: None,
    }
}

/// A waiting machine a person approves becomes an agent approved now,
/// under its own machine ID, key and hostname, keeping its counter and
/// when the hub last heard from it, with the binding kind it entered on:
/// it spent no token, so that kind is the one it may connect with.
#[test]
fn an_approved_machine_becomes_an_agent_approved_now_with_the_kind_it_came_on() {
    let laptop = IntakeEntry {
        kind: BindingKind::None,
        counter: 7,
        last_seen: at(-10),
        machine: Some(machine(0xa1)),
        ..named(0, -60, "laptop")
    };
    let entries = [laptop.clone()];
    let decided = decide_intake_approval(
        &approval_view(&entries, &[]),
        laptop.agent_id,
        &laptop.key,
        at(0),
    );
    assert_eq!(
        decided,
        IntakeApproval {
            approved: Ok(IntakeApproved {
                record: AgentRecord {
                    agent_id: laptop.agent_id,
                    key: laptop.key,
                    hostname: name("laptop"),
                    status: AgentStatus::Approved { at: at(0) },
                    counter: 7,
                    last_seen: at(-10),
                    zone: None,
                    version: None,
                },
                kind: BindingKind::None,
                machine: Some(machine(0xa1)),
            }),
            dropped: Vec::new(),
        }
    );
    let Ok(approved) = &decided.approved else {
        panic!("approved: {decided:?}");
    };
    // Its first connection as an approved agent is logged once (#1342).
    assert!(approved.record.unseen_since_approval());
}

/// Approving one machine drops every other waiting under its hostname, by
/// its hostname key, or under its machine ID with another key, so at most
/// one is approved under each; a machine under neither stays.
#[test]
fn an_approval_drops_the_others_under_its_name_or_its_machine_id() {
    let laptop = named(0, -60, "laptop");
    let stranger = named(1, -50, "Laptop");
    let twin = IntakeEntry {
        agent_id: laptop.agent_id,
        ..named(2, -40, "elsewhere")
    };
    let nas = named(3, -30, "nas");
    let entries = [laptop.clone(), stranger.clone(), twin.clone(), nas];
    let decided = decide_intake_approval(
        &approval_view(&entries, &[]),
        laptop.agent_id,
        &laptop.key,
        at(0),
    );
    assert!(decided.approved.is_ok(), "{decided:?}");
    assert_eq!(decided.dropped, [stranger, twin]);
}

/// An approval under a key the person didn't compare, or a machine ID
/// nothing waits under, approves nothing and drops nothing.
#[test]
fn an_approval_under_another_key_or_id_approves_nothing() {
    let laptop = named(0, -60, "laptop");
    let twin = IntakeEntry {
        agent_id: laptop.agent_id,
        ..named(2, -40, "elsewhere")
    };
    let entries = [laptop.clone(), twin];
    for (agent_id, held) in [(laptop.agent_id, key(9)), (id(9), laptop.key)] {
        assert_eq!(
            decide_intake_approval(&approval_view(&entries, &[]), agent_id, &held, at(0)),
            IntakeApproval {
                approved: Err(ApprovalRefused::Unknown),
                dropped: Vec::new(),
            }
        );
    }
}

/// An entry that lapsed is approved no more, from the moment it has
/// waited [`PENDING_LIFE`]; a millisecond before, it is.
#[test]
fn a_lapsed_entry_approves_nothing() {
    let life = PENDING_LIFE.as_secs();
    let edge = named(0, -life, "laptop");
    let entries = [edge.clone()];
    let view = approval_view(&entries, &[]);
    assert_eq!(
        decide_intake_approval(&view, edge.agent_id, &edge.key, at(0)).approved,
        Err(ApprovalRefused::Unknown)
    );
    let before = at(0) - SignedDuration::from_millis(1);
    assert!(
        decide_intake_approval(&view, edge.agent_id, &edge.key, before)
            .approved
            .is_ok()
    );
}

/// A machine ID the registry holds now, as a token pairing makes it, or
/// one a person removed on this hub, or a key a person removed under any
/// ID, approves nothing: the entry is dropped with the refusal, never
/// approved over the registry or a tombstone.
#[test]
fn a_registered_or_removed_id_or_key_approves_nothing_and_drops_the_entry() {
    let laptop = named(0, -60, "laptop");
    let nas = named(1, -60, "nas");
    let entries = [laptop.clone(), nas];
    let registered = [AgentRecord {
        agent_id: laptop.agent_id,
        ..record(0, "desktop")
    }];
    let refused = IntakeApproval {
        approved: Err(ApprovalRefused::Unknown),
        dropped: vec![laptop.clone()],
    };
    assert_eq!(
        decide_intake_approval(
            &approval_view(&entries, &registered),
            laptop.agent_id,
            &laptop.key,
            at(0)
        ),
        refused
    );
    let by_id = tombstone(100, key(9));
    let by_key = tombstone(7, laptop.key);
    for (under_id, of_key) in [(Some(&by_id), None), (None, Some(&by_key))] {
        let view = IntakeApprovalView {
            tombstone: under_id,
            key_tombstone: of_key,
            ..approval_view(&entries, &[])
        };
        assert_eq!(
            decide_intake_approval(&view, laptop.agent_id, &laptop.key, at(0)),
            refused
        );
    }
}

/// A waiting machine whose hostname a registered agent holds, by its
/// hostname key, is refused `hostname-taken` naming that agent, and stays
/// waiting, flagged, for the person to remove one of the two (§5, Q3).
#[test]
fn a_name_a_registered_machine_holds_refuses_the_approval_and_keeps_the_entry() {
    let laptop = named(0, -60, "laptop");
    let entries = [laptop.clone()];
    let registered = [record(500, "elsewhere"), record(501, "LAPTOP")];
    assert_eq!(
        decide_intake_approval(
            &approval_view(&entries, &registered),
            laptop.agent_id,
            &laptop.key,
            at(0)
        ),
        IntakeApproval {
            approved: Err(ApprovalRefused::HostnameTaken {
                holder: name("LAPTOP"),
                last_seen: at(-50),
            }),
            dropped: Vec::new(),
        }
    );
}

/// The registry and the tombstones are read before the hostname: an
/// entry under a registered or removed ID is dropped even when its name is
/// taken too.
#[test]
fn the_approval_checks_the_id_and_key_before_the_name() {
    let laptop = named(0, -60, "laptop");
    let entries = [laptop.clone()];
    let registered = [AgentRecord {
        agent_id: laptop.agent_id,
        ..record(0, "laptop")
    }];
    let decided = decide_intake_approval(
        &approval_view(&entries, &registered),
        laptop.agent_id,
        &laptop.key,
        at(0),
    );
    assert_eq!(decided.approved, Err(ApprovalRefused::Unknown));
    assert_eq!(decided.dropped, std::slice::from_ref(&laptop));
    let removed = tombstone(100, laptop.key);
    let holder = [record(500, "laptop")];
    let view = IntakeApprovalView {
        tombstone: Some(&removed),
        ..approval_view(&entries, &holder)
    };
    let decided = decide_intake_approval(&view, laptop.agent_id, &laptop.key, at(0));
    assert_eq!(decided.approved, Err(ApprovalRefused::Unknown));
    assert_eq!(decided.dropped, [laptop]);
}

use jiff::SignedDuration;
use uuid::Uuid;

use super::*;
use crate::fleet::{
    AgentStatus, BindingKind, IntakeFrom, KEY_BYTES, MachineFingerprint, PENDING_LIFE,
};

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

/// The machine `n`, named `hostname`, waiting since `entered`, under its
/// own machine ID and key, on its own computer.
fn waiting(n: u8, entered: i64, hostname: &str) -> IntakeEntry {
    IntakeEntry {
        agent_id: id(u128::from(n)),
        key: key(n),
        hostname: name(hostname),
        kind: if n.is_multiple_of(2) {
            BindingKind::TlsExporter
        } else {
            BindingKind::None
        },
        from: IntakeFrom::Proxied,
        counter: u64::from(n) + 10,
        entered_at: at(entered),
        last_seen: at(entered + 5),
        machine: Some(machine(n)),
    }
}

/// An agent the registry holds under `agent`, named `hostname`.
fn holder(agent: u128, hostname: &str, status: AgentStatus) -> AgentRecord {
    AgentRecord {
        agent_id: id(agent),
        key: key(200),
        hostname: name(hostname),
        status,
        counter: 9,
        last_seen: at(-50),
        zone: None,
        version: None,
    }
}

fn view<'a>(entries: &'a [IntakeEntry], agents: &'a [AgentRecord]) -> IntakeApprovalsView<'a> {
    IntakeApprovalsView {
        entries,
        agents,
        tombstoned_ids: &[],
        tombstoned_keys: &[],
    }
}

/// The selection of `chosen`, in that order.
fn chose(chosen: &[&IntakeEntry]) -> ApprovalSelection {
    ApprovalSelection::new(
        chosen
            .iter()
            .map(|entry| (entry.agent_id, entry.key))
            .collect(),
    )
    .unwrap()
}

/// What approving `entry` at `now` makes of it.
fn approved(entry: &IntakeEntry, now: Timestamp) -> IntakeApproved {
    IntakeApproved {
        record: AgentRecord {
            agent_id: entry.agent_id,
            key: entry.key,
            hostname: entry.hostname.clone(),
            status: AgentStatus::Approved { at: now },
            counter: entry.counter,
            last_seen: entry.last_seen,
            zone: None,
            version: None,
        },
        kind: entry.kind,
        machine: entry.machine,
    }
}

fn not_waiting(agent_id: AgentId, unapprovable: Vec<IntakeEntry>) -> IntakeApprovals {
    IntakeApprovals::Refused {
        refusal: ApprovalsRefused::NotWaiting { agent_id },
        unapprovable,
    }
}

/// A selection holds from one machine to [`INTAKE_LIMIT`], each machine ID
/// once, in the order chosen: a pair chosen twice is repeated, and one ID
/// under two keys is refused, since at most one machine is ever approved
/// under an ID and a refusal names a machine by its ID; one key under two
/// IDs is two machines.
#[test]
fn a_selection_holds_one_to_twenty_distinct_machines_in_order() {
    let pairs: Vec<(AgentId, PublicKey)> =
        (1..=21_u8).map(|n| (id(u128::from(n)), key(n))).collect();
    assert_eq!(
        ApprovalSelection::new(Vec::new()),
        Err(SelectionInvalid::Empty)
    );
    assert_eq!(
        ApprovalSelection::new(pairs.clone()),
        Err(SelectionInvalid::TooMany)
    );
    let twenty = pairs.get(..INTAKE_LIMIT).unwrap().to_vec();
    let mut reversed = twenty.clone();
    reversed.reverse();
    let selection = ApprovalSelection::new(reversed.clone()).unwrap();
    assert!(selection.iter().eq(reversed.iter()));
    let one = vec![(id(1), key(1))];
    assert!(
        ApprovalSelection::new(one.clone())
            .unwrap()
            .iter()
            .eq(one.iter())
    );
    let apart = vec![(id(1), key(1)), (id(2), key(1))];
    assert!(ApprovalSelection::new(apart).is_ok());
    for one_id in [
        vec![(id(1), key(1)), (id(1), key(2))],
        vec![(id(1), key(1)), (id(2), key(2)), (id(1), key(3))],
    ] {
        assert_eq!(
            ApprovalSelection::new(one_id),
            Err(SelectionInvalid::SameMachineId)
        );
    }
    for repeated in [
        vec![(id(1), key(1)), (id(1), key(1))],
        vec![
            (id(1), key(1)),
            (id(2), key(2)),
            (id(3), key(3)),
            (id(2), key(2)),
        ],
    ] {
        assert_eq!(
            ApprovalSelection::new(repeated),
            Err(SelectionInvalid::Repeated)
        );
    }
}

/// Every machine chosen becomes an agent approved at `now`, in the order
/// chosen, under its own machine ID, key and hostname, keeping its counter,
/// when the hub last heard from it, the binding kind it came on and the
/// computer its entry held; a machine not chosen, under another ID and
/// name, stays.
#[test]
fn approves_every_chosen_entry_at_now_with_its_kind_and_computer() {
    let laptop = waiting(2, -60, "laptop");
    let nas = waiting(3, -50, "nas");
    let desktop = waiting(4, -40, "desktop");
    let entries = [laptop.clone(), nas.clone(), desktop];
    assert_eq!(
        decide_intake_approvals(&view(&entries, &[]), &chose(&[&nas, &laptop]), at(0)),
        IntakeApprovals::Applied {
            approved: vec![approved(&nas, at(0)), approved(&laptop, at(0))],
            dropped: Vec::new(),
        }
    );
}

/// A chosen machine with no entry under its machine ID and key, under a
/// key the person didn't compare, or whose entry lapsed at `now`, refuses
/// the whole list, naming the first such machine in the order chosen:
/// nothing is approved and nothing dropped. A millisecond before the lapse
/// the list is approved.
#[test]
fn refuses_all_when_one_chosen_entry_is_missing() {
    let laptop = waiting(2, -60, "laptop");
    let life = PENDING_LIFE.as_secs();
    let lapsing = waiting(3, -life, "nas");
    let desktop = waiting(4, -40, "desktop");
    let entries = [laptop.clone(), lapsing.clone(), desktop.clone()];
    let nowhere = waiting(5, -10, "phone");
    let other_key = IntakeEntry {
        key: key(99),
        ..laptop.clone()
    };
    for (missing, then) in [
        (&nowhere, &lapsing),
        (&other_key, &nowhere),
        (&lapsing, &nowhere),
    ] {
        assert_eq!(
            decide_intake_approvals(
                &view(&entries, &[]),
                &chose(&[&desktop, missing, then]),
                at(0)
            ),
            not_waiting(missing.agent_id, Vec::new()),
            "{missing:?}"
        );
    }
    let before = at(0) - SignedDuration::from_millis(1);
    assert!(matches!(
        decide_intake_approvals(&view(&entries, &[]), &chose(&[&laptop, &lapsing]), before),
        IntakeApprovals::Applied { .. }
    ));
}

/// A chosen machine whose machine ID the registry holds, or whose ID or key
/// a person removed on this hub, can never be approved: the list is refused
/// naming the first chosen machine that can't be approved, missing or
/// unapprovable, and every chosen entry that can never be approved is
/// dropped with it; never one that could be, nor one not chosen.
#[test]
fn refuses_all_when_one_chosen_id_is_registered_or_tombstoned() {
    let laptop = waiting(2, -60, "laptop");
    let nas = waiting(3, -50, "nas");
    let desktop = waiting(4, -40, "desktop");
    let spare = waiting(5, -30, "spare");
    let nowhere = waiting(6, -10, "phone");
    let entries = [laptop.clone(), nas.clone(), desktop.clone(), spare.clone()];
    let registered = [holder(
        3,
        "elsewhere",
        AgentStatus::Pending { since: at(-5) },
    )];
    let barred_ids = [nas.agent_id];
    let barred_keys = [nas.key];
    let views = [
        view(&entries, &registered),
        IntakeApprovalsView {
            tombstoned_ids: &barred_ids,
            ..view(&entries, &[])
        },
        IntakeApprovalsView {
            tombstoned_keys: &barred_keys,
            ..view(&entries, &[])
        },
    ];
    for barred in views {
        assert_eq!(
            decide_intake_approvals(&barred, &chose(&[&laptop, &nas, &desktop]), at(0)),
            not_waiting(nas.agent_id, vec![nas.clone()]),
            "{barred:?}"
        );
    }
    // Every chosen one gathered, the first named even when it is only
    // missing; one not chosen, though barred, stays.
    let both_ids = [nas.agent_id, spare.agent_id, desktop.agent_id];
    let barred = IntakeApprovalsView {
        tombstoned_ids: &both_ids,
        ..view(&entries, &[])
    };
    assert_eq!(
        decide_intake_approvals(&barred, &chose(&[&laptop, &nowhere, &desktop, &nas]), at(0)),
        not_waiting(nowhere.agent_id, vec![desktop.clone(), nas.clone()])
    );
}

/// Two machines chosen whose hostnames share a
/// [`HostnameKey`](crate::fleet::HostnameKey) refuse the list, naming the
/// later one's hostname: only one of them can be approved.
#[test]
fn refuses_all_when_two_chosen_share_a_name_key() {
    let laptop = waiting(2, -60, "laptop");
    let stranger = waiting(3, -50, "Laptop");
    let nas = waiting(4, -40, "nas");
    let other_nas = waiting(5, -30, "NAS");
    let desktop = waiting(6, -20, "desktop");
    let entries = [
        laptop.clone(),
        stranger.clone(),
        nas.clone(),
        other_nas.clone(),
        desktop.clone(),
    ];
    for (list, later) in [
        (chose(&[&laptop, &desktop, &stranger]), &stranger),
        (chose(&[&stranger, &laptop]), &laptop),
        (chose(&[&desktop, &other_nas, &nas]), &nas),
        (chose(&[&nas, &laptop, &other_nas, &stranger]), &other_nas),
    ] {
        assert_eq!(
            decide_intake_approvals(&view(&entries, &[]), &list, at(0)),
            IntakeApprovals::Refused {
                refusal: ApprovalsRefused::Shared {
                    hostname: later.hostname.clone()
                },
                unapprovable: Vec::new(),
            }
        );
    }
}

/// A chosen machine whose hostname a registered agent holds, pending or
/// approved, by its hostname key, refuses the list naming that machine and
/// the first such holder; with several, the first chosen is named.
#[test]
fn refuses_all_when_a_registered_agent_holds_a_chosen_name() {
    let laptop = waiting(2, -60, "laptop");
    let nas = waiting(3, -50, "nas");
    let desktop = waiting(4, -40, "desktop");
    let entries = [laptop.clone(), nas.clone(), desktop.clone()];
    for status in [
        AgentStatus::Pending { since: at(-5) },
        AgentStatus::Approved { at: at(-5) },
    ] {
        let agents = [
            holder(500, "elsewhere", status),
            holder(501, "LAPTOP", status),
            holder(502, "NAS", status),
            holder(503, "nas", status),
        ];
        assert_eq!(
            decide_intake_approvals(
                &view(&entries, &agents),
                &chose(&[&desktop, &nas, &laptop]),
                at(0)
            ),
            IntakeApprovals::Refused {
                refusal: ApprovalsRefused::HostnameTaken {
                    agent_id: nas.agent_id,
                    hostname: name("nas"),
                    holder: name("NAS"),
                    last_seen: at(-50),
                },
                unapprovable: Vec::new(),
            }
        );
    }
}

/// The list is checked for a machine that doesn't wait first, then for two
/// chosen that share a name, then for a name a registered agent
/// holds.
#[test]
fn the_refusal_order_is_missing_then_shared_then_held() {
    let laptop = waiting(2, -60, "laptop");
    let stranger = waiting(3, -50, "LAPTOP");
    let nas = waiting(4, -40, "nas");
    let nowhere = waiting(5, -10, "phone");
    let entries = [laptop.clone(), stranger.clone(), nas.clone()];
    let agents = [holder(500, "laptop", AgentStatus::Approved { at: at(-5) })];
    let held = view(&entries, &agents);
    assert_eq!(
        decide_intake_approvals(&held, &chose(&[&laptop, &stranger, &nowhere]), at(0)),
        not_waiting(nowhere.agent_id, Vec::new())
    );
    assert_eq!(
        decide_intake_approvals(&held, &chose(&[&laptop, &stranger, &nas]), at(0)),
        IntakeApprovals::Refused {
            refusal: ApprovalsRefused::Shared {
                hostname: name("LAPTOP")
            },
            unapprovable: Vec::new(),
        }
    );
    assert!(matches!(
        decide_intake_approvals(&held, &chose(&[&nas, &laptop]), at(0)),
        IntakeApprovals::Refused {
            refusal: ApprovalsRefused::HostnameTaken { .. },
            ..
        }
    ));
}

/// An approved list drops every other entry waiting under a chosen
/// machine's ID or hostname key, each once, in the order they wait; never a
/// chosen one, never one under neither, and a lapsed one isn't counted.
#[test]
fn drops_every_other_waiting_entry_under_each_chosen_id_or_name_once() {
    let life = PENDING_LIFE.as_secs();
    let laptop = waiting(2, -60, "laptop");
    let stranger = waiting(3, -55, "LAPTOP");
    let nas = waiting(4, -50, "nas");
    let twin = IntakeEntry {
        agent_id: nas.agent_id,
        ..waiting(5, -45, "laptop")
    };
    let lapsed = waiting(6, -life, "nas");
    let desktop = waiting(7, -40, "desktop");
    let same_key = IntakeEntry {
        key: laptop.key,
        ..waiting(8, -35, "phone")
    };
    let entries = [
        laptop.clone(),
        stranger.clone(),
        nas.clone(),
        twin.clone(),
        lapsed,
        desktop,
        same_key,
    ];
    assert_eq!(
        decide_intake_approvals(&view(&entries, &[]), &chose(&[&laptop, &nas]), at(0)),
        IntakeApprovals::Applied {
            approved: vec![approved(&laptop, at(0)), approved(&nas, at(0))],
            dropped: vec![
                DroppedBy {
                    entry: stranger,
                    by: laptop.agent_id,
                },
                DroppedBy {
                    entry: twin,
                    by: laptop.agent_id,
                },
            ],
        }
    );
}

/// An entry under one chosen machine's ID and another's hostname is
/// dropped by the one chosen first.
#[test]
fn a_dropped_entry_names_the_first_chosen_machine_that_dropped_it() {
    let laptop = waiting(2, -60, "laptop");
    let nas = waiting(3, -50, "nas");
    let between = IntakeEntry {
        agent_id: laptop.agent_id,
        ..waiting(4, -40, "NAS")
    };
    let entries = [laptop.clone(), nas.clone(), between.clone()];
    for (list, by) in [
        (chose(&[&laptop, &nas]), laptop.agent_id),
        (chose(&[&nas, &laptop]), nas.agent_id),
    ] {
        let decided = decide_intake_approvals(&view(&entries, &[]), &list, at(0));
        let IntakeApprovals::Applied { dropped, .. } = decided else {
            panic!("applied: {decided:?}");
        };
        assert_eq!(
            dropped,
            [DroppedBy {
                entry: between.clone(),
                by
            }]
        );
    }
}

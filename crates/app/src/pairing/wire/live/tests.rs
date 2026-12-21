use api::sync::{AgentFrame, MAX_FRAME_BYTES, PlanPayload};
use domain::RepositoryAlias;
use domain::Uuid;
use domain::execution::skipped::SkipReason;
use domain::fleet::{
    AgentEnvelope, HubEnvelope, MAX_CONDITIONS_REPORTED, MAX_PLANS_REPORTED, MAX_SKIPS_REPORTED,
    OverdueAt, ReportedSkips, RepositoryAttention, RepositoryCondition, SIGNATURE_BYTES, Signature,
    heartbeat_ack_kind, heartbeat_kind, plans_kind,
};
use domain::maintenance::MAX_RUNNING_BACKUPS;
use domain::planning::ScheduledMaintenance;

use super::*;
use crate::pairing::wire::{agent_envelope_frame, hub_envelope_frame};

/// A signature whose every byte the frame writes at its longest that a
/// signature canonically holds.
fn longest_signature() -> Signature {
    let mut bytes = [0; SIGNATURE_BYTES];
    bytes[..SIGNATURE_BYTES / 2].fill(0xff);
    Signature::from_bytes(bytes).unwrap()
}

fn plan(name: &str, last: Option<LastRun>, next: Option<u64>) -> ReportedPlan {
    ReportedPlan {
        plan: PlanId::parse(name).unwrap(),
        last,
        last_success: None,
        next_run: next.map(EpochSeconds::from_seconds),
        overdue: None,
    }
}

fn report() -> PlansReport {
    PlansReport::from_parts(
        vec![
            ReportedPlan {
                last_success: Some(EpochSeconds::from_seconds(1_799_990_000)),
                ..plan(
                    "home",
                    Some(LastRun {
                        at: EpochSeconds::from_seconds(1_800_000_000),
                        outcome: LastRunOutcome::Running,
                    }),
                    Some(1_800_003_600),
                )
            },
            plan("photos", None, None),
        ],
        3,
    )
    .unwrap()
}

#[test]
fn a_snapshot_of_plans_reads_back_as_it_was_written() {
    let bytes = plans_payload(&report());
    assert_eq!(
        String::from_utf8(bytes.clone()).unwrap(),
        concat!(
            r#"{"plans":[{"plan":"home","last":{"at":1800000000,"outcome":"running"},"#,
            r#""ok":1799990000,"next":1800003600},{"plan":"photos"}],"left_out":3}"#
        )
    );
    assert_eq!(read_plans(&bytes), Ok(report()));
}

/// A 0.6.0 machine's snapshot, which tells no last success, reads with
/// none; a field a later release adds is read past, as a 0.6.0 hub reads
/// past `ok`, its last success (#1693).
#[test]
fn a_snapshot_without_a_last_success_or_with_a_field_this_build_doesnt_know_reads() {
    let from_0_6_0 = concat!(
        r#"{"plans":[{"plan":"home","last":{"at":1800000000,"outcome":"running"},"#,
        r#""next":1800003600}],"left_out":0}"#
    );
    let read = read_plans(from_0_6_0.as_bytes()).unwrap();
    assert_eq!(
        read.plans().first().map(|plan| plan.last_success),
        Some(None)
    );
    let later = concat!(
        r#"{"plans":[{"plan":"home","ok":1799990000,"later":{"at":1}}],"#,
        r#""left_out":0,"later":[]}"#
    );
    let read = read_plans(later.as_bytes()).unwrap();
    assert_eq!(
        read.plans().first().map(|plan| plan.last_success),
        Some(Some(EpochSeconds::from_seconds(1_799_990_000)))
    );
}

/// The last second a timestamp holds, the latest time a machine can send.
fn latest() -> u64 {
    domain::Timestamp::MAX.as_second().unsigned_abs()
}

/// With every plan ID at its longest, every time at its latest and every
/// other number at its largest the hub's store holds, a full snapshot
/// still fits one frame.
#[test]
fn the_largest_snapshot_fits_one_frame() {
    let largest = i64::MAX.unsigned_abs();
    let longest = |n: usize| format!("{}{n:02}", "p".repeat(62));
    let last = LastRun {
        at: EpochSeconds::from_seconds(latest()),
        outcome: LastRunOutcome::SucceededWithWarnings,
    };
    let plans = (0..MAX_PLANS_REPORTED)
        .map(|n| ReportedPlan {
            last_success: Some(EpochSeconds::from_seconds(latest())),
            ..plan(&longest(n), Some(last), Some(latest()))
        })
        .collect();
    let report = PlansReport::from_parts(plans, largest).unwrap();
    assert_eq!(read_plans(&plans_payload(&report)), Ok(report.clone()));
    let frame = agent_envelope_frame(&AgentEnvelope {
        kind: plans_kind(),
        seq: u64::MAX,
        payload: plans_payload(&report),
        signature: longest_signature(),
    });
    let text = frame.to_text();
    assert!(
        text.len() <= MAX_FRAME_BYTES,
        "{} bytes in a frame of at most {MAX_FRAME_BYTES}",
        text.len()
    );
    assert!(matches!(
        AgentFrame::from_text(&text),
        Ok(AgentFrame::Signed { .. })
    ));
}

/// The bytes of the frame `report` goes in at its longest: the largest
/// sequence number and a signature the frame writes at its longest.
fn frame_bytes(report: &PlansReport) -> usize {
    agent_envelope_frame(&AgentEnvelope {
        kind: plans_kind(),
        seq: u64::MAX,
        payload: plans_payload(report),
        signature: longest_signature(),
    })
    .to_text()
    .len()
}

/// A full snapshot of the largest plans: every plan ID at its longest,
/// every time at its latest, a last success included, and 3 plans past the
/// cap left out.
fn largest_plans() -> PlansReport {
    let longest = |n: usize| format!("{}{n:02}", "p".repeat(62));
    let last = LastRun {
        at: EpochSeconds::from_seconds(latest()),
        outcome: LastRunOutcome::SucceededWithWarnings,
    };
    let plans = (0..MAX_PLANS_REPORTED)
        .map(|n| ReportedPlan {
            last_success: Some(EpochSeconds::from_seconds(latest())),
            ..plan(&longest(n), Some(last), Some(latest()))
        })
        .collect();
    PlansReport::from_parts(plans, 3).unwrap()
}

/// `report`'s first `kept` plans, the others counted as left out.
fn first(report: &PlansReport, kept: usize) -> PlansReport {
    let others = u64::try_from(report.plans().len() - kept).unwrap();
    PlansReport::from_parts(report.plans()[..kept].to_vec(), report.left_out() + others).unwrap()
}

/// A snapshot whose frame would pass the limit keeps its first plans, in
/// the configuration's order, while the frame fits, and counts each plan
/// it leaves out with those past the cap (#1698).
#[test]
fn plans_past_one_frame_are_left_out_from_the_last_and_counted() {
    let largest = largest_plans();
    for kept in [MAX_PLANS_REPORTED, 10, 1, 0] {
        let fits = first(&largest, kept);
        let limit = frame_bytes(&fits);
        let sent = plans_within(largest.clone(), limit);
        assert_eq!(sent, fits, "a limit of {limit} bytes");
        assert!(frame_bytes(&sent) <= limit);
    }
    for kept in [MAX_PLANS_REPORTED, 10, 1] {
        let limit = frame_bytes(&first(&largest, kept)) - 1;
        assert_eq!(
            plans_within(largest.clone(), limit),
            first(&largest, kept - 1),
            "a limit of {limit} bytes"
        );
    }
    assert_eq!(plans_within(largest.clone(), 0), first(&largest, 0));
}

/// In the frame the sync sends, the largest snapshot goes whole, and so
/// does a small one.
#[test]
fn the_largest_snapshot_goes_whole_in_the_frame_the_sync_sends() {
    assert_eq!(plans_in_one_frame(largest_plans()), largest_plans());
    assert_eq!(plans_in_one_frame(report()), report());
}

/// `report` with every plan telling that it becomes overdue at the latest
/// time a machine can send.
fn overdue_at_the_latest(report: &PlansReport) -> PlansReport {
    let plans = report
        .plans()
        .iter()
        .cloned()
        .map(|plan| ReportedPlan {
            overdue: Some(OverdueAt::At(EpochSeconds::from_seconds(latest()))),
            ..plan
        })
        .collect();
    PlansReport::from_parts(plans, report.left_out()).unwrap()
}

/// Each plan's overdue instant takes some of the frame (decision 198,
/// §7.2): of the largest plans, 14 go in one frame and the rest are left
/// out and counted; 16 plans whose IDs are 40 characters long all go.
#[test]
fn plans_telling_when_they_become_overdue_fit_one_frame_as_the_design_says() {
    let largest = overdue_at_the_latest(&largest_plans());
    assert_eq!(plans_in_one_frame(largest.clone()), first(&largest, 14));
    let forty = largest
        .plans()
        .iter()
        .zip(0_usize..)
        .map(|(plan, n)| ReportedPlan {
            plan: PlanId::parse(&format!("{}{n:02}", "p".repeat(38))).unwrap(),
            ..plan.clone()
        })
        .collect();
    let forty = PlansReport::from_parts(forty, 3).unwrap();
    assert_eq!(plans_in_one_frame(forty.clone()), forty);
}

#[test]
fn a_snapshot_with_too_many_plans_or_a_field_that_isnt_one_is_refused() {
    let names: Vec<String> = (0..=MAX_PLANS_REPORTED).map(|n| format!("p{n}")).collect();
    let too_many = names
        .iter()
        .map(|name| format!(r#"{{"plan":"{name}"}}"#))
        .collect::<Vec<_>>()
        .join(",");
    let refused = [
        format!(r#"{{"plans":[{too_many}],"left_out":0}}"#),
        r#"{"plans":[{"plan":"Not A Slug"}],"left_out":0}"#.to_owned(),
        r#"{"plans":[{"plan":"home","last":{"at":1,"outcome":"exploded"}}],"left_out":0}"#
            .to_owned(),
        r#"{"plans":[]}"#.to_owned(),
        r#"{"plans":[],"left_out":9223372036854775808}"#.to_owned(),
        r#"{"plans":[{"plan":"home","next":9223372036854775808}],"left_out":0}"#.to_owned(),
        r#"{"plans":[{"plan":"home","ok":9223372036854775808}],"left_out":0}"#
            .to_owned(),
        r#"{"plans":[{"plan":"home","ok":-1}],"left_out":0}"#.to_owned(),
        r#"{"plans":[{"plan":"home","last":{"at":9223372036854775808,"outcome":"failed"}}],"left_out":0}"#
            .to_owned(),
        // Past the last second a timestamp holds, in year 9999.
        r#"{"plans":[{"plan":"home","next":253402300800}],"left_out":0}"#.to_owned(),
        r#"{"plans":[{"plan":"home","ok":253402300800}],"left_out":0}"#.to_owned(),
        r#"{"plans":[{"plan":"home","last":{"at":253402300800,"outcome":"failed"}}],"left_out":0}"#
            .to_owned(),
    ];
    for text in refused {
        assert_eq!(read_plans(text.as_bytes()), Err(WireRefused), "{text}");
    }
}

/// A plan with a schedule tells when it becomes overdue, and one whose
/// schedule has no moment left tells `null`, so the hub tells both from a
/// plan without a schedule, which tells nothing; a machine before decision
/// 198 tells nothing either, so its plans read as telling none.
#[test]
fn a_snapshot_tells_when_each_scheduled_plan_becomes_overdue() {
    let report = PlansReport::from_parts(
        vec![
            ReportedPlan {
                overdue: Some(OverdueAt::At(EpochSeconds::from_seconds(1_800_007_200))),
                ..plan("home", None, Some(1_800_003_600))
            },
            ReportedPlan {
                overdue: Some(OverdueAt::Never),
                ..plan("photos", None, None)
            },
            plan("docs", None, None),
        ],
        0,
    )
    .unwrap();
    let bytes = plans_payload(&report);
    assert_eq!(
        String::from_utf8(bytes.clone()).unwrap(),
        concat!(
            r#"{"plans":[{"plan":"home","next":1800003600,"overdue":1800007200},"#,
            r#"{"plan":"photos","overdue":null},{"plan":"docs"}],"left_out":0}"#
        )
    );
    assert_eq!(read_plans(&bytes), Ok(report));
    let older = r#"{"plans":[{"plan":"home","next":1800003600}],"left_out":0}"#;
    assert_eq!(
        read_plans(older.as_bytes())
            .unwrap()
            .plans()
            .first()
            .map(|plan| plan.overdue),
        Some(None)
    );
}

/// An overdue instant past `i64::MAX`, which the hub's store can't hold,
/// past year 9999, which no timestamp holds, or that isn't a number,
/// refuses the snapshot.
#[test]
fn a_snapshot_whose_overdue_instant_isnt_one_is_refused() {
    for overdue in [
        "9223372036854775808",
        "253402300800",
        "-1",
        r#""soon""#,
        "{}",
    ] {
        let text = format!(r#"{{"plans":[{{"plan":"home","overdue":{overdue}}}],"left_out":0}}"#);
        assert_eq!(read_plans(text.as_bytes()), Err(WireRefused), "{text}");
    }
}

fn skips(alias: &str, kind: ScheduledMaintenance, reason: SkipReason, at: u64) -> ReportedSkips {
    ReportedSkips {
        repository: RepositoryAlias::parse(alias).unwrap(),
        kind,
        reason,
        skipped_at: EpochSeconds::from_seconds(at),
    }
}

/// A report telling its repositories' runs skipped in a row (decision 184,
/// point 6): each by its alias, its kind and reason by their codes, and
/// when the newest was skipped.
fn report_with_skips() -> PlansReport {
    report().with_skipped(vec![
        skips(
            "nas",
            ScheduledMaintenance::Check,
            SkipReason::OnBattery,
            1_799_000_000,
        ),
        skips(
            "nas",
            ScheduledMaintenance::Prune,
            SkipReason::HeldByBackups,
            1_799_100_000,
        ),
        skips(
            "usb",
            ScheduledMaintenance::Prune,
            SkipReason::RunGoing,
            1_799_200_000,
        ),
    ])
}

#[test]
fn a_snapshot_with_skips_in_a_row_reads_back_as_it_was_written() {
    let bytes = plans_payload(&report_with_skips());
    assert_eq!(
        String::from_utf8(bytes.clone()).unwrap(),
        concat!(
            r#"{"plans":[{"plan":"home","last":{"at":1800000000,"outcome":"running"},"#,
            r#""ok":1799990000,"next":1800003600},{"plan":"photos"}],"left_out":3,"#,
            r#""skipped":[{"repo":"nas","kind":"check","reason":"on-battery","at":1799000000},"#,
            r#"{"repo":"nas","kind":"prune","reason":"held-by-backups","at":1799100000},"#,
            r#"{"repo":"usb","kind":"prune","reason":"run-going","at":1799200000}]}"#
        )
    );
    assert_eq!(read_plans(&bytes), Ok(report_with_skips()));
}

/// The plans snapshot as a hub before decision 184's slice 3 reads it: no
/// `skipped`, and no refusal of a field it doesn't know.
#[derive(serde::Deserialize)]
struct BeforeSkips {
    plans: Vec<PlanPayload>,
    left_out: u64,
}

/// A snapshot telling no skips is written as a release before them wrote
/// it, and one telling some reads, past them, on a hub before them.
#[test]
fn skips_in_a_row_leave_a_snapshot_as_an_older_hub_reads_it() {
    let bytes = plans_payload(&report_with_skips());
    let before: BeforeSkips = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(before.plans.len(), 2);
    assert_eq!(before.left_out, 3);

    let none = String::from_utf8(plans_payload(&report().with_skipped(Vec::new()))).unwrap();
    assert!(!none.contains("skipped"), "{none}");
}

/// The largest skips the cap allows: each alias at its longest, the longest
/// reason and the latest time.
fn largest_skips() -> Vec<ReportedSkips> {
    (0..MAX_SKIPS_REPORTED)
        .map(|n| {
            skips(
                &format!("{}{n:02}", "r".repeat(62)),
                ScheduledMaintenance::Prune,
                SkipReason::HeldByBackups,
                latest(),
            )
        })
        .collect()
}

/// The skips go whole in the frame the sync sends, at their largest
/// beside the largest plans, which are left out from the last until the
/// frame fits, and counted (#1698); alone, they leave room to spare.
#[test]
fn the_largest_skips_go_whole_in_one_frame_and_plans_make_room() {
    let crowded = largest_plans().with_skipped(largest_skips());
    let sent = plans_in_one_frame(crowded.clone());
    assert_eq!(sent.skipped(), largest_skips().as_slice());
    assert!(frame_bytes(&sent) <= MAX_FRAME_BYTES);
    let kept = sent.plans().len();
    assert!(kept < MAX_PLANS_REPORTED, "{kept} plans kept");
    assert_eq!(
        sent,
        first(&largest_plans(), kept).with_skipped(largest_skips())
    );
    let alone = first(&largest_plans(), 0).with_skipped(largest_skips());
    assert!(
        frame_bytes(&alone) <= MAX_FRAME_BYTES / 2,
        "{} bytes",
        frame_bytes(&alone)
    );
    assert_eq!(read_plans(&plans_payload(&sent)), Ok(sent));
}

#[test]
fn a_snapshot_with_too_many_skips_or_one_that_isnt_one_is_refused() {
    let one = |skip: &str| format!(r#"{{"plans":[],"left_out":0,"skipped":[{skip}]}}"#);
    let too_many = (0..=MAX_SKIPS_REPORTED)
        .map(|n| format!(r#"{{"repo":"r{n}","kind":"prune","reason":"run-going","at":1}}"#))
        .collect::<Vec<_>>()
        .join(",");
    let refused = [
        one(&too_many),
        one(r#"{"repo":"Not A Slug","kind":"prune","reason":"run-going","at":1}"#),
        one(r#"{"repo":"","kind":"prune","reason":"run-going","at":1}"#),
        one(r#"{"repo":"nas","kind":"forget","reason":"run-going","at":1}"#),
        one(r#"{"repo":"nas","kind":"prune","reason":"tired","at":1}"#),
        one(r#"{"repo":"nas","kind":"prune","reason":"run-going","at":253402300800}"#),
        one(r#"{"repo":"nas","kind":"prune","reason":"run-going","at":9223372036854775808}"#),
        one(r#"{"repo":"nas","kind":"prune","reason":"run-going"}"#),
        one(r#"{"repo":"nas","reason":"run-going","at":1}"#),
        r#"{"plans":[],"left_out":0,"skipped":{}}"#.to_owned(),
    ];
    for text in refused {
        assert_eq!(read_plans(text.as_bytes()), Err(WireRefused), "{text}");
    }
}

#[test]
fn the_hubs_answer_to_plans_reads_back() {
    let bytes = plans_ack_payload();
    assert_eq!(bytes, b"{}");
    assert_eq!(read_plans_ack(&bytes), Ok(()));
    for refused in [&b"null"[..], b"{\"seq\":1}"] {
        assert_eq!(read_plans_ack(refused), Err(WireRefused));
    }
}

fn progress() -> ReportedProgress {
    ReportedProgress {
        op_id: OperationId::from_uuid(Uuid::from_u128(7)),
        step: Some(WireName::parse("backing-up").unwrap()),
        unit: WireName::parse("bytes").unwrap(),
        current: 512,
        total: Some(2048),
        at: EpochSeconds::from_seconds(1_800_000_000),
    }
}

#[test]
fn a_progress_reads_back_as_it_was_written() {
    let bytes = progress_payload(&progress());
    assert_eq!(
        String::from_utf8(bytes.clone()).unwrap(),
        concat!(
            r#"{"op_id":"00000000-0000-0000-0000-000000000007","step":"backing-up","#,
            r#""unit":"bytes","current":512,"total":2048,"at":1800000000}"#
        )
    );
    assert_eq!(read_progress(&bytes), Ok(progress()));
    let bare = ReportedProgress {
        step: None,
        total: None,
        ..progress()
    };
    assert_eq!(read_progress(&progress_payload(&bare)), Ok(bare));
    let last_second = ReportedProgress {
        at: EpochSeconds::from_seconds(latest()),
        ..progress()
    };
    assert_eq!(
        read_progress(&progress_payload(&last_second)),
        Ok(last_second)
    );
}

#[test]
fn a_progress_with_a_field_that_isnt_one_is_refused() {
    let refused = [
        r#"{"op_id":"seven","unit":"bytes","current":1,"at":1}"#,
        r#"{"op_id":"00000000-0000-0000-0000-000000000007","unit":"","current":1,"at":1}"#,
        r#"{"op_id":"00000000-0000-0000-0000-000000000007","step":"","unit":"bytes","current":1,"at":1}"#,
        r#"{"op_id":"00000000-0000-0000-0000-000000000007","unit":"bytes","at":1}"#,
        r#"{"op_id":"00000000-0000-0000-0000-000000000007","unit":"bytes","current":9223372036854775808,"at":1}"#,
        r#"{"op_id":"00000000-0000-0000-0000-000000000007","unit":"bytes","current":1,"total":9223372036854775808,"at":1}"#,
        r#"{"op_id":"00000000-0000-0000-0000-000000000007","unit":"bytes","current":1,"at":9223372036854775808}"#,
        r#"{"op_id":"00000000-0000-0000-0000-000000000007","unit":"bytes","current":1,"at":253402300800}"#,
    ];
    for text in refused {
        assert_eq!(read_progress(text.as_bytes()), Err(WireRefused), "{text}");
    }
}

fn repository(byte: u8) -> RepositoryId {
    RepositoryId::parse(&format!("{byte:02x}").repeat(32)).unwrap()
}

fn running(n: u128, repository: Option<RepositoryId>) -> RunningBackup {
    RunningBackup {
        op_id: OperationId::from_uuid(Uuid::from_u128(n)),
        repository,
    }
}

/// A heartbeat says the backups the machine runs, each with its repository
/// when it knows it, and one that can't tell leaves the list out (§16,
/// decision 166).
#[test]
fn a_heartbeat_reads_back_the_backups_it_names_or_that_it_cant_tell() {
    let named = [running(7, Some(repository(1))), running(8, None)];
    let bytes = heartbeat_payload(Some(&named));
    assert_eq!(
        String::from_utf8(bytes.clone()).unwrap(),
        format!(
            r#"{{"running_ops":[{{"op_id":"00000000-0000-0000-0000-000000000007","kind":"backup","repo_id":"{}"}},{{"op_id":"00000000-0000-0000-0000-000000000008","kind":"backup"}}]}}"#,
            "01".repeat(32)
        )
    );
    assert_eq!(read_heartbeat(&bytes), Ok(Some(named.to_vec())));
    assert_eq!(
        read_heartbeat(&heartbeat_payload(Some(&[]))),
        Ok(Some(Vec::new()))
    );
    assert_eq!(heartbeat_payload(None), b"{}");
    assert_eq!(
        read_heartbeat(b"{}"),
        Ok(None),
        "unknown, never nothing running"
    );
}

#[test]
fn a_heartbeat_passes_over_an_operation_of_another_kind() {
    let text = format!(
        r#"{{"running_ops":[{{"op_id":"00000000-0000-0000-0000-000000000007","kind":"restore","repo_id":"{}"}}]}}"#,
        "01".repeat(32)
    );
    assert_eq!(read_heartbeat(text.as_bytes()), Ok(Some(Vec::new())));
}

#[test]
fn a_heartbeat_with_too_many_operations_or_an_id_that_isnt_one_is_refused() {
    let op = |n: usize| format!(r#"{{"op_id":"00000000-0000-0000-0000-{n:012}","kind":"backup"}}"#);
    let too_many = (0..=MAX_RUNNING_BACKUPS)
        .map(op)
        .collect::<Vec<_>>()
        .join(",");
    let refused = [
        format!(r#"{{"running_ops":[{too_many}]}}"#),
        r#"{"running_ops":[{"op_id":"seven","kind":"backup"}]}"#.to_owned(),
        r#"{"running_ops":[{"op_id":"00000000-0000-0000-0000-000000000007","kind":"backup","repo_id":"short"}]}"#.to_owned(),
        r#"{"running_ops":[{"op_id":"00000000-0000-0000-0000-000000000007"}]}"#.to_owned(),
    ];
    for text in refused {
        assert_eq!(read_heartbeat(text.as_bytes()), Err(WireRefused), "{text}");
    }
}

/// The hub's answer names the repositories whose prune it holds, and one
/// that can't tell leaves the list out.
#[test]
fn the_hubs_answer_to_a_heartbeat_reads_back_the_prunes_it_holds() {
    let held = [repository(1), repository(2)];
    let bytes = heartbeat_ack_payload(Some(&held));
    assert_eq!(
        String::from_utf8(bytes.clone()).unwrap(),
        format!(
            r#"{{"prune_held":["{}","{}"]}}"#,
            "01".repeat(32),
            "02".repeat(32)
        )
    );
    assert_eq!(read_heartbeat_ack(&bytes), Ok(Some(held.to_vec())));
    assert_eq!(heartbeat_ack_payload(None), b"{}");
    assert_eq!(
        read_heartbeat_ack(b"{}"),
        Ok(None),
        "unknown holds every prune"
    );
    let too_many = (0..=MAX_RUNNING_BACKUPS)
        .map(|n| format!(r#""{}""#, format!("{n:02x}").repeat(32)))
        .collect::<Vec<_>>()
        .join(",");
    for text in [
        format!(r#"{{"prune_held":[{too_many}]}}"#),
        r#"{"prune_held":["short"]}"#.to_owned(),
    ] {
        assert_eq!(
            read_heartbeat_ack(text.as_bytes()),
            Err(WireRefused),
            "{text}"
        );
    }
}

/// The longest heartbeat and the longest answer each fit one frame.
#[test]
fn the_longest_heartbeat_and_answer_fit_one_frame() {
    let named: Vec<_> = (0..MAX_RUNNING_BACKUPS)
        .map(|n| running(u128::MAX - n as u128, Some(repository(0xff))))
        .collect();
    let payload = heartbeat_payload(Some(&named));
    assert_eq!(read_heartbeat(&payload), Ok(Some(named)));
    let heartbeat = agent_envelope_frame(&AgentEnvelope {
        kind: heartbeat_kind(),
        seq: u64::MAX,
        payload,
        signature: longest_signature(),
    })
    .to_text();
    assert!(
        heartbeat.len() <= MAX_FRAME_BYTES,
        "{} bytes",
        heartbeat.len()
    );
    let held: Vec<_> = (0..MAX_RUNNING_BACKUPS)
        .map(|n| repository(u8::try_from(n).unwrap()))
        .collect();
    assert_eq!(
        read_heartbeat_ack(&heartbeat_ack_payload(Some(&held))),
        Ok(Some(held.clone()))
    );
    let answer = hub_envelope_frame(&HubEnvelope {
        kind: heartbeat_ack_kind(),
        seq: u64::MAX,
        expires_at: EpochSeconds::from_seconds(latest()),
        payload: heartbeat_ack_payload(Some(&held)),
        signature: longest_signature(),
    })
    .to_text();
    assert!(answer.len() <= MAX_FRAME_BYTES, "{} bytes", answer.len());
}

fn relayed(alias: &str, id: Option<&str>, condition: RepositoryCondition) -> RepositoryAttention {
    RepositoryAttention {
        repository: RepositoryAlias::parse(alias).unwrap(),
        id: id.map(|id| RepositoryId::parse(id).unwrap()),
        condition,
        clears_here: id.is_some(),
    }
}

/// A report relaying its repositories' conditions (decision 231; #2235):
/// one whose entry records an ID and one whose entry doesn't, of 3 in all.
fn report_with_conditions() -> PlansReport {
    report()
        .with_conditions_parts(
            vec![
                relayed(
                    "nas",
                    Some(&"a".repeat(64)),
                    RepositoryCondition::PacksMissing,
                ),
                relayed("usb", None, RepositoryCondition::IndexIncomplete),
            ],
            3,
        )
        .unwrap()
}

#[test]
fn a_snapshot_with_conditions_reads_back_as_it_was_written() {
    let bytes = plans_payload(&report_with_conditions());
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(
        text.ends_with(concat!(
            r#""left_out":3,"repos":[{"repo":"nas","id":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"#,
            r#"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","condition":"packs-missing","here":true},"#,
            r#"{"repo":"usb","condition":"index-incomplete","here":false}],"repos_total":3}"#,
        )),
        "{text}"
    );
    assert_eq!(read_plans(&bytes), Ok(report_with_conditions()));
}

/// A machine with no condition writes its snapshot as a release before
/// conditions did, and a hub reads a snapshot from such a release as
/// relaying none; a hub before them reads past them.
#[test]
fn a_snapshot_without_conditions_reads_as_relaying_none_and_an_older_hub_reads_past_them() {
    let none = plans_payload(&report().with_conditions(Vec::new()));
    let text = String::from_utf8(none.clone()).unwrap();
    assert!(!text.contains("repos"), "{text}");
    let read = read_plans(&none).unwrap();
    assert_eq!(read.conditions(), []);
    assert_eq!(read.conditions_left_out(), 0);

    let bytes = plans_payload(&report_with_conditions());
    let before: BeforeSkips = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(before.plans.len(), 2);
    assert_eq!(before.left_out, 3);
}

/// A condition this build doesn't know, from a machine of a later release,
/// is counted among those left out, never dropped from the count: the hub
/// still counts the machine as needing attention for it (I11).
#[test]
fn a_condition_this_build_doesnt_know_is_counted_as_left_out() {
    let text = concat!(
        r#"{"plans":[],"left_out":0,"repos":[{"repo":"nas","condition":"pruned-later","here":true},"#,
        r#"{"repo":"usb","condition":"packs-missing","here":false}],"repos_total":2}"#,
    );
    let read = read_plans(text.as_bytes()).unwrap();
    assert_eq!(
        read.conditions(),
        [relayed("usb", None, RepositoryCondition::PacksMissing)]
    );
    assert_eq!(read.conditions_left_out(), 1);
}

#[test]
fn a_snapshot_with_too_many_conditions_or_one_that_isnt_one_is_refused() {
    let with = |repos: &str, total: u64| {
        format!(r#"{{"plans":[],"left_out":0,"repos":[{repos}],"repos_total":{total}}}"#)
    };
    let too_many = (0..=MAX_CONDITIONS_REPORTED)
        .map(|n| format!(r#"{{"repo":"r{n}","condition":"packs-missing","here":true}}"#))
        .collect::<Vec<_>>()
        .join(",");
    let nas = r#"{"repo":"nas","condition":"packs-missing","here":true}"#;
    let refused = [
        with(&too_many, 9),
        with(nas, 0),
        with(&format!("{nas},{nas}"), 1),
        with(
            r#"{"repo":"Not A Slug","condition":"packs-missing","here":true}"#,
            1,
        ),
        with(
            r#"{"repo":"nas","id":"not-an-id","condition":"packs-missing","here":true}"#,
            1,
        ),
        with(r#"{"repo":"nas","condition":"packs-missing"}"#, 1),
        with(r#"{"condition":"packs-missing","here":true}"#, 1),
        with(nas, 9_223_372_036_854_775_808),
        with(
            r#"{"repo":"nas","condition":"pruned-later","here":true}"#,
            0,
        ),
        with(
            &(0..=MAX_CONDITIONS_REPORTED)
                .map(|n| format!(r#"{{"repo":"r{n}","condition":"pruned-later","here":true}}"#))
                .collect::<Vec<_>>()
                .join(","),
            9,
        ),
        r#"{"plans":[],"left_out":0,"repos":{},"repos_total":1}"#.to_owned(),
    ];
    for text in refused {
        assert_eq!(read_plans(text.as_bytes()), Err(WireRefused), "{text}");
    }
}

/// The largest conditions the cap allows: each alias at its longest, with
/// an ID, the longest condition's name, and the most a hub's store counts.
fn largest_conditions() -> PlansReport {
    first(&largest_plans(), MAX_PLANS_REPORTED)
        .with_skipped(largest_skips())
        .with_conditions_parts(
            (0..MAX_CONDITIONS_REPORTED)
                .map(|n| {
                    relayed(
                        &format!("{}{n:02}", "r".repeat(62)),
                        Some(&"f".repeat(64)),
                        RepositoryCondition::IndexIncomplete,
                    )
                })
                .collect(),
            i64::MAX.unsigned_abs(),
        )
        .unwrap()
}

/// The conditions go whole in the frame the sync sends, at their largest
/// beside the largest plans and skips, which plans make room for.
#[test]
fn the_largest_conditions_go_whole_in_one_frame_and_plans_make_room() {
    let crowded = largest_conditions();
    let sent = plans_in_one_frame(crowded.clone());
    assert_eq!(sent.conditions(), crowded.conditions());
    assert_eq!(sent.conditions_left_out(), crowded.conditions_left_out());
    assert_eq!(sent.skipped(), largest_skips().as_slice());
    assert!(frame_bytes(&sent) <= MAX_FRAME_BYTES);
    assert!(sent.plans().len() < MAX_PLANS_REPORTED);
    let mut alone = crowded;
    while alone.leave_out_last() {}
    assert!(
        frame_bytes(&alone) <= MAX_FRAME_BYTES / 2,
        "{} bytes",
        frame_bytes(&alone)
    );
    assert_eq!(read_plans(&plans_payload(&sent)), Ok(sent));
}

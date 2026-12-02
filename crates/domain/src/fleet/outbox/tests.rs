use super::*;

fn seq(number: u64) -> ReportSeq {
    ReportSeq::new(number).unwrap()
}

fn report(happening: Happening) -> AgentReport {
    AgentReport {
        op_id: OperationId::from_uuid(Uuid::from_u128(1)),
        happening,
        at: EpochSeconds::from_seconds(1_800_000_000),
        warnings: WarningCounts::none(),
    }
}

fn start() -> AgentReport {
    report(Happening::Started)
}

fn failure() -> AgentReport {
    report(Happening::Failed {
        code: WireName::parse("engine-failed").unwrap(),
        words: FailureWords::none(),
    })
}

const EPOCH: OutboxEpoch = OutboxEpoch::from_uuid(Uuid::from_u128(7));

fn of(op: u128, happening: Happening) -> AgentReport {
    AgentReport {
        op_id: OperationId::from_uuid(Uuid::from_u128(op)),
        ..report(happening)
    }
}

/// A report at a place the hub took is the one taken, sent again, when the
/// hub holds that operation's happening there, however its time or a
/// failure's code reads; or, holding no report at the place, when it holds
/// that report anywhere (#1513). Another report at the place, or one the
/// hub holds nowhere, diverges: the outbox gave the place again (#1387,
/// decision 177).
#[test]
fn a_report_at_a_taken_place_diverges_unless_it_is_the_one_taken() {
    let sent = of(1, Happening::Succeeded);
    assert!(!diverges(&sent, Some(&sent), false));
    let later = AgentReport {
        at: EpochSeconds::from_seconds(1_900_000_000),
        ..sent.clone()
    };
    assert!(!diverges(&sent, Some(&later), false));
    let other_code = report(Happening::Failed {
        code: WireName::parse("hook-failed").unwrap(),
        words: FailureWords::none(),
    });
    assert!(!diverges(&failure(), Some(&other_code), false));
    assert!(diverges(&sent, Some(&of(2, Happening::Succeeded)), true));
    assert!(diverges(&sent, Some(&of(1, Happening::Started)), true));
    assert!(diverges(&sent, Some(&of(1, Happening::Canceled)), false));
    assert!(!diverges(&sent, None, true));
    assert!(diverges(&sent, None, false));
}

#[test]
fn places_count_up_from_one_and_stop_at_the_last_number() {
    assert_eq!(ReportSeq::FIRST.get(), 1);
    assert_eq!(ReportSeq::new(0), None);
    assert_eq!(ReportSeq::FIRST.next(), Some(seq(2)));
    assert_eq!(seq(41).next(), Some(seq(42)));
    assert_eq!(seq(u64::MAX).next(), None);
}

#[test]
fn only_an_end_is_kept_however_full_the_outbox_is() {
    assert!(!start().kept());
    assert!(report(Happening::Succeeded).kept());
    assert!(failure().kept());
}

#[test]
fn a_report_is_appended_while_the_outbox_has_room() {
    let below = MAX_OUTBOX_REPORTS - 1;
    assert_eq!(
        admit(below, Some(seq(1)), Some(seq(9))),
        OutboxAdmission::Append
    );
    assert_eq!(admit(0, None, Some(seq(1))), OutboxAdmission::Append);
}

#[test]
fn a_full_outbox_gives_up_its_oldest_start_for_any_report() {
    assert_eq!(
        admit(MAX_OUTBOX_REPORTS, Some(seq(3)), Some(seq(9))),
        OutboxAdmission::EvictThenAppend(seq(3))
    );
}

#[test]
fn an_outbox_full_of_ends_refuses_rather_than_give_one_up() {
    assert_eq!(
        admit(MAX_OUTBOX_REPORTS, None, Some(seq(9))),
        OutboxAdmission::Refuse
    );
}

#[test]
fn an_outbox_out_of_numbers_refuses_every_report() {
    assert_eq!(admit(0, None, None), OutboxAdmission::Refuse);
    assert_eq!(
        admit(MAX_OUTBOX_REPORTS, Some(seq(1)), None),
        OutboxAdmission::Refuse
    );
}

#[test]
fn an_ack_of_a_report_sent_on_the_connection_is_taken() {
    let sent = Some(seq(5));
    for through in [1, 4, 5] {
        let ack = Ack {
            epoch: EPOCH,
            seq: seq(through),
        };
        assert_eq!(check_ack(EPOCH, sent, ack), Ok(()));
    }
}

#[test]
fn an_ack_past_what_was_sent_or_of_another_epoch_is_refused() {
    let ahead = Ack {
        epoch: EPOCH,
        seq: seq(6),
    };
    assert_eq!(
        check_ack(EPOCH, Some(seq(5)), ahead),
        Err(AckRefused::NotSent)
    );
    let first = Ack {
        epoch: EPOCH,
        seq: seq(1),
    };
    assert_eq!(check_ack(EPOCH, None, first), Err(AckRefused::NotSent));
    let other = Ack {
        epoch: OutboxEpoch::from_uuid(Uuid::from_u128(8)),
        seq: seq(1),
    };
    assert_eq!(
        check_ack(EPOCH, Some(seq(5)), other),
        Err(AckRefused::OtherEpoch)
    );
}

#[test]
fn the_hub_takes_a_report_past_the_last_it_took_once() {
    assert_eq!(ingest(None, seq(1)), Ingest::New);
    assert_eq!(ingest(None, seq(9)), Ingest::New);
    assert_eq!(ingest(Some(seq(3)), seq(4)), Ingest::New);
    assert_eq!(ingest(Some(seq(3)), seq(7)), Ingest::New);
    assert_eq!(ingest(Some(seq(3)), seq(3)), Ingest::Duplicate);
    assert_eq!(ingest(Some(seq(3)), seq(1)), Ingest::Duplicate);
}

/// A report sent again lies less than a send window behind the last the
/// hub took: the agent sends at most that many before their
/// acknowledgements. One further behind comes from an agent numbering its
/// reports again from an older place (#1387).
#[test]
fn a_report_a_send_window_behind_the_last_taken_is_behind() {
    let window = u64::try_from(SEND_WINDOW).unwrap();
    let last = seq(window + 1);
    assert_eq!(ingest(Some(last), seq(2)), Ingest::Duplicate);
    assert_eq!(ingest(Some(last), seq(1)), Ingest::Behind);
}

/// An agent starts a new epoch when the hub took the place its outbox
/// gives next, however near or far behind the last taken: the hub took
/// every place up to that one already, and a resend never makes the
/// outbox give a place again (decision 177). Past the last place taken, or
/// of an epoch the hub took nothing of, it goes on.
#[test]
fn an_agent_starts_a_new_epoch_when_the_hub_took_the_place_it_gives_next() {
    assert!(!starts_new_epoch(None, seq(1)));
    assert!(!starts_new_epoch(None, seq(40)));
    assert!(!starts_new_epoch(Some(seq(6)), seq(7)));
    assert!(!starts_new_epoch(Some(seq(6)), seq(90)));
    assert!(starts_new_epoch(Some(seq(6)), seq(6)));
    assert!(starts_new_epoch(Some(seq(6)), seq(5)));
    assert!(starts_new_epoch(Some(seq(6)), seq(1)));
    let last = ReportSeq::new(u64::MAX).unwrap();
    assert!(starts_new_epoch(Some(last), seq(1)));
    assert!(!starts_new_epoch(Some(seq(1)), last));
}

#[test]
fn a_hubs_message_holds_until_its_expiry_on_the_hubs_time() {
    let signed_at = EpochSeconds::from_seconds(1_000);
    let at = EpochSeconds::from_seconds;
    let after = SignedDuration::from_millis;
    assert!(fresh_on_hub_time(signed_at, after(0), at(1_600)));
    assert!(fresh_on_hub_time(signed_at, after(599_999), at(1_600)));
    assert!(!fresh_on_hub_time(signed_at, after(600_000), at(1_600)));
    assert!(!fresh_on_hub_time(signed_at, after(0), at(1_000)));
    assert!(fresh_on_hub_time(signed_at, after(0), at(1_900)));
    assert!(
        !fresh_on_hub_time(signed_at, after(0), at(1_901)),
        "further ahead than a hub signs"
    );
    assert!(fresh_on_hub_time(signed_at, after(10_000), at(1_910)));
    assert!(
        fresh_on_hub_time(signed_at, after(-5_000), at(1_900)),
        "a monotonic clock read backwards counts as no time"
    );
}

fn name(text: &str) -> WireName {
    WireName::parse(text).unwrap()
}

fn counted(counts: &WarningCounts) -> Vec<(&str, u64)> {
    counts
        .counts()
        .iter()
        .map(|count| (count.code.as_str(), count.count.get()))
        .collect()
}

/// The engine's words are cut to 1 KiB at a character boundary, never
/// inside one, and empty words are none (decision 187).
#[test]
fn a_failures_detail_is_cut_to_1_kib_at_a_character_boundary() {
    assert_eq!(FailureDetail::cut(""), None);
    assert_eq!(FailureDetail::cut("exit 3").unwrap().as_str(), "exit 3");
    let whole = "a".repeat(MAX_FAILURE_DETAIL_BYTES);
    assert_eq!(FailureDetail::cut(&whole).unwrap().as_str(), whole);
    // A three-byte character straddles the limit: it is left out whole.
    let straddling = format!("{}€tail", "a".repeat(MAX_FAILURE_DETAIL_BYTES - 1));
    assert_eq!(
        FailureDetail::cut(&straddling).unwrap().as_str(),
        "a".repeat(MAX_FAILURE_DETAIL_BYTES - 1)
    );
    let detail = FailureDetail::cut("né à").unwrap();
    assert_eq!(detail.shorter(2).unwrap().as_str(), "n");
    assert_eq!(detail.shorter(3).unwrap().as_str(), "né");
    assert_eq!(detail.shorter(0), None);
}

/// The most frequent 16 codes are named, ties by code, a code counted
/// twice adds up, and the warnings of the rest are counted together.
#[test]
fn warnings_keep_the_16_most_frequent_codes_and_count_the_rest() {
    let mut counts: Vec<(WireName, u64)> = (0..20_u64)
        .map(|n| (name(&format!("code-{n:02}")), n + 1))
        .collect();
    counts.push((name("code-00"), 1));
    counts.push((name("tie-b"), 6));
    counts.push((name("tie-a"), 6));
    let warnings = WarningCounts::of(counts);
    let kept = counted(&warnings);
    assert_eq!(kept.len(), MAX_WARNING_CODES);
    assert_eq!(kept[0], ("code-19", 20));
    // Ties by code: code-05 and tie-a are kept, tie-b is left out.
    assert_eq!(kept[MAX_WARNING_CODES - 2], ("code-05", 6));
    assert_eq!(kept[MAX_WARNING_CODES - 1], ("tie-a", 6));
    assert!(!kept.iter().any(|(code, _)| *code == "tie-b"));
    // Left out: tie-b (6), code-04 (5) … code-01 (2), code-00 (1 + 1).
    assert_eq!(warnings.more(), 6 + (2..=5).sum::<u64>() + 2);
    let none = WarningCounts::of([]);
    assert!(none.counts().is_empty() && none.more() == 0);
    assert_eq!(counted(&WarningCounts::of([(name("hook-warning"), 0)])), []);
}

/// Leaving out the last code counts its warnings with the rest.
#[test]
fn leaving_out_the_last_code_counts_it_with_the_rest() {
    let warnings = WarningCounts::of([(name("a"), 3), (name("b"), 1)]);
    let shorter = warnings.without_last();
    assert_eq!(counted(&shorter), [("a", 3)]);
    assert_eq!(shorter.more(), 1);
    let none = shorter.without_last();
    assert_eq!(counted(&none), []);
    assert_eq!(none.more(), 4);
    assert_eq!(none.without_last(), none);
}

/// Counts read back as they were kept; more than 16 codes, or one code
/// twice, isn't a report's.
#[test]
fn counts_read_back_only_as_a_report_holds_them() {
    let count = |code: &str, n: u64| WarningCount {
        code: name(code),
        count: NonZeroU64::new(n).unwrap(),
    };
    let kept = WarningCounts::from_parts(vec![count("a", 3), count("b", 1)], 4).unwrap();
    assert_eq!(counted(&kept), [("a", 3), ("b", 1)]);
    assert_eq!(kept.more(), 4);
    assert_eq!(
        WarningCounts::from_parts(vec![count("a", 3), count("a", 1)], 0),
        None
    );
    let most: Vec<_> = (0..MAX_WARNING_CODES)
        .map(|n| count(&format!("c{n}"), 1))
        .collect();
    let full = WarningCounts::from_parts(most.clone(), 0).unwrap();
    assert_eq!(full.counts(), most.as_slice());
    let many = (0..=MAX_WARNING_CODES)
        .map(|n| count(&format!("c{n}"), 1))
        .collect();
    assert_eq!(WarningCounts::from_parts(many, 0), None);
}

use super::*;

fn mismatch(hot: bool, mark: PackMark, found: Option<u64>) -> PackFinding {
    PackFinding::Mismatch {
        hot,
        mark,
        pack: "5ca1ab1e".to_owned(),
        listed: 4096,
        found,
    }
}

const CODES: [WarningCode; 5] = [
    WarningCode::CheckWarning,
    WarningCode::CheckError,
    WarningCode::CheckPacksUnindexed,
    WarningCode::CheckIndexMismatch,
    WarningCode::CheckPackTimeUnset,
];

/// Each finding reads back from the detail it writes, under its code,
/// and from no other code.
#[test]
fn a_finding_reads_back_from_its_detail_under_its_code_only() {
    for finding in [
        PackFinding::Unindexed { count: 40 },
        mismatch(false, PackMark::None, Some(5000)),
        mismatch(true, PackMark::Delete, Some(0)),
        mismatch(false, PackMark::Recover, None),
        mismatch(true, PackMark::None, None),
        PackFinding::Mismatch {
            hot: false,
            mark: PackMark::Delete,
            pack: "09afcafe".to_owned(),
            listed: 0,
            found: Some(u64::MAX),
        },
        PackFinding::TimeUnset {
            pack: "5ca1ab1e".to_owned(),
        },
    ] {
        let detail = finding.detail();
        assert_eq!(
            PackFinding::parse(finding.code(), &detail),
            Some(finding.clone()),
            "{detail}"
        );
        for other in CODES.into_iter().filter(|code| *code != finding.code()) {
            assert_eq!(PackFinding::parse(other, &detail), None, "{other:?}");
        }
    }
}

#[test]
fn each_finding_travels_under_its_own_code_at_rustics_level() {
    let unindexed = PackFinding::Unindexed { count: 1 };
    assert_eq!(unindexed.code(), WarningCode::CheckPacksUnindexed);
    assert!(!unindexed.is_error());
    let mismatched = mismatch(true, PackMark::None, None);
    assert_eq!(mismatched.code(), WarningCode::CheckIndexMismatch);
    assert!(mismatched.is_error());
    let unset = PackFinding::TimeUnset {
        pack: "5ca1ab1e".to_owned(),
    };
    assert_eq!(unset.code(), WarningCode::CheckPackTimeUnset);
    assert!(unset.is_error());
}

/// The detail is the facts alone: nothing a person reads but the numbers,
/// the kind, the mark and the pack's short ID.
#[test]
fn a_findings_detail_is_its_facts() {
    assert_eq!(PackFinding::Unindexed { count: 40 }.detail(), "40");
    assert_eq!(
        mismatch(false, PackMark::None, Some(5000)).detail(),
        "size none 5ca1ab1e 4096 5000"
    );
    assert_eq!(
        mismatch(true, PackMark::Delete, Some(5000)).detail(),
        "hot-size delete 5ca1ab1e 4096 5000"
    );
    assert_eq!(
        mismatch(false, PackMark::Recover, None).detail(),
        "missing recover 5ca1ab1e 4096"
    );
    assert_eq!(
        mismatch(true, PackMark::None, None).detail(),
        "hot-missing none 5ca1ab1e 4096"
    );
    assert_eq!(
        PackFinding::TimeUnset {
            pack: "5ca1ab1e".to_owned()
        }
        .detail(),
        "5ca1ab1e"
    );
}

/// A detail comes from the operation log or the wire: one that isn't a
/// finding's, such as one a secret's mask changed, is none.
#[test]
fn a_detail_that_isnt_a_findings_is_none() {
    let unindexed = WarningCode::CheckPacksUnindexed;
    let mismatched = WarningCode::CheckIndexMismatch;
    let unset = WarningCode::CheckPackTimeUnset;
    for (code, detail) in [
        (unindexed, ""),
        (unindexed, "forty"),
        (unindexed, "-1"),
        (unindexed, "+40"),
        (unindexed, "40 41"),
        (unindexed, "18446744073709551616"),
        (mismatched, "size none 5ca1ab1e 4096"),
        (mismatched, "size none 5ca1ab1e 4096 5000 6000"),
        (mismatched, "missing none 5ca1ab1e 4096 5000"),
        (mismatched, "missing none 5ca1ab1e"),
        (mismatched, "missing none 5ca1ab1e +4096"),
        (mismatched, "missing 5ca1ab1e 4096"),
        (mismatched, "missing marked 5ca1ab1e 4096"),
        (mismatched, "gone none 5ca1ab1e 4096"),
        (mismatched, "missing none *** 4096"),
        (mismatched, "missing none 5ca1ab1 4096"),
        (mismatched, "missing none 5ca1ab1e0 4096"),
        (mismatched, "missing none 5CA1AB1E 4096"),
        (mismatched, "missing none 5ca1ab1g 4096"),
        (mismatched, "missing none 5ca1ab1e 4k"),
        (mismatched, "size none 5ca1ab1e 4096 lots"),
        (mismatched, "missing none 5ca1ab1é 4096"),
        (unset, ""),
        (unset, "***"),
        (unset, "5ca1ab1e 4096"),
    ] {
        assert_eq!(
            PackFinding::parse(code, detail),
            None,
            "{code:?} {detail:?}"
        );
    }
}

#[test]
fn a_findings_arguments_are_what_its_message_reads_with_sizes_exact() {
    assert_eq!(
        PackFinding::Unindexed { count: 40 }.args(),
        [("count", MsgArg::Count(40))]
    );
    let text = |s: &str| MsgArg::Text(s.to_owned());
    assert_eq!(
        mismatch(true, PackMark::Delete, Some(4103)).args(),
        [
            ("what", text("hot-size")),
            ("mark", text("delete")),
            ("pack", text("5ca1ab1e")),
            ("listed", MsgArg::Count(4096)),
            ("found", MsgArg::Count(4103)),
        ]
    );
    assert_eq!(
        mismatch(false, PackMark::None, None).args(),
        [
            ("what", text("missing")),
            ("mark", text("none")),
            ("pack", text("5ca1ab1e")),
            ("listed", MsgArg::Count(4096)),
            ("found", MsgArg::Count(0)),
        ]
    );
    assert_eq!(
        PackFinding::TimeUnset {
            pack: "5ca1ab1e".to_owned()
        }
        .args(),
        [("pack", text("5ca1ab1e"))]
    );
}

#[test]
fn advice_to_run_a_command_is_left_out_of_rustics_words() {
    for (text, kept) in [
        (
            "pack 5ca1ab1e not referenced in index. Can be a parallel backup job. To repair: 'rustic repair index'.",
            "pack 5ca1ab1e not referenced in index. Can be a parallel backup job.",
        ),
        (
            "hot pack 5ca1ab1e is gone! To repair: 'rustic repair snapshots'. Then prune.",
            "hot pack 5ca1ab1e is gone!",
        ),
        ("To repair: 'rustic repair index'.", ""),
        (
            "pack 5ca1ab1e: No time is set! Run prune to correct this!",
            "pack 5ca1ab1e: No time is set!",
        ),
        (
            "The data may be corrupted.\nPlease check the backend and try again. You can also try to run `rustic check --read-data` to check for corruption. This may take a long time.",
            "The data may be corrupted. Please check the backend and try again. This may take a long time.",
        ),
        (
            "pack 5ca1ab1e: Hash mismatch. Computed hash: 0dd0dd0d",
            "pack 5ca1ab1e: Hash mismatch. Computed hash: 0dd0dd0d",
        ),
        (
            "file \"/home/demo/v1.2.txt\" doesn't have a content",
            "file \"/home/demo/v1.2.txt\" doesn't have a content",
        ),
    ] {
        assert_eq!(without_advice(text), kept, "{text}");
    }
}

/// An error of rustic_core's, written out whole inside a finding, keeps its
/// message alone: not the line that names rustic_core, where to report it,
/// nor its causes.
#[test]
fn an_error_of_rustic_cores_keeps_its_message_alone() {
    let text = "error checking trees : `rustic_core` experienced an error related to `Repository`.\n\nMessage:\nTree ID `abcd1234` not found in index.\nYou can also try to run `rustic check` to check for corruption.\n\nFor more information, see: https://rustic.cli.rs/docs/errors/C001\n\nSome additional details ...\n\nCaused by:\nrestic said no\n";
    assert_eq!(
        without_advice(text),
        "error checking trees : Tree ID `abcd1234` not found in index."
    );
}

fn gap(gap: IndexGap, count: u64, first: &str) -> IndexFinding {
    IndexFinding {
        gap,
        count,
        first: first.to_owned(),
    }
}

/// Each kind of data a check's index doesn't list travels under its own
/// code, one warning per check, its count first and rustic's words after;
/// it reads back from that detail under its code and no other.
#[test]
fn data_the_index_doesnt_list_reads_back_from_its_detail_under_its_code_only() {
    let words = "file \"x: y.bin\" blob 5ca1ab1e is missing in index";
    for (finding, code, detail) in [
        (
            gap(IndexGap::Incomplete, 2, words),
            WarningCode::RepositoryIndexIncomplete,
            format!("2: {words}"),
        ),
        (
            gap(IndexGap::AwaitingRecovery, 40, words),
            WarningCode::RepositoryDataAwaitingRecovery,
            format!("40: {words}"),
        ),
        (
            gap(IndexGap::Incomplete, 1, ""),
            WarningCode::RepositoryIndexIncomplete,
            "1:".to_owned(),
        ),
    ] {
        assert_eq!(finding.code(), code);
        assert_eq!(finding.detail(), detail);
        assert_eq!(
            finding.args(),
            vec![("count", MsgArg::Count(finding.count))]
        );
        assert_eq!(IndexFinding::parse(code, &detail), Some(finding.clone()));
        for other in CODES
            .into_iter()
            .chain([
                WarningCode::RepositoryIndexIncomplete,
                WarningCode::RepositoryDataAwaitingRecovery,
            ])
            .filter(|other| *other != code)
        {
            let read = IndexFinding::parse(other, &detail);
            assert!(
                read.as_ref().is_none_or(|read| read.code() == other),
                "{other:?}"
            );
            assert_ne!(read, Some(finding.clone()), "{other:?}");
        }
    }
}

/// A detail whose count doesn't read, such as one a secret's mask changed,
/// is none; the words after the count may be anything.
#[test]
fn a_detail_whose_count_doesnt_read_is_no_index_finding() {
    let code = WarningCode::RepositoryIndexIncomplete;
    for detail in [
        "", "2", "two: x", "+2: x", "-2: x", "***: x", "2:x", " 2: x",
    ] {
        assert_eq!(IndexFinding::parse(code, detail), None, "{detail:?}");
    }
    assert_eq!(
        IndexFinding::parse(code, "3: a: b: ***"),
        Some(gap(IndexGap::Incomplete, 3, "a: b: ***"))
    );
}

use std::collections::BTreeMap;

use api::{MachineOperationDto, MachineOutcomeDto, MachineWarningDto, MsgArg};
use l10n::Localizer;

use super::{Failure, OperationDetails, details};

fn operation(code: Option<&str>) -> MachineOperationDto {
    MachineOperationDto {
        operation: "018f0000-0000-7000-8000-000000000002".to_owned(),
        started_at: None,
        ended_at: None,
        outcome: if code.is_some() {
            MachineOutcomeDto::Failed
        } else {
            MachineOutcomeDto::Succeeded
        },
        code: code.map(str::to_owned),
        args: BTreeMap::new(),
        detail: None,
        warnings: Vec::new(),
        more_warnings: None,
    }
}

/// The text without the catalog's isolation marks.
fn bare(text: &str) -> String {
    text.replace(['\u{2068}', '\u{2069}'], "")
}

fn said(details: &OperationDetails) -> String {
    match &details.failure {
        Some(Failure::Sentence(sentence)) => bare(&sentence.plain()),
        other => panic!("{other:?}"),
    }
}

/// A machine's failure reads in the sentence its own Operations page says,
/// its arguments in it and the engine's words marked as English (decision
/// 187).
#[test]
fn a_machines_failure_reads_in_its_own_sentence_with_the_engines_words_marked() {
    let localizer = Localizer::new(&[]);
    let mut failed = operation(Some("hook-failed"));
    for (name, value) in [
        ("level", "plan"),
        ("position", "2"),
        ("ended", "exit"),
        ("exit_code", "3"),
    ] {
        failed
            .args
            .insert(name.to_owned(), MsgArg::Text(value.to_owned()));
    }
    let shown = details(&localizer, &failed);
    assert_eq!(
        said(&shown),
        "Hook 2 of the plan's run-before list failed, so Ladderback stopped the operation before \
         it began. It exited with status 3. Check the hook's command, or set its on-failure to \
         warn to go on when it fails."
    );
    let mut failed = operation(Some("operation-failed"));
    failed.detail = Some("no key opens the repository".to_owned());
    let Some(Failure::Sentence(sentence)) = details(&localizer, &failed).failure else {
        panic!("a sentence")
    };
    assert_eq!(
        sentence.detail.as_ref().map(|(words, _)| words.as_str()),
        Some("no key opens the repository")
    );
    assert_eq!(
        bare(&sentence.plain()),
        "The operation failed: no key opens the repository"
    );
}

/// A code the hub doesn't know shows as the code, with a note that the
/// machine runs a newer release; a machine that didn't know its own failure
/// says so in the catalog's words.
#[test]
fn a_code_the_hub_doesnt_know_shows_with_a_newer_release_note() {
    let localizer = Localizer::new(&[]);
    let newer = details(&localizer, &operation(Some("disk-on-fire")));
    let note = said(&newer);
    assert!(note.contains("disk-on-fire"), "{note}");
    assert!(note.contains("newer release"), "{note}");
    let unknown = details(&localizer, &operation(Some("unknown")));
    assert!(
        !said(&unknown).contains("newer release"),
        "{}",
        said(&unknown)
    );
}

/// A machine of a release before decision 187 sends a code alone: one whose
/// sentence needs arguments shows as the code, as before.
#[test]
fn a_code_alone_whose_sentence_needs_arguments_shows_as_the_code() {
    let localizer = Localizer::new(&[]);
    let alone = details(&localizer, &operation(Some("protocol-violated")));
    assert_eq!(
        alone.failure,
        Some(Failure::Code("protocol-violated".to_owned()))
    );
    let bare_code = details(&localizer, &operation(Some("deadline-passed")));
    assert!(matches!(bare_code.failure, Some(Failure::Sentence(_))));
    assert_eq!(details(&localizer, &operation(None)).failure, None);
    let mut told = operation(Some("protocol-violated"));
    told.args
        .insert("transition".to_owned(), MsgArg::Text("start".to_owned()));
    let told = said(&details(&localizer, &told));
    assert!(told.contains("step “start”"), "{told}");
}

/// Each warning code reads in the catalog's words with its count, one the
/// hub doesn't know as its code with a newer-release note, then the
/// warnings of other codes.
#[test]
fn warnings_read_in_the_catalogs_words_with_their_counts() {
    let localizer = Localizer::new(&[]);
    let mut ended = operation(None);
    ended.warnings = vec![
        MachineWarningDto {
            code: "source-unreadable".to_owned(),
            count: 3,
        },
        MachineWarningDto {
            code: "hook-warning".to_owned(),
            count: 1,
        },
        MachineWarningDto {
            code: "disk-on-fire".to_owned(),
            count: 2,
        },
    ];
    ended.more_warnings = Some(4);
    let shown: Vec<String> = details(&localizer, &ended)
        .warnings
        .iter()
        .map(|warning| bare(warning))
        .collect();
    assert_eq!(shown[0], "3 items couldn't be read and were left out");
    assert_eq!(shown[1], "1 hook warning");
    assert!(
        shown[2].starts_with("2 warnings disk-on-fire") && shown[2].contains("newer release"),
        "{}",
        shown[2]
    );
    assert_eq!(shown[3], "4 more warnings of other kinds");
    assert_eq!(shown.len(), 4);
    assert!(details(&localizer, &operation(None)).warnings.is_empty());
    let mut none_more = operation(None);
    none_more.more_warnings = Some(0);
    assert!(details(&localizer, &none_more).warnings.is_empty());
}

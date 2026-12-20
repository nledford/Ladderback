//! Codes and their messages (technical design §8.4, "Errors cross the hexagon
//! as codes"): every code has one message, every code message has a code, a
//! message reads the arguments its code declares, and the codes render.

use std::collections::BTreeSet;

use api::{ArgKind, ArgSpec, ErrorCode, MsgArg, WarningCode};
use l10n::Localizer;
use l10n::catalog::{Catalog, Source};
use l10n::code::{ERRORS, WARNINGS, error_message, warning_message};

use crate::support::catalog::{
    argument_mismatches, codes_without_message, messages_without_code, translation_problems,
};
use crate::support::{english, locale, sample, source_locale, tag};

fn error_wire(code: ErrorCode) -> String {
    serde_json::to_value(code)
        .ok()
        .and_then(|wire| wire.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn warning_wire(code: WarningCode) -> String {
    serde_json::to_value(code)
        .ok()
        .and_then(|wire| wire.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Every code's message ID, errors then warnings.
fn mapped() -> Vec<&'static str> {
    let errors = ERRORS.iter().map(|(_, id)| id.as_str());
    let warnings = WARNINGS.iter().map(|(_, id)| id.as_str());
    errors.chain(warnings).collect()
}

/// A code's arguments, each with a representative value.
fn args_for(declared: &[ArgSpec]) -> Vec<(&'static str, MsgArg)> {
    declared
        .iter()
        .map(|spec| (spec.name, sample(spec.kind)))
        .collect()
}

#[test]
fn a_codes_message_is_named_after_its_wire_name_and_no_message_serves_two_codes() {
    assert!(!ERRORS.is_empty() && !WARNINGS.is_empty());
    for (code, id) in ERRORS {
        assert_eq!(id.as_str(), format!("error-{}", error_wire(*code)));
        assert_eq!(error_message(*code), *id);
    }
    for (code, id) in WARNINGS {
        assert_eq!(id.as_str(), format!("warning-{}", warning_wire(*code)));
        assert_eq!(warning_message(*code), *id);
    }
    let distinct: BTreeSet<&str> = mapped().into_iter().collect();
    assert_eq!(distinct.len(), ERRORS.len() + WARNINGS.len());
}

#[test]
fn every_code_has_a_message_in_the_source_catalog() {
    assert!(!mapped().is_empty());
    let problems = codes_without_message(&source_locale(), &mapped());
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn every_code_message_of_the_source_catalog_has_a_code() {
    assert!(!mapped().is_empty());
    let problems = messages_without_code(&source_locale(), &mapped());
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn every_message_reads_the_arguments_its_code_declares() {
    let source = source_locale();
    assert!(!ERRORS.is_empty());
    let declared = ERRORS
        .iter()
        .map(|(code, id)| (code.args(), id))
        .chain(WARNINGS.iter().map(|(code, id)| (code.args(), id)));
    for (args, id) in declared {
        let message = source
            .messages
            .get(id.as_str())
            .unwrap_or_else(|| panic!("`{}` has a message", id.as_str()));
        let problems = argument_mismatches(id.as_str(), args, message);
        assert!(problems.is_empty(), "{problems:#?}");
    }
}

#[test]
fn a_code_with_no_message_is_reported() {
    let catalog = locale("error-operation-failed = The operation failed.\n");
    let mapped = ["error-operation-failed", "error-deadline-passed"];
    let problems = codes_without_message(&catalog, &mapped);
    assert_eq!(problems.len(), 1, "{problems:#?}");
    assert!(problems[0].contains("error-deadline-passed"));
    assert!(codes_without_message(&catalog, &mapped[..1]).is_empty());
}

#[test]
fn a_message_with_no_code_is_reported() {
    let catalog = locale(
        "error-operation-failed = The operation failed.\n\
         error-forgotten = Nothing renders this.\n\
         warning-forgotten = Nor this.\n\
         plan-run-now = Run now\n",
    );
    let problems = messages_without_code(&catalog, &["error-operation-failed"]);
    assert_eq!(problems.len(), 2, "{problems:#?}");
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("error-forgotten"))
    );
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("warning-forgotten"))
    );
}

#[test]
fn an_argument_mismatch_is_reported() {
    const FILES: ArgSpec = ArgSpec {
        name: "files",
        kind: ArgKind::Count,
        optional: false,
    };
    const PATH: ArgSpec = ArgSpec {
        name: "path",
        kind: ArgKind::Text,
        optional: false,
    };
    const EXIT: ArgSpec = ArgSpec {
        name: "exit_code",
        kind: ArgKind::Text,
        optional: true,
    };
    // (declared, the message, what the report must name; empty for none)
    let cases: [(&[ArgSpec], &str, &str); 14] = [
        (&[FILES], "error-x = { $files } files\n", ""),
        (
            &[FILES],
            "error-x = { NUMBER($files) ->\n    [one] one file\n   *[other] many\n  }\n    .with-detail = { $files }: { $detail }\n",
            "",
        ),
        (&[FILES], "error-x = { $files } of { $total }\n", "total"),
        (&[FILES, PATH], "error-x = { $files } files\n", "path"),
        (&[PATH], "error-x = { NUMBER($path) }\n", "NUMBER"),
        (&[], "error-x = Failed: { $detail }\n", "detail"),
        (
            &[],
            "error-x = Failed.\n    .with-detail = Failed again.\n",
            "detail",
        ),
        (
            &[],
            "error-x = Failed.\n    .with-detail = { $detail } { $other }\n",
            "other",
        ),
        (
            &[EXIT],
            "error-x = { $exit_code ->\n    [none] no exit status\n   *[other] exit status { $exit_code }\n  }\n",
            "",
        ),
        (&[EXIT], "error-x = exit status { $exit_code }\n", "none"),
        // Each text of the message is checked, not only its value.
        (
            &[EXIT],
            "error-x = { $exit_code ->\n    [none] stopped\n   *[other] exit status { $exit_code }\n  }\n    .with-detail = { $exit_code ->\n        [none] stopped\n       *[other] exit status { $exit_code }\n      }: { $detail }\n",
            "",
        ),
        (
            &[EXIT],
            "error-x = { $exit_code ->\n    [none] stopped\n   *[other] exit status { $exit_code }\n  }\n    .with-detail = status { $exit_code }: { $detail }\n",
            "none",
        ),
        // Read outside the select, or in the arm that runs when it is left out.
        (
            &[EXIT],
            "error-x = { $exit_code ->\n    [none] stopped\n   *[other] ended\n  } with { $exit_code }\n",
            "none",
        ),
        (
            &[EXIT],
            "error-x = { $exit_code ->\n    [none] stopped, status { $exit_code }\n   *[other] ended\n  }\n",
            "none",
        ),
    ];
    for (declared, text, culprit) in cases {
        let catalog = locale(text);
        let message = catalog.messages.get("error-x").expect("error-x is defined");
        let problems = argument_mismatches("error-x", declared, message);
        if culprit.is_empty() {
            assert!(problems.is_empty(), "{text:?}: {problems:#?}");
        } else {
            assert_eq!(problems.len(), 1, "{text:?}: {problems:#?}");
            assert!(problems[0].contains(culprit), "{text:?}: {problems:#?}");
        }
    }
    // The detail is the renderer's, so no code may declare it.
    let reserved = ArgSpec {
        name: "detail",
        kind: ArgKind::Text,
        optional: false,
    };
    let catalog = locale("error-x = Failed: { $detail }\n");
    let message = catalog.messages.get("error-x").expect("error-x is defined");
    assert!(!argument_mismatches("error-x", &[reserved], message).is_empty());
}

#[test]
fn every_code_renders_in_english_with_and_without_its_detail() {
    let localizer = english();
    let source = source_locale();
    let detail = "disk full (os error 28)";
    assert!(!ERRORS.is_empty() && !WARNINGS.is_empty());
    let errors = ERRORS.iter().map(|(code, id)| {
        let args = args_for(code.args());
        (
            id,
            localizer.error(*code, &args, None),
            localizer.error(*code, &args, Some(detail)),
        )
    });
    let warnings = WARNINGS.iter().map(|(code, id)| {
        let args = args_for(code.args());
        (
            id,
            localizer.warning(*code, &args, None),
            localizer.warning(*code, &args, Some(detail)),
        )
    });
    for (id, plain, detailed) in errors.chain(warnings) {
        let id = id.as_str();
        for shown in [&plain, &detailed] {
            assert!(shown.problems().is_empty(), "{id}: {:?}", shown.problems());
            assert!(!shown.text().trim().is_empty(), "{id} renders as nothing");
        }
        assert!(
            !plain.text().contains(detail),
            "{id} shows a detail it wasn't given"
        );
        let has_detail_form = source
            .messages
            .get(id)
            .is_some_and(|message| message.attributes.contains_key("with-detail"));
        if has_detail_form {
            assert!(detailed.text().contains(detail), "{id} drops its detail");
        }
    }
}

#[test]
fn an_unknown_code_is_an_unexpected_error_that_keeps_its_detail() {
    // The wire string of an unknown code is discarded when it is read, so the
    // message has no code to show: it says something unexpected happened and
    // leaves the rest to the detail.
    let localizer = english();
    assert!(ErrorCode::Unknown.args().is_empty());
    assert!(WarningCode::Unknown.args().is_empty());
    let detail = "quota exceeded";
    let error = localizer.error(ErrorCode::Unknown, &[], Some(detail));
    let warning = localizer.warning(WarningCode::Unknown, &[], Some(detail));
    for shown in [&error, &warning] {
        assert!(shown.problems().is_empty(), "{:?}", shown.problems());
        assert!(shown.text().contains(detail), "{shown}");
    }
    let bare = localizer.error(ErrorCode::Unknown, &[], None);
    assert!(bare.problems().is_empty());
    assert!(!bare.text().trim().is_empty());
}

const EN: Catalog = Catalog {
    tag: "en-US",
    sources: &[Source {
        name: "codes.ftl",
        text: "\
error-operation-failed = The operation failed.
    .with-detail = The operation failed: { $detail }
error-deadline-passed = The deadline passed.
",
    }],
};

const DE: Catalog = Catalog {
    tag: "de",
    sources: &[Source {
        name: "codes.ftl",
        text: "error-operation-failed = Der Vorgang ist fehlgeschlagen.\n",
    }],
};

#[test]
fn a_detail_goes_where_the_with_detail_form_puts_it() {
    let localizer = Localizer::from_catalogs(&[], &[EN]);
    let failed = |detail| localizer.error(ErrorCode::OperationFailed, &[], detail);
    assert_eq!(
        failed(Some("disk full")).text(),
        "The operation failed: disk full"
    );
    assert_eq!(failed(None).text(), "The operation failed.");
    // A message without the form shows its plain text, and no problem.
    let late = localizer.error(ErrorCode::DeadlinePassed, &[], Some("disk full"));
    assert_eq!(late.text(), "The deadline passed.");
    assert!(late.problems().is_empty());
}

#[test]
fn a_detail_is_the_senders_and_an_argument_cannot_stand_in_for_it() {
    let localizer = Localizer::from_catalogs(&[], &[EN]);
    let forged = [("detail", MsgArg::Text("forged".to_owned()))];
    let shown = localizer.error(ErrorCode::OperationFailed, &forged, Some("real"));
    assert_eq!(shown.text(), "The operation failed: real");
}

#[test]
fn a_long_detail_is_cut_to_the_cap() {
    let localizer = Localizer::from_catalogs(&[], &[EN]);
    let detail = "x".repeat(100_000);
    let shown = localizer.error(ErrorCode::OperationFailed, &[], Some(&detail));
    let frame = "The operation failed: ".len();
    assert!(
        shown.text().len() <= frame + 16 * 1024,
        "{}",
        shown.text().len()
    );
    assert!(shown.text().ends_with('…'));
}

#[test]
fn a_code_with_no_message_anywhere_is_shown_by_its_id_and_reported() {
    let localizer = Localizer::from_catalogs(&[], &[EN]);
    let shown = localizer.error(ErrorCode::HostNotAllowed, &[], None);
    assert_eq!(shown.text(), "error-host-not-allowed");
    assert!(!shown.problems().is_empty());
    let shown = localizer.warning(WarningCode::SourceUnreadable, &[], None);
    assert_eq!(shown.text(), "warning-source-unreadable");
    assert!(!shown.problems().is_empty());
}

#[test]
fn a_translation_without_the_detail_form_falls_back_for_the_detail_only() {
    let localizer = Localizer::from_catalogs(&[tag("de")], &[EN, DE]);
    assert_eq!(localizer.locales(), [tag("de"), tag("en-US")]);
    let failed = |detail| localizer.error(ErrorCode::OperationFailed, &[], detail);
    assert_eq!(failed(None).text(), "Der Vorgang ist fehlgeschlagen.");
    assert_eq!(
        failed(Some("disk full")).text(),
        "The operation failed: disk full"
    );
    // A message the translation lacks falls back whole.
    let late = localizer.error(ErrorCode::DeadlinePassed, &[], None);
    assert_eq!(late.text(), "The deadline passed.");
}

#[test]
fn an_argument_the_sender_may_leave_out_is_the_text_none() {
    const NO_STATUS: Catalog = Catalog {
        tag: "en-US",
        sources: &[Source {
            name: "t.ftl",
            text: "error-engine-exited = { $exit_code ->\n    [none] no exit status\n   *[other] exit status { $exit_code }\n  }\n",
        }],
    };
    let localizer = Localizer::from_catalogs(&[], &[NO_STATUS]);
    let left_out = localizer.error(ErrorCode::EngineExited, &[], None);
    assert_eq!(left_out.text(), "no exit status");
    assert!(left_out.problems().is_empty(), "{:?}", left_out.problems());
    let code = [("exit_code", MsgArg::Text("3".to_owned()))];
    let sent = localizer.error(ErrorCode::EngineExited, &code, None);
    assert_eq!(sent.text(), "exit status 3");
    assert!(sent.problems().is_empty(), "{:?}", sent.problems());
}

#[test]
fn an_argument_a_code_requires_is_shown_by_name_and_reported_when_left_out() {
    let shown = english().error(ErrorCode::ProtocolViolated, &[], None);
    assert!(!shown.problems().is_empty());
    assert!(shown.text().contains("transition"), "{shown}");
}

#[test]
fn a_code_renders_cleanly_without_the_arguments_its_sender_may_leave_out() {
    let localizer = english();
    assert!(!ERRORS.is_empty());
    let mut tested = 0;
    for (code, id) in ERRORS {
        let declared = code.args();
        if !declared.iter().any(|spec| spec.optional) {
            continue;
        }
        let required: Vec<ArgSpec> = declared
            .iter()
            .filter(|spec| !spec.optional)
            .copied()
            .collect();
        let without = localizer.error(*code, &args_for(&required), None);
        let with = localizer.error(*code, &args_for(declared), None);
        let id = id.as_str();
        assert!(
            without.problems().is_empty(),
            "{id}: {:?}",
            without.problems()
        );
        assert_ne!(
            without.text(),
            with.text(),
            "{id} reads the same without it"
        );
        assert!(!without.text().contains("none"), "{id} shows the stand-in");
        tested += 1;
    }
    assert!(tested > 0, "no code has an optional argument");
}

#[test]
fn a_blank_detail_is_no_detail() {
    let localizer = english();
    let error = localizer.error(ErrorCode::OperationFailed, &[], None);
    let warning = localizer.warning(WarningCode::SourceUnreadable, &[], None);
    for blank in ["", " ", "\n\t "] {
        let shown = localizer.error(ErrorCode::OperationFailed, &[], Some(blank));
        assert_eq!(shown.text(), error.text(), "{blank:?}");
        let shown = localizer.warning(WarningCode::SourceUnreadable, &[], Some(blank));
        assert_eq!(shown.text(), warning.text(), "{blank:?}");
    }
}

/// An unreadable item says why it couldn't be read; a readable secret file,
/// whose detail is its mode, already says the mode and reads the same with
/// it, never as an unreadable item (#386).
#[test]
fn each_warnings_detail_form_is_its_own() {
    let localizer = english();
    let unreadable = localizer.warning(
        WarningCode::SourceUnreadable,
        &[],
        Some("permission denied"),
    );
    assert!(
        unreadable.text().contains("(permission denied)"),
        "{}",
        unreadable.text()
    );
    let args = [
        ("path", MsgArg::Text("/home/demo/nas-password".to_owned())),
        ("mode", MsgArg::Text("0644".to_owned())),
    ];
    let readable = localizer.warning(WarningCode::SecretFileReadable, &args, None);
    assert_eq!(
        localizer
            .warning(WarningCode::SecretFileReadable, &args, Some("0644"))
            .text(),
        readable.text()
    );
    assert!(readable.problems().is_empty(), "{:?}", readable.problems());
}

#[test]
fn a_translation_may_read_an_optional_argument_only_where_it_is_there() {
    let source = source_locale();
    let check = |text: &str| translation_problems(&source, &locale(text));
    let chosen = "error-engine-exited = { $exit_code ->\n    [none] Ohne Status beendet\n   *[other] Beendet mit Status { $exit_code }\n  }\n";
    assert!(check(chosen).is_empty());
    // Read plainly, it would show "none" when the sender leaves it out.
    let problems = check("error-engine-exited = Beendet mit Status { $exit_code }\n");
    assert_eq!(problems.len(), 1, "{problems:#?}");
    assert!(
        problems[0].contains("exit_code") && problems[0].contains("none"),
        "{problems:#?}"
    );
}

#[test]
fn an_optional_argument_is_text() {
    // The renderer stands in for a missing one with the text `none`.
    let declared = ERRORS
        .iter()
        .flat_map(|(code, _)| code.args())
        .chain(WARNINGS.iter().flat_map(|(code, _)| code.args()));
    let optional: Vec<&ArgSpec> = declared.filter(|spec| spec.optional).collect();
    assert!(!optional.is_empty());
    for spec in optional {
        assert_eq!(spec.kind, ArgKind::Text, "`{}` is optional", spec.name);
    }
}

#[test]
fn an_engine_that_left_no_exit_status_is_not_said_to_have_been_signalled() {
    let localizer = english();
    let left_out = localizer.error(ErrorCode::EngineExited, &[], None);
    assert!(left_out.problems().is_empty(), "{:?}", left_out.problems());
    assert!(
        !left_out.text().to_lowercase().contains("signal"),
        "{left_out}"
    );
    let code = [("exit_code", MsgArg::Text("3".to_owned()))];
    let sent = localizer.error(ErrorCode::EngineExited, &code, None);
    assert!(sent.text().contains("exit status 3"), "{sent}");
}

/// A failed hook of the machine's own list says so, by the level code
/// `machine` (§16, decision 163), not the plan's words a level the message
/// doesn't know would fall back to.
#[test]
fn a_hook_failed_at_the_machine_level_names_the_machines_list() {
    let localizer = english();
    let args = [
        ("level", MsgArg::Text("machine".to_owned())),
        ("position", MsgArg::Text("2".to_owned())),
    ];
    let failed = localizer.error(ErrorCode::HookFailed, &args, None);
    assert!(failed.problems().is_empty(), "{:?}", failed.problems());
    assert!(
        failed.text().contains("Hook 2 of this machine's"),
        "{failed}"
    );
    assert!(!failed.text().contains("plan"), "{failed}");
}

#[test]
fn each_plan_problem_has_its_own_words_naming_the_field() {
    use api::PlanProblem::{
        Invalid, Missing, NoSources, Taken, UnknownKey, UnknownRepository, WrongType,
    };
    let localizer = english();
    let problems = [
        Missing,
        UnknownKey,
        WrongType,
        Invalid,
        Taken,
        UnknownRepository,
        NoSources,
    ];
    let texts: BTreeSet<String> = problems
        .iter()
        .map(|problem| {
            let args = [
                ("field", MsgArg::Text("schedule.cron".to_owned())),
                ("problem", MsgArg::Text(problem.as_str().to_owned())),
            ];
            let shown = localizer.error(ErrorCode::PlanInvalid, &args, None);
            assert!(shown.problems().is_empty(), "{:?}", shown.problems());
            assert!(shown.text().contains("schedule.cron"), "{shown}");
            shown.text().to_owned()
        })
        .collect();
    // A name the message has no arm for would read as `invalid` does.
    assert_eq!(texts.len(), problems.len(), "{texts:#?}");
}

#[test]
fn each_argument_problem_has_its_own_words_naming_the_argument() {
    use api::ArgumentProblem::{Invalid, Missing, UnknownKey};
    let localizer = english();
    let problems = [Missing, UnknownKey, Invalid];
    let texts: BTreeSet<String> = problems
        .iter()
        .map(|problem| {
            let args = [
                ("field", MsgArg::Text("timeout".to_owned())),
                ("problem", MsgArg::Text(problem.as_str().to_owned())),
            ];
            let shown = localizer.error(ErrorCode::InvalidArguments, &args, None);
            assert!(shown.problems().is_empty(), "{:?}", shown.problems());
            assert!(shown.text().contains("timeout"), "{shown}");
            shown.text().to_owned()
        })
        .collect();
    // A name the message has no arm for would read as `invalid` does.
    assert_eq!(texts.len(), problems.len(), "{texts:#?}");
}

/// Only an operation's detail grows with its warnings, which the web UI
/// shows; a list or a profile too large to read isn't pointed there.
#[test]
fn an_answer_too_large_points_to_the_web_ui_only_for_an_operation() {
    let localizer = english();
    let limit = ("limit", MsgArg::Bytes(8 * 1024 * 1024));
    let list = localizer.error(
        ErrorCode::DaemonAnswerTooLarge,
        std::slice::from_ref(&limit),
        None,
    );
    assert!(list.problems().is_empty(), "{:?}", list.problems());
    assert!(list.text().contains("8 MiB"), "{list}");
    assert!(!list.text().contains("web UI"), "{list}");
    let operation = (
        "operation",
        MsgArg::Text("0190a1b2-0000-7000-8000-000000000001".to_owned()),
    );
    let detail = localizer.error(ErrorCode::DaemonAnswerTooLarge, &[limit, operation], None);
    assert!(detail.problems().is_empty(), "{:?}", detail.problems());
    assert!(
        detail
            .text()
            .contains("0190a1b2-0000-7000-8000-000000000001")
            && detail.text().contains("web UI"),
        "{detail}"
    );
}

/// A keyring or a file that didn't answer in time is named with the time
/// limit and the likely cause, never told to check that it is there and
/// readable, which is the advice for a source that can't be read (#891).
#[test]
fn a_keyring_or_file_that_did_not_answer_in_time_says_so_with_its_seconds() {
    let localizer = english();
    let text = |text: &str| MsgArg::Text(text.to_owned());
    let cases = [
        (
            ErrorCode::SecretKeyringTimedOut,
            "ladderback/demo",
            "Always Allow",
        ),
        (
            ErrorCode::SecretFileTimedOut,
            "/mnt/share/demo.password",
            "network",
        ),
    ];
    for (code, source, cause) in cases {
        let args = [
            ("field", text("password")),
            ("source", text(source)),
            ("seconds", MsgArg::Count(60)),
        ];
        let shown = localizer.error(code, &args, None);
        assert!(shown.problems().is_empty(), "{:?}", shown.problems());
        let said = shown.text();
        assert!(said.contains(source), "{code:?}: {said}");
        assert!(said.contains("60 seconds"), "{code:?}: {said}");
        assert!(said.contains(cause), "{code:?}: {said}");
        assert!(!said.contains("Check that it is there"), "{code:?}: {said}");
    }
}

/// A keyring whose service says it is locked is named as locked, with how to
/// unlock it and the platform's words, never as a computer with no keyring
/// service, which the platform's "object locked" would contradict (#993).
#[test]
fn a_locked_keyring_says_it_is_locked_and_how_to_unlock_it() {
    let localizer = english();
    let text = |text: &str| MsgArg::Text(text.to_owned());
    let args = [
        ("field", text("password")),
        ("source", text("ladderback/demo")),
    ];
    for detail in [None, Some("Secret Service: object locked")] {
        let shown = localizer.error(ErrorCode::SecretKeyringLocked, &args, detail);
        assert!(shown.problems().is_empty(), "{:?}", shown.problems());
        let said = shown.text();
        assert!(said.contains("ladderback/demo"), "{said}");
        assert!(said.contains("the keyring is locked"), "{said}");
        assert!(said.contains("Unlock it"), "{said}");
        assert!(!said.contains("no keyring service"), "{said}");
        if let Some(detail) = detail {
            assert!(said.contains(detail), "{said}");
        }
    }
}

/// A password a locked keyring couldn't keep says, in four parts, what
/// happened, what didn't, what to do and another way, with the platform's
/// words, never as a computer with no keyring service, which its "object
/// locked" would contradict (#993).
#[test]
fn a_password_a_locked_keyring_could_not_keep_says_it_is_locked_and_how_to_unlock_it() {
    let localizer = english();
    let args = [("entry", MsgArg::Text("ladderback/demo".to_owned()))];
    for detail in [None, Some("Secret Service: object locked")] {
        let shown = localizer.error(ErrorCode::KeyringLocked, &args, detail);
        assert!(shown.problems().is_empty(), "{:?}", shown.problems());
        let said = shown.text();
        for part in [
            "ladderback/demo",
            "because the keyring is locked",
            "Nothing else changed",
            "Unlock the keyring in the system's keyring app",
            "then save again",
            "password-file",
            "systemd credential",
        ] {
            assert!(said.contains(part), "{part:?} in {said}");
        }
        assert!(!said.contains("no keyring service"), "{said}");
        if let Some(detail) = detail {
            assert!(said.contains(detail), "{said}");
        }
    }
}

/// The text of a check's finding Ladderback words, in English, from its
/// facts as the worker sends them (#2180).
fn finding_text(finding: &api::PackFinding) -> String {
    let shown = english().warning(finding.code(), &finding.args(), None);
    assert!(
        shown.problems().is_empty(),
        "{finding:?}: {:?}",
        shown.problems()
    );
    shown.text().to_owned()
}

/// Each kind of mismatch and each mark has its own sentence, and sizes are
/// exact bytes, so a pack a few bytes longer than the index lists never
/// reads as the size it lists: a key misspelled on either side falls to
/// another kind's sentence and fails here.
#[test]
fn each_finding_ladderback_words_renders_its_own_sentence_with_exact_sizes() {
    let mismatch = |what: (bool, Option<u64>), mark| api::PackFinding::Mismatch {
        hot: what.0,
        mark,
        pack: "5ca1ab1e".to_owned(),
        listed: 4096,
        found: what.1,
    };
    let kinds = [
        (false, Some(4103)),
        (true, Some(4103)),
        (false, None),
        (true, None),
    ];
    let mut seen = BTreeSet::new();
    for kind in kinds {
        let live = finding_text(&mismatch(kind, api::PackMark::None));
        assert!(live.contains("5ca1ab1e"), "{live}");
        assert!(live.contains("4,096 bytes"), "{live}");
        if kind.1.is_some() {
            assert!(live.contains("4,103 bytes"), "{live}");
        }
        assert!(live.contains("may not restore whole"), "{live}");
        assert!(seen.insert(live.clone()), "{live} said for two kinds");
        let deleted = finding_text(&mismatch(kind, api::PackMark::Delete));
        assert!(deleted.contains("marks it for deletion"), "{deleted}");
        assert!(!deleted.contains("may not restore whole"), "{deleted}");
        assert!(seen.insert(deleted.clone()), "{deleted} said twice");
        assert_eq!(
            finding_text(&mismatch(kind, api::PackMark::Recover)),
            live,
            "a pack marked to recover holds data a snapshot needs"
        );
    }
    for count in [1, 40] {
        let note = finding_text(&api::PackFinding::Unindexed { count });
        assert!(note.contains(&count.to_string()), "{note}");
        assert!(note.contains("when it ends"), "{note}");
        assert!(!note.contains("next prune removes"), "{note}");
    }
    let unset = finding_text(&api::PackFinding::TimeUnset {
        pack: "5ca1ab1e".to_owned(),
    });
    assert!(
        unset.contains("5ca1ab1e") && unset.contains("next prune"),
        "{unset}"
    );
}

/// `repository-index-incomplete` is said by a backup as well as a check, so
/// neither its message nor its count on the hub names a check (#2228): a
/// backup's warning never reads as a check that didn't run.
#[test]
fn an_incomplete_index_reads_the_same_for_a_backup_as_for_a_check() {
    let localizer = english();
    let code = WarningCode::RepositoryIndexIncomplete;
    for count in [1, 2] {
        let args = [("count", MsgArg::Count(count))];
        for detail in [None, Some("Tree ID `5ca1ab1e` not found in index")] {
            let shown = localizer.warning(code, &args, detail);
            assert!(shown.problems().is_empty(), "{:?}", shown.problems());
            let text = shown.text();
            assert!(text.contains(&count.to_string()), "{text}");
            assert!(!text.to_lowercase().contains("check"), "{text}");
            if let Some(detail) = detail {
                assert!(text.contains(detail), "{text}");
            }
        }
        let summary = localizer.message(l10n::code::warning_count_message(code), &args);
        assert!(summary.problems().is_empty(), "{:?}", summary.problems());
        assert!(!summary.text().contains("check"), "{}", summary.text());
    }
}

/// `hub-version-mismatch` says which side to upgrade by its `older`
/// argument alone: a hub whose build reads `none` is never told as one
/// that named none, and a hub whose build is unknown is never told as the
/// older (#2031).
#[test]
fn a_version_mismatch_says_which_side_to_upgrade_by_older_alone() {
    let localizer = english();
    let text = |value: &str| MsgArg::Text(value.to_owned());
    let said = |older: &str, hub: Option<&str>, machine: &str| {
        let mut args = vec![("older", text(older))];
        if let Some(hub) = hub {
            args.push(("hub", text(hub)));
        }
        args.push(("machine", text(machine)));
        let shown = localizer.error(ErrorCode::HubVersionMismatch, &args, None);
        assert!(shown.problems().is_empty(), "{:?}", shown.problems());
        shown.text().replace(['\u{2068}', '\u{2069}'], "")
    };
    let machine = said("machine", Some("0.7.0"), "0.6.0");
    assert!(
        machine.contains("Upgrade this machine to 0.7.0."),
        "{machine}"
    );
    let hub = said("hub", Some("0.7.0"), "0.8.0");
    assert!(hub.contains("Upgrade the hub to 0.8.0."), "{hub}");
    let another = said("another-build", Some("0.8.0"), "0.8.0+3f937cf");
    assert!(
        another.contains("0.8.0+3f937cf") && another.contains("a build of 0.8.0 other than"),
        "{another}"
    );
    assert!(another.contains("Run the same build on both."), "{another}");
    let unnamed = said("unnamed-hub", None, "0.8.0");
    assert!(
        unnamed.contains("older than this machine's 0.8.0")
            && unnamed.contains("Upgrade the hub to 0.8.0."),
        "{unnamed}"
    );
    let unknown = said("unknown", None, "0.8.0");
    assert!(
        !unknown.contains("older") && !unknown.contains("Upgrade"),
        "{unknown}"
    );
    // The machine never sends a hub's build of `none` (it is unknown); were
    // one sent, no arm would say a side is older.
    for older in ["machine", "hub", "another-build"] {
        let none = said(older, Some("none"), "0.8.0");
        assert!(
            !none.contains("older") && !none.contains("Upgrade"),
            "{older}: {none}"
        );
    }
}

/// A pairing stopped after its request reached the hub says the hub may
/// list the machine, and to remove it there before pairing again; one
/// refused as another is under way says when the block ends at the latest
/// (#2215).
#[test]
fn a_pairing_stopped_after_its_request_says_to_remove_the_machine_on_the_hub() {
    let localizer = english();
    let stopped = localizer.error(ErrorCode::PairStoppedAfterSending, &[], None);
    assert!(stopped.problems().is_empty(), "{:?}", stopped.problems());
    for said in [
        "may list this machine already",
        "remove it there",
        "new token",
    ] {
        assert!(stopped.text().contains(said), "{said}: {stopped}");
    }
    let underway = localizer.error(ErrorCode::PairUnderway, &[], None);
    assert!(
        underway.text().contains("ten minutes at most"),
        "{underway}"
    );
    assert!(
        stopped.text().contains("waited too long"),
        "a lapsed attempt is one of its causes: {stopped}"
    );
    let unreadable = localizer.error(ErrorCode::PairStoppedUnreadable, &[], None);
    assert!(
        unreadable.problems().is_empty(),
        "{:?}",
        unreadable.problems()
    );
    for said in [
        "couldn't read whether a prune is deleting",
        "may list this machine already",
        "remove it there",
        "restart its daemon",
    ] {
        assert!(unreadable.text().contains(said), "{said}: {unreadable}");
    }
}

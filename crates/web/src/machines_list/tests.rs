use std::sync::atomic::{AtomicUsize, Ordering};

use l10n::Localizer;

use super::rows::*;
use super::several::{
    ChoiceProblem, Pressed, RefusedChoice, SeveralShown, choice_problem, gone_choices,
};
use super::*;
use crate::routes::text_with;

fn agent(hostname: &str, status: AgentStatusDto, seconds_ago: u64) -> HubAgentDto {
    HubAgentDto {
        machine_id: format!("agent-{hostname}"),
        hostname: hostname.to_owned(),
        name_key: hostname.to_lowercase(),
        key: format!("key-{hostname}"),
        fingerprint: format!("fingerprint-{hostname}"),
        status,
        since: "2026-11-21T10:00:00Z".to_owned(),
        seconds_ago,
        looks_like: None,
        second_machine_at: None,
        old_hub_gone: None,
        held_after_leaving: None,
        refused_connection: None,
        summary: None,
        recovered: false,
        shares_name: false,
        shares_id: false,
    }
}

/// Lists that answered with `agents`.
fn listed(agents: Vec<HubAgentDto>) -> Listed {
    let listed = Listed::new();
    listed.agents.set(agents);
    listed.state.set(State::Ready);
    listed
}

fn hostnames(listed: Listed, status: AgentStatusDto) -> Vec<String> {
    listed
        .of(status)
        .get_untracked()
        .into_iter()
        .map(|agent| agent.hostname)
        .collect()
}

/// A machine that starts waiting is read and said by its hostname, an
/// approval is read, and nothing else changes the lists: a report, a
/// machine's connection or an operation's events.
#[test]
fn a_machine_starting_to_wait_is_read_and_said_and_an_approval_is_read() {
    let at = || "2026-11-21T10:00:00Z".to_owned();
    let pending = UiEvent::MachinePending {
        machine: "agent-demo-laptop".to_owned(),
        hostname: "demo-laptop".to_owned(),
        token: Some("3F9A8B21".to_owned()),
        at: at(),
    };
    assert_eq!(heard(&pending), Heard::Waiting("demo-laptop".to_owned()));
    let approved = UiEvent::MachineApproved {
        machine: "agent-demo-laptop".to_owned(),
        hostname: "demo-laptop".to_owned(),
        at: at(),
    };
    assert_eq!(heard(&approved), Heard::ReadAgain);
    let removed = UiEvent::MachineRemoved {
        machine: "agent-demo-laptop".to_owned(),
        hostname: "demo-laptop".to_owned(),
        at: at(),
    };
    assert_eq!(heard(&removed), Heard::ReadAgain);
    // #2031: a refusal that starts, changes or clears shows on the row.
    let refused = UiEvent::MachineRefused {
        machine: "agent-demo-laptop".to_owned(),
    };
    assert_eq!(heard(&refused), Heard::ReadAgain);
    for other in [
        UiEvent::MachineReported {
            machine: "agent-demo-laptop".to_owned(),
            operation: "op-1".to_owned(),
            outcome: api::MachineOutcomeDto::Running,
        },
        UiEvent::MachineOnline {
            machine: "agent-demo-laptop".to_owned(),
            at: at(),
        },
        UiEvent::MachineOffline {
            machine: "agent-demo-laptop".to_owned(),
            at: at(),
        },
    ] {
        assert_eq!(heard(&other), Heard::Nothing, "{other:?}");
    }
}

/// The words' text, isolation marks aside.
fn said(words: &Words) -> String {
    text_with(&Localizer::new(&[]), words.id, &words.args).replace(['\u{2066}', '\u{2069}'], "")
}

#[test]
fn unanswered_reads_wait_only_until_a_first_answer() {
    for state in [State::Loading, State::Unreachable, State::Ready] {
        let old = agent("old", AgentStatusDto::Pending, 5);
        let listed = listed(vec![old.clone()]);
        listed.state.set(state);
        let waiting = listed.land(None);
        assert_eq!(waiting, state != State::Ready);
        assert_eq!(
            listed.state.get_untracked(),
            if state == State::Ready {
                State::Ready
            } else {
                State::Unreachable
            }
        );
        assert_eq!(listed.agents.get_untracked(), vec![old]);
    }
}

#[test]
fn answered_reads_replace_rows_and_stop_waiting_in_every_state() {
    for state in [State::Loading, State::Unreachable, State::Ready] {
        let listed = listed(vec![agent("old", AgentStatusDto::Pending, 5)]);
        listed.state.set(state);
        let new = agent("new", AgentStatusDto::Approved, 1);
        assert!(!listed.land(Some(vec![new.clone()])));
        assert_eq!(listed.state.get_untracked(), State::Ready);
        assert_eq!(listed.agents.get_untracked(), vec![new]);
    }
}

#[test]
fn reads_after_the_list_is_disposed_do_not_wait() {
    let owner = Owner::new();
    let listed = owner.with(Listed::new);
    owner.cleanup();
    assert!(!listed.land(None));
    assert!(!listed.land(Some(vec![agent("new", AgentStatusDto::Pending, 1)])));
}

#[test]
fn lists_not_paused_show_each_read_by_status() {
    let listed = listed(vec![
        agent("demo-laptop", AgentStatusDto::Pending, 5),
        agent("demo-macbook", AgentStatusDto::Approved, 60),
    ]);
    assert!(!listed.paused());
    assert!(!listed.paused_untracked());
    assert_eq!(hostnames(listed, AgentStatusDto::Pending), ["demo-laptop"]);
    assert_eq!(
        hostnames(listed, AgentStatusDto::Approved),
        ["demo-macbook"]
    );
    listed
        .agents
        .set(vec![agent("demo-desktop", AgentStatusDto::Pending, 1)]);
    listed.state.set(State::Unreachable);
    assert_eq!(hostnames(listed, AgentStatusDto::Pending), ["demo-desktop"]);
    assert_eq!(listed.shown_state().get_untracked(), State::Unreachable);
    assert_eq!(listed.pending(), 0);
}

#[test]
fn paused_lists_show_the_rows_and_waits_of_the_press() {
    let listed = listed(vec![agent("demo-laptop", AgentStatusDto::Pending, 5)]);
    listed.pause();
    assert!(listed.paused());
    assert!(listed.paused_untracked());
    listed.agents.set(vec![
        agent("demo-laptop", AgentStatusDto::Pending, 10),
        agent("demo-desktop", AgentStatusDto::Pending, 1),
    ]);
    listed.state.set(State::Unreachable);
    let shown = listed.of(AgentStatusDto::Pending).get_untracked();
    assert_eq!(shown, [agent("demo-laptop", AgentStatusDto::Pending, 5)]);
    assert_eq!(listed.shown_state().get_untracked(), State::Ready);
}

#[test]
fn a_second_pause_keeps_the_first_copy() {
    let listed = listed(vec![agent("demo-laptop", AgentStatusDto::Pending, 5)]);
    listed.pause();
    listed.agents.set(Vec::new());
    listed.pause();
    assert_eq!(hostnames(listed, AgentStatusDto::Pending), ["demo-laptop"]);
}

#[test]
fn resuming_shows_the_latest_list_at_once_and_counts_who_started_waiting() {
    let listed = listed(vec![agent("demo-laptop", AgentStatusDto::Pending, 5)]);
    listed.pause();
    listed.agents.set(vec![
        agent("demo-laptop", AgentStatusDto::Pending, 10),
        agent("demo-desktop", AgentStatusDto::Pending, 1),
    ]);
    let words = listed.resume();
    assert!(!listed.paused());
    assert_eq!(
        hostnames(listed, AgentStatusDto::Pending),
        ["demo-laptop", "demo-desktop"]
    );
    assert_eq!(
        said(&words),
        "Live updates are on again. One machine started waiting while they were paused."
    );
}

#[test]
fn a_resume_with_nobody_new_says_so() {
    let listed = listed(vec![agent("demo-laptop", AgentStatusDto::Pending, 5)]);
    listed.pause();
    listed.agents.set(Vec::new());
    assert_eq!(
        said(&listed.resume()),
        "Live updates are on again. No machine started waiting while they were paused."
    );
}

#[test]
fn only_a_machine_newly_waiting_counts_as_started() {
    let laptop = agent("demo-laptop", AgentStatusDto::Pending, 5);
    let desktop = agent("demo-desktop", AgentStatusDto::Approved, 5);
    let held = [laptop.clone(), desktop.clone()];
    // Still waiting, waiting again after its approval, newly approved,
    // and newly waiting.
    let mut again = desktop;
    again.status = AgentStatusDto::Pending;
    let now = [
        laptop,
        again,
        agent("demo-tower", AgentStatusDto::Approved, 1),
        agent("demo-mini", AgentStatusDto::Pending, 1),
        agent("demo-nas", AgentStatusDto::Pending, 1),
    ];
    assert_eq!(started_waiting(&held, &now), 3);
    assert_eq!(started_waiting(&now, &now), 0);
}

#[test]
fn the_banner_counts_rows_that_came_went_or_changed_not_ones_that_only_aged() {
    let laptop = agent("demo-laptop", AgentStatusDto::Pending, 5);
    let macbook = agent("demo-macbook", AgentStatusDto::Approved, 60);
    let held = Held {
        agents: vec![laptop.clone(), macbook.clone()],
        state: State::Ready,
    };
    let mut aged = laptop.clone();
    aged.seconds_ago = 30;
    aged.since = "2026-11-21T10:00:05Z".to_owned();
    assert_eq!(
        changes_since(&held, &[aged, macbook.clone()], State::Ready),
        0
    );
    assert_eq!(
        changes_since(
            &held,
            &[laptop.clone(), macbook.clone()],
            State::Unreachable
        ),
        1
    );
    assert_eq!(
        changes_since(&held, std::slice::from_ref(&laptop), State::Ready),
        1
    );
    let desktop = agent("demo-desktop", AgentStatusDto::Pending, 1);
    assert_eq!(
        changes_since(
            &held,
            &[laptop.clone(), macbook.clone(), desktop],
            State::Ready
        ),
        1
    );
    let changes: [fn(&mut HubAgentDto); 8] = [
        |row| row.hostname = "demo-laptop-2".to_owned(),
        |row| row.key = "key-other".to_owned(),
        |row| row.fingerprint = "fingerprint-other".to_owned(),
        |row| row.status = AgentStatusDto::Approved,
        |row| {
            row.looks_like = Some(LookalikeDto {
                machine_id: "agent-demo-macbook".to_owned(),
                hostname: "demo-macbook".to_owned(),
                last_seen: "2026-11-21T09:00:00Z".to_owned(),
            });
        },
        |row| row.second_machine_at = Some("2026-11-21T09:00:00Z".to_owned()),
        |row| {
            row.old_hub_gone = Some(api::OldHubGoneDto {
                fingerprint: None,
                stated_at: "2026-11-01T12:00:00Z".to_owned(),
                hold_until: None,
                shown_for: 3_600,
            });
        },
        |row| {
            row.summary = Some(api::PairingSummaryDto {
                pausing: vec!["photos".to_owned()],
                pausing_more: 0,
                hub_commands: true,
                left_out: vec![],
                left_out_more: 0,
                consent: false,
            });
        },
    ];
    for change in changes {
        let mut changed = laptop.clone();
        change(&mut changed);
        assert_eq!(
            changes_since(&held, &[changed, macbook.clone()], State::Ready),
            1
        );
    }
    let mut seen_again = laptop.clone();
    seen_again.looks_like = Some(LookalikeDto {
        machine_id: "agent-demo-macbook".to_owned(),
        hostname: "demo-macbook".to_owned(),
        last_seen: "2026-11-21T09:00:00Z".to_owned(),
    });
    let noted = Held {
        agents: vec![seen_again.clone(), macbook.clone()],
        state: State::Ready,
    };
    if let Some(like) = seen_again.looks_like.as_mut() {
        like.last_seen = "2026-11-21T10:30:00Z".to_owned();
    }
    assert_eq!(
        changes_since(&noted, &[seen_again.clone(), macbook.clone()], State::Ready),
        0
    );
    if let Some(like) = seen_again.looks_like.as_mut() {
        like.machine_id = "agent-other".to_owned();
    }
    assert_eq!(
        changes_since(&noted, &[seen_again, macbook.clone()], State::Ready),
        1
    );
    let mut renamed = laptop;
    renamed.machine_id = "agent-other".to_owned();
    assert_eq!(changes_since(&held, &[renamed, macbook], State::Ready), 2);
}

/// A second refusal under a machine ID already flagged moves only when
/// the hub last refused one, which reads as a time, as a wait does: the
/// row reads the same.
#[test]
fn a_later_refusal_of_a_second_computer_is_no_change_to_count() {
    let mut flagged = agent("demo-laptop", AgentStatusDto::Approved, 60);
    flagged.second_machine_at = Some("2026-11-21T09:00:00Z".to_owned());
    let held = Held {
        agents: vec![flagged.clone()],
        state: State::Ready,
    };
    flagged.second_machine_at = Some("2026-11-21T10:00:30Z".to_owned());
    assert_eq!(changes_since(&held, &[flagged.clone()], State::Ready), 0);
    flagged.second_machine_at = None;
    assert_eq!(changes_since(&held, &[flagged], State::Ready), 1);
}

/// The machine `demo-laptop`, whose person said the hub it left, named
/// by `fingerprint`, is gone, with the hold it ended running `until`.
fn said_gone(fingerprint: Option<&str>, until: Option<&str>) -> HubAgentDto {
    let mut row = agent("demo-laptop", AgentStatusDto::Approved, 60);
    row.old_hub_gone = Some(api::OldHubGoneDto {
        fingerprint: fingerprint.map(str::to_owned),
        stated_at: "2026-11-01T12:00:00Z".to_owned(),
        hold_until: until.map(str::to_owned),
        shown_for: 3_600,
    });
    row
}

/// What a machine's person said of its old hub counts as a change only
/// when something said changes: not when the hub shows it for less
/// time (#2078).
#[test]
fn a_statement_that_only_aged_is_no_change_and_one_said_otherwise_is() {
    let said = said_gone(Some("K7QX"), Some("2026-11-08T13:00:00Z"));
    let held = Held {
        agents: vec![said.clone()],
        state: State::Ready,
    };
    let mut aged = said.clone();
    if let Some(statement) = aged.old_hub_gone.as_mut() {
        statement.shown_for = 60;
    }
    assert_eq!(changes_since(&held, &[aged], State::Ready), 0);
    let changes: [fn(&mut api::OldHubGoneDto); 3] = [
        |said| said.fingerprint = None,
        |said| said.stated_at = "2026-11-02T12:00:00Z".to_owned(),
        |said| said.hold_until = None,
    ];
    for change in changes {
        let mut changed = said.clone();
        if let Some(statement) = changed.old_hub_gone.as_mut() {
            change(statement);
        }
        assert_eq!(changes_since(&held, &[changed], State::Ready), 1);
    }
}

/// The page reads the list again when the first note it shows of an old
/// hub ends, and not for a row with none (#2078).
#[test]
fn the_list_is_read_again_when_the_first_old_hub_note_ends() {
    let none = agent("demo-desktop", AgentStatusDto::Approved, 60);
    assert_eq!(read_again_in(std::slice::from_ref(&none)), None);
    let later = said_gone(None, None);
    let mut sooner = said_gone(None, None);
    sooner.hostname = "demo-macbook".to_owned();
    if let Some(statement) = sooner.old_hub_gone.as_mut() {
        statement.shown_for = 90;
    }
    assert_eq!(
        read_again_in(&[none, later, sooner]),
        Some(std::time::Duration::from_secs(90))
    );
}

#[test]
fn a_machine_noted_by_the_hub_is_read_again() {
    let noted = UiEvent::MachineNoted {
        machine: "agent-demo-laptop".to_owned(),
    };
    assert_eq!(heard(&noted), Heard::ReadAgain);
}

const STATED_MS: i64 = 1_793_534_400_000;
const UNTIL_MS: i64 = 1_794_142_800_000;

/// The note's words: the hostname, which of its four sentences, then
/// when it was said, the hub's fingerprint and the hold's end, each in
/// the viewer's zone, as far as the machine said them.
fn gone_words(case: &str, hub: Option<&str>, until: Option<i64>) -> Vec<(&'static str, MsgArg)> {
    let zone = IanaZone::new("Europe/Berlin").ok();
    let mut args = vec![
        ("hostname", MsgArg::Text("demo-laptop".to_owned())),
        ("case", MsgArg::Text(case.to_owned())),
        (
            "at",
            MsgArg::Timestamp {
                utc_ms: STATED_MS,
                zone: zone.clone(),
            },
        ),
    ];
    if let Some(hub) = hub {
        args.push(("hub", MsgArg::Text(hub.to_owned())));
    }
    if let Some(utc_ms) = until {
        args.push(("until", MsgArg::Timestamp { utc_ms, zone }));
    }
    args
}

/// The note names the hub by its fingerprint and the hold's end when the
/// machine said them, each time by the machine's clock in the viewer's
/// zone; an end the page can't read reads as a hold that couldn't be
/// read, never as none said.
#[test]
fn a_machines_old_hub_gone_reads_what_its_person_said() {
    let zone = IanaZone::new("Europe/Berlin").ok();
    let hub = "K7QX-2M4P-9RTV-HC3W-8NJD";
    let until = "2026-11-08T13:00:00Z";
    for (row, case, named, ends) in [
        (
            said_gone(Some(hub), Some(until)),
            "named-ended",
            Some(hub),
            Some(UNTIL_MS),
        ),
        (said_gone(Some(hub), None), "named", Some(hub), None),
        (said_gone(None, Some(until)), "ended", None, Some(UNTIL_MS)),
        (said_gone(None, None), "neither", None, None),
        (said_gone(None, Some("next week")), "neither", None, None),
    ] {
        let words = old_hub_gone(&row, zone.as_ref());
        assert_eq!(
            words.as_ref().map(|words| words.id.as_str()),
            Some("ui-machines-old-hub-gone"),
            "{case}"
        );
        assert_eq!(
            words.map(|words| words.args),
            Some(gone_words(case, named, ends)),
            "{case}"
        );
    }
}

#[test]
fn a_machine_whose_person_said_nothing_of_its_old_hub_notes_nothing() {
    let row = agent("demo-laptop", AgentStatusDto::Approved, 60);
    assert_eq!(old_hub_gone(&row, None), None);
    let mut unread = said_gone(None, None);
    if let Some(said) = unread.old_hub_gone.as_mut() {
        said.stated_at = "a while ago".to_owned();
    }
    assert_eq!(old_hub_gone(&unread, None), None);
}

/// The machine `demo-laptop`, held after leaving its previous hub until
/// `until` by the hub's clock, `held_for` seconds after the list's read.
fn held(until: &str, held_for: u64) -> HubAgentDto {
    let mut row = agent("demo-laptop", AgentStatusDto::Pending, 60);
    row.held_after_leaving = Some(api::HeldAfterLeavingDto {
        until: until.to_owned(),
        held_for,
    });
    row
}

/// A hold that only ran on is no change to count, and one whose end
/// moved is (#2078).
#[test]
fn a_hold_that_only_ran_on_is_no_change_and_one_ending_otherwise_is() {
    let kept = held("2026-11-08T13:00:00Z", 3_600);
    let before = Held {
        agents: vec![kept],
        state: State::Ready,
    };
    let ran_on = held("2026-11-08T13:00:00Z", 60);
    assert_eq!(changes_since(&before, &[ran_on], State::Ready), 0);
    let extended = held("2026-11-09T13:00:00Z", 90_000);
    assert_eq!(changes_since(&before, &[extended], State::Ready), 1);
    let ended = agent("demo-laptop", AgentStatusDto::Pending, 60);
    assert_eq!(changes_since(&before, &[ended], State::Ready), 1);
}

/// The page reads the list again when the first note it shows ends,
/// a hold's or an old hub's, whichever ends sooner (#2078).
#[test]
fn the_list_is_read_again_when_the_first_hold_or_old_hub_note_ends() {
    let mut said = said_gone(None, None);
    said.hostname = "demo-macbook".to_owned();
    let hold = held("2026-11-08T13:00:00Z", 90);
    assert_eq!(
        read_again_in(&[said.clone(), hold]),
        Some(std::time::Duration::from_secs(90))
    );
    let later = held("2026-11-08T13:00:00Z", 7_200);
    assert_eq!(
        read_again_in(&[said, later.clone()]),
        Some(std::time::Duration::from_secs(3_600))
    );
    assert_eq!(
        read_again_in(std::slice::from_ref(&later)),
        Some(std::time::Duration::from_secs(7_200))
    );
}

/// An approval of a waiting machine refused because a registered
/// machine holds its name reads in words of its own, never pairing's
/// advice: it names the holder and when it was last seen, written as a
/// date in the viewer's zone, not the hub's milliseconds, and says to
/// reject this one or remove the holder first. An instant the hub sent
/// with a zone keeps it.
#[test]
fn a_waiting_machine_whose_name_is_taken_reads_who_holds_it_and_what_to_do() {
    let zone = IanaZone::new("Europe/Berlin").ok();
    let utc = IanaZone::new("UTC").ok();
    let args = in_viewer_zone(
        vec![
            ("holder".to_owned(), MsgArg::Text("demo-laptop".to_owned())),
            (
                "last_seen".to_owned(),
                MsgArg::Timestamp {
                    utc_ms: UNTIL_MS,
                    zone: None,
                },
            ),
            (
                "other".to_owned(),
                MsgArg::Timestamp {
                    utc_ms: UNTIL_MS,
                    zone: utc.clone(),
                },
            ),
        ],
        zone.as_ref(),
    );
    assert_eq!(
        args,
        [
            ("holder".to_owned(), MsgArg::Text("demo-laptop".to_owned())),
            (
                "last_seen".to_owned(),
                MsgArg::Timestamp {
                    utc_ms: UNTIL_MS,
                    zone: zone.clone(),
                },
            ),
            (
                "other".to_owned(),
                MsgArg::Timestamp {
                    utc_ms: UNTIL_MS,
                    zone: utc,
                },
            ),
        ]
    );
    let shown = crate::routes::refusal(
        &Localizer::new(&[]),
        api::ErrorCode::WaitingNameTaken,
        args.get(..2).unwrap_or_default(),
        None,
    )
    .replace(['\u{2066}', '\u{2069}'], "");
    for said in [
        "already has a machine named demo-laptop, last seen",
        "2026",
        "reject this one",
        "remove demo-laptop on this page first, then approve this one",
    ] {
        assert!(shown.contains(said), "{said}: {shown}");
    }
    assert!(!shown.contains(&UNTIL_MS.to_string()), "{shown}");
    assert!(!shown.contains("--hostname"), "{shown}");
}

/// The note names the machine and when its hold ends, by the hub's
/// clock in the viewer's zone; a machine with no hold notes none, and
/// neither does an end the page can't read, which no hub sends.
#[test]
fn a_held_machine_reads_until_when() {
    let zone = IanaZone::new("Europe/Berlin").ok();
    let words = held_after_leaving(&held("2026-11-08T13:00:00Z", 60), zone.as_ref());
    assert_eq!(
        words.as_ref().map(|words| words.id.as_str()),
        Some("ui-machines-held-after-leaving")
    );
    assert_eq!(
        words.map(|words| words.args),
        Some(vec![
            ("hostname", MsgArg::Text("demo-laptop".to_owned())),
            (
                "until",
                MsgArg::Timestamp {
                    utc_ms: UNTIL_MS,
                    zone,
                }
            ),
        ])
    );
    let free = agent("demo-laptop", AgentStatusDto::Pending, 60);
    assert_eq!(held_after_leaving(&free, None), None);
    assert_eq!(held_after_leaving(&held("next week", 60), None), None);
}

/// The machine `demo-laptop`, approved at 10:00:00 and read
/// `seconds_ago` later, under whose ID the hub last refused a second
/// computer `at`.
fn refused(seconds_ago: u64, at: Option<&str>) -> HubAgentDto {
    let mut row = agent("demo-laptop", AgentStatusDto::Approved, seconds_ago);
    row.second_machine_at = at.map(str::to_owned);
    row
}

/// What the note says after how long ago: where the ways back are.
const POINTER: &str = "Its warning above the tables says what to do.";

/// How long ago is the hub's: from when the row's status began and how
/// long ago that was, never the browser's clock, in whole seconds as the
/// row's other times.
#[test]
fn a_refused_second_computer_reads_how_long_ago_by_the_hubs_clock() {
    // The hub's now is 10:00:00 and 600 s: 10:10:00.
    let note = second_computer(&refused(600, Some("2026-11-21T10:05:00.400Z")));
    assert_eq!(
        note.as_ref().map(said),
        Some(format!(
            "The hub refused another computer as demo-laptop 4 min 59 s ago. {POINTER}"
        ))
    );
    let hours = second_computer(&refused(7200, Some("2026-11-21T10:30:00Z")));
    assert_eq!(
        hours.as_ref().map(said),
        Some(format!(
            "The hub refused another computer as demo-laptop 1 h 30 min ago. {POINTER}"
        ))
    );
}

/// A refusal at the hub's now, or after it by a clock set back, reads as
/// a second ago, as a wait under a second does.
#[test]
fn a_refusal_at_or_after_the_hubs_now_reads_as_a_second_ago() {
    for at in [
        "2026-11-21T10:01:00Z",
        "2026-11-21T10:01:00.900Z",
        "2026-11-21T11:00:00Z",
    ] {
        let note = second_computer(&refused(60, Some(at)));
        assert_eq!(
            note.as_ref().map(said),
            Some(format!(
                "The hub refused another computer as demo-laptop 1 s ago. {POINTER}"
            )),
            "{at}"
        );
    }
}

/// Times the page can't read still flag the machine, without how long
/// ago: the flag is what the person must not miss.
#[test]
fn a_refusal_whose_times_cant_be_read_still_flags_the_machine() {
    let mut unread_since = refused(60, Some("2026-11-21T09:00:00Z"));
    unread_since.since = "yesterday".to_owned();
    for row in [
        refused(60, Some("an hour ago")),
        unread_since,
        refused(u64::MAX, Some("2026-11-21T09:00:00Z")),
    ] {
        assert_eq!(
            second_computer(&row).as_ref().map(said),
            Some(format!(
                "The hub refused another computer as demo-laptop. {POINTER}"
            ))
        );
    }
}

#[test]
fn a_machine_the_hub_refused_no_second_computer_for_notes_nothing() {
    let row = refused(60, None);
    assert_eq!(second_computer(&row), None);
    assert_eq!(ways_back([&row]), []);
}

/// One warning for each machine the hub refused a second computer for,
/// in the order the page gives them, each naming its machine and ending
/// where the command that forgets the computer the hub took is typed.
#[test]
fn each_refused_machine_gets_its_ways_back_in_the_order_given() {
    let mut desktop = agent("demo-desktop", AgentStatusDto::Pending, 5);
    desktop.second_machine_at = Some("2026-11-21T10:00:01Z".to_owned());
    let quiet = agent("demo-server", AgentStatusDto::Approved, 5);
    let laptop = refused(60, Some("2026-11-21T10:00:30Z"));
    let warnings = ways_back([&desktop, &quiet, &laptop]);
    let said: Vec<_> = warnings
        .iter()
        .map(|ways| (said(&ways.words), ways.command.join(" ")))
        .collect();
    let ways = |hostname: &str| {
        (
            format!(
                "The hub refused another computer as {hostname}. This warning stays until \
                 the command below has run, whichever way back is taken. If the refused \
                 computer is the copy, take a new machine ID on its start page, restart \
                 Ladderback and pair it again. If it should keep this ID, stop Ladderback \
                 on the computer the hub took or give that one a new ID, then stop the \
                 hub's daemon and run this at the hub's terminal:"
            ),
            format!("ladderback pairing-token --forget-computer {hostname}"),
        )
    };
    assert_eq!(said, [ways("demo-desktop"), ways("demo-laptop")]);
}

/// The command is typed into a POSIX shell: a hostname with anything
/// but letters, digits, dots, hyphens and underscores is quoted, and
/// one that starts with a hyphen is joined to its option, so neither the
/// shell nor the option parser reads it as something else.
#[test]
fn the_command_reads_the_hostname_as_one_value_in_a_shell() {
    for (hostname, last) in [
        (
            "demo_laptop.local",
            &["--forget-computer", "demo_laptop.local"][..],
        ),
        (
            "Demo's MacBook Pro",
            &["--forget-computer", r"'Demo'\''s MacBook Pro'"],
        ),
        ("café", &["--forget-computer", "'café'"]),
        ("-demo", &["--forget-computer=-demo"]),
        ("-demo laptop", &["--forget-computer='-demo laptop'"]),
    ] {
        let command = forget_command(hostname);
        assert_eq!(command[..2], ["ladderback", "pairing-token"], "{hostname}");
        assert_eq!(command[2..], *last, "{hostname}");
    }
}

#[test]
fn a_status_under_a_second_old_reads_as_one_second() {
    assert_eq!(shown_ms(0), 1000);
    assert_eq!(shown_ms(1), 1000);
    assert_eq!(shown_ms(65), 65_000);
    assert_eq!(shown_ms(u64::MAX), u64::MAX);
}

#[test]
fn a_resume_after_a_pause_before_any_answer_counts_nobody() {
    for state in [State::Loading, State::Unreachable] {
        let listed = Listed::new();
        listed.state.set(state);
        listed.pause();
        listed
            .agents
            .set(vec![agent("demo-laptop", AgentStatusDto::Pending, 3600)]);
        listed.state.set(State::Ready);
        assert_eq!(listed.shown_state().get_untracked(), state);
        assert_eq!(said(&listed.resume()), "Live updates are on again.");
        assert_eq!(listed.shown_state().get_untracked(), State::Ready);
    }
}

#[test]
fn a_refusal_while_paused_shows_the_hubs_row_for_that_machine_alone() {
    let listed = listed(vec![
        agent("demo-laptop", AgentStatusDto::Pending, 5),
        agent("demo-mini", AgentStatusDto::Pending, 5),
    ]);
    listed.pause();
    // demo-laptop paired again under another key, demo-mini left, and
    // demo-desktop started to wait.
    let mut repaired = agent("demo-laptop", AgentStatusDto::Pending, 1);
    repaired.key = "key-again".to_owned();
    listed.read_after_refusal("agent-demo-laptop", "key-demo-laptop");
    listed.agents.set(vec![
        repaired.clone(),
        agent("demo-desktop", AgentStatusDto::Pending, 1),
    ]);
    listed.answered(false);
    let shown = listed.of(AgentStatusDto::Pending).get_untracked();
    assert_eq!(
        shown,
        [repaired, agent("demo-mini", AgentStatusDto::Pending, 5)]
    );
    listed.read_after_refusal("agent-demo-mini", "key-demo-mini");
    listed.answered(false);
    assert_eq!(hostnames(listed, AgentStatusDto::Pending), ["demo-laptop"]);
    assert!(listed.paused());
    assert_eq!(listed.pending(), 1);
}

#[test]
fn a_refusal_while_not_paused_changes_nothing() {
    let listed = listed(vec![agent("demo-laptop", AgentStatusDto::Pending, 5)]);
    listed.read_after_refusal("agent-demo-laptop", "key-demo-laptop");
    listed.answered(false);
    assert!(!listed.paused());
    assert_eq!(hostnames(listed, AgentStatusDto::Pending), ["demo-laptop"]);
}

/// A read that was out when the hub refused may have been read before
/// another tab acted: the refusal's row shows as the read after it finds
/// it, and later reads reach the paused copy no more.
#[test]
fn a_refusal_waits_for_the_read_it_asked_for() {
    let listed = listed(vec![agent("demo-laptop", AgentStatusDto::Pending, 5)]);
    listed.pause();
    listed.read_after_refusal("agent-demo-laptop", "key-demo-laptop");
    listed.agents.set(Vec::new());
    listed.answered(true);
    assert_eq!(hostnames(listed, AgentStatusDto::Pending), ["demo-laptop"]);
    listed
        .agents
        .set(vec![agent("demo-laptop", AgentStatusDto::Approved, 1)]);
    listed.answered(false);
    assert_eq!(hostnames(listed, AgentStatusDto::Approved), ["demo-laptop"]);
    listed.agents.set(Vec::new());
    listed.answered(false);
    assert_eq!(hostnames(listed, AgentStatusDto::Approved), ["demo-laptop"]);
}

/// Two refusals before the read they asked for answers: that read shows
/// both machines as it finds them, not only the first refused.
#[test]
fn refusals_of_two_machines_before_one_read_both_show_as_it_finds_them() {
    let listed = listed(vec![
        agent("demo-laptop", AgentStatusDto::Pending, 5),
        agent("demo-mini", AgentStatusDto::Pending, 5),
    ]);
    listed.pause();
    listed.read_after_refusal("agent-demo-laptop", "key-demo-laptop");
    listed.read_after_refusal("agent-demo-mini", "key-demo-mini");
    let mut repaired = agent("demo-laptop", AgentStatusDto::Pending, 1);
    repaired.key = "key-again".to_owned();
    listed.agents.set(vec![repaired.clone()]);
    listed.answered(false);
    assert_eq!(
        listed.of(AgentStatusDto::Pending).get_untracked(),
        [repaired]
    );
}

/// A refusal asks the reader for a read: what follows the asked reads
/// runs again on each refusal, and not before one.
#[test]
fn a_refusal_asks_whoever_follows_the_asked_reads() {
    let listed = listed(vec![agent("demo-laptop", AgentStatusDto::Pending, 5)]);
    let runs = AtomicUsize::new(0);
    let reader = Memo::new(move |_| {
        listed.track_asked();
        runs.fetch_add(1, Ordering::Relaxed) + 1
    });
    assert_eq!(reader.get_untracked(), 1);
    assert_eq!(reader.get_untracked(), 1);
    listed.read_after_refusal("agent-demo-laptop", "key-demo-laptop");
    assert_eq!(reader.get_untracked(), 2);
    listed.read_after_refusal("agent-demo-laptop", "key-demo-laptop");
    assert_eq!(reader.get_untracked(), 3);
}

/// A note of an old hub that ends asks the reader for a read, as a
/// refusal does, so the list drops the note (#2078).
#[test]
fn an_ended_note_of_an_old_hub_asks_whoever_follows_the_asked_reads() {
    let listed = listed(vec![agent("demo-laptop", AgentStatusDto::Approved, 5)]);
    let runs = AtomicUsize::new(0);
    let reader = Memo::new(move |_| {
        listed.track_asked();
        runs.fetch_add(1, Ordering::Relaxed) + 1
    });
    assert_eq!(reader.get_untracked(), 1);
    listed.read_again();
    assert_eq!(reader.get_untracked(), 2);
    listed.read_again();
    assert_eq!(reader.get_untracked(), 3);
}

/// A read that lands once Settings is left, and its lists with it,
/// changes nothing and doesn't panic.
#[test]
fn a_read_landing_after_settings_is_left_changes_nothing() {
    let owner = Owner::new();
    let listed = owner.with(|| {
        let listed = listed(vec![agent("demo-laptop", AgentStatusDto::Pending, 5)]);
        listed.pause();
        listed.read_after_refusal("agent-demo-laptop", "key-demo-laptop");
        listed
    });
    owner.cleanup();
    listed.read_after_refusal("agent-demo-laptop", "key-demo-laptop");
    listed.answered(false);
}

#[test]
fn paused_lists_count_what_waits() {
    let listed = listed(vec![agent("demo-laptop", AgentStatusDto::Pending, 5)]);
    listed.pause();
    assert_eq!(listed.pending(), 0);
    listed.agents.set(vec![
        agent("demo-laptop", AgentStatusDto::Pending, 10),
        agent("demo-desktop", AgentStatusDto::Pending, 1),
    ]);
    assert_eq!(listed.pending(), 1);
}

#[test]
fn an_approval_shows_at_once_paused_or_not() {
    let listed = listed(vec![
        agent("demo-laptop", AgentStatusDto::Pending, 5),
        agent("demo-desktop", AgentStatusDto::Pending, 5),
    ]);
    listed.approved("agent-demo-laptop", "key-demo-laptop");
    assert_eq!(hostnames(listed, AgentStatusDto::Pending), ["demo-desktop"]);
    let approved = listed.of(AgentStatusDto::Approved).get_untracked();
    assert_eq!(approved.len(), 1);
    assert_eq!(approved.first().map(|agent| agent.seconds_ago), Some(0));

    listed.pause();
    listed.approved("agent-demo-desktop", "key-demo-desktop");
    assert!(hostnames(listed, AgentStatusDto::Pending).is_empty());
    assert_eq!(
        hostnames(listed, AgentStatusDto::Approved),
        ["demo-laptop", "demo-desktop"]
    );
    assert_eq!(listed.pending(), 0);
    listed.resume();
    assert!(hostnames(listed, AgentStatusDto::Pending).is_empty());
}

#[test]
fn a_removal_drops_its_row_at_once_paused_or_not() {
    let listed = listed(vec![
        agent("demo-laptop", AgentStatusDto::Pending, 5),
        agent("demo-desktop", AgentStatusDto::Approved, 5),
        agent("demo-macbook", AgentStatusDto::Approved, 5),
    ]);
    listed.removed("agent-demo-laptop", "key-demo-laptop");
    assert!(hostnames(listed, AgentStatusDto::Pending).is_empty());
    assert_eq!(
        hostnames(listed, AgentStatusDto::Approved),
        ["demo-desktop", "demo-macbook"]
    );

    listed.pause();
    listed.removed("agent-demo-desktop", "key-demo-desktop");
    assert_eq!(
        hostnames(listed, AgentStatusDto::Approved),
        ["demo-macbook"]
    );
    listed.resume();
    assert_eq!(
        hostnames(listed, AgentStatusDto::Approved),
        ["demo-macbook"]
    );
}

/// A machine waiting after a recovery under `id` and `key`, named
/// `hostname`, flagged as sharing its machine ID.
fn recovered(hostname: &str, id: &str, key: &str) -> HubAgentDto {
    let mut row = agent(hostname, AgentStatusDto::Pending, 5);
    row.machine_id = id.to_owned();
    key.clone_into(&mut row.key);
    row.recovered = true;
    row.shares_id = true;
    row
}

/// The rows of `status` the page shows, by machine ID and key.
fn ids_and_keys(listed: Listed, status: AgentStatusDto) -> Vec<(String, String)> {
    listed
        .of(status)
        .get_untracked()
        .into_iter()
        .map(|row| (row.machine_id, row.key))
        .collect()
}

fn pair(id: &str, key: &str) -> (String, String) {
    (id.to_owned(), key.to_owned())
}

/// Two machines waiting after a recovery under one machine ID: a
/// rejection of one drops that row alone, paused or not, never the
/// other under the same ID.
#[test]
fn a_rejection_drops_only_the_row_under_its_id_and_key() {
    let listed = listed(vec![
        recovered("demo-laptop", "agent-twin", "key-laptop"),
        recovered("demo-copy", "agent-twin", "key-copy"),
        recovered("demo-nas", "agent-nas", "key-nas"),
    ]);
    listed.removed("agent-twin", "key-copy");
    assert_eq!(
        ids_and_keys(listed, AgentStatusDto::Pending),
        [
            pair("agent-twin", "key-laptop"),
            pair("agent-nas", "key-nas")
        ]
    );
    listed.pause();
    listed.removed("agent-twin", "key-laptop");
    assert_eq!(
        ids_and_keys(listed, AgentStatusDto::Pending),
        [pair("agent-nas", "key-nas")]
    );
    listed.resume();
    assert_eq!(
        ids_and_keys(listed, AgentStatusDto::Pending),
        [pair("agent-nas", "key-nas")]
    );
}

/// Two machines waiting under one machine ID: an approval of one marks
/// that row alone approved, and asks the reader for a read, since the
/// hub drops the others under its ID or its name with it.
#[test]
fn an_approval_marks_only_the_row_under_its_id_and_key_and_asks_a_read() {
    let listed = listed(vec![
        recovered("demo-laptop", "agent-twin", "key-laptop"),
        recovered("demo-copy", "agent-twin", "key-copy"),
    ]);
    let runs = AtomicUsize::new(0);
    let reader = Memo::new(move |_| {
        listed.track_asked();
        runs.fetch_add(1, Ordering::Relaxed) + 1
    });
    assert_eq!(reader.get_untracked(), 1);
    listed.approved("agent-twin", "key-laptop");
    assert_eq!(
        ids_and_keys(listed, AgentStatusDto::Approved),
        [pair("agent-twin", "key-laptop")]
    );
    assert_eq!(
        ids_and_keys(listed, AgentStatusDto::Pending),
        [pair("agent-twin", "key-copy")]
    );
    assert_eq!(reader.get_untracked(), 2, "a read is asked");
}

/// Paused, an approval of a machine waiting after a recovery shows in
/// the copy at once, and the read it asks for drops from the copy the
/// rows the hub dropped with it: the other under its machine ID, and
/// one flagged as sharing its name. A row under neither stays as the
/// copy holds it.
#[test]
fn a_paused_approval_drops_from_the_copy_the_rows_the_hub_dropped_with_it() {
    let mut stranger = recovered("Demo-Laptop", "agent-stranger", "key-stranger");
    stranger.shares_id = false;
    stranger.shares_name = true;
    let mut nas = recovered("demo-nas", "agent-nas", "key-nas");
    nas.shares_id = false;
    // Flagged as sharing a name with another machine, not the laptop.
    let mut mini = recovered("demo-mini", "agent-mini", "key-mini");
    mini.shares_id = false;
    mini.shares_name = true;
    let mut laptop = recovered("demo-laptop", "agent-twin", "key-laptop");
    laptop.shares_name = true;
    let listed = listed(vec![
        laptop.clone(),
        recovered("demo-copy", "agent-twin", "key-copy"),
        stranger,
        nas.clone(),
        mini.clone(),
    ]);
    listed.pause();
    listed.approved("agent-twin", "key-laptop");
    let shown = listed.of(AgentStatusDto::Approved).get_untracked();
    assert!(
        matches!(
            shown.as_slice(),
            [row] if !row.recovered && !row.shares_name && !row.shares_id
        ),
        "approved, its flags go from the copy: {shown:?}"
    );
    let mut approved = laptop;
    approved.status = AgentStatusDto::Approved;
    approved.shares_id = false;
    let mut aged = nas.clone();
    aged.seconds_ago = 60;
    let mut mini_aged = mini.clone();
    mini_aged.seconds_ago = 60;
    listed.agents.set(vec![approved, aged, mini_aged]);
    listed.answered(false);
    assert_eq!(
        ids_and_keys(listed, AgentStatusDto::Approved),
        [pair("agent-twin", "key-laptop")]
    );
    assert_eq!(
        listed.of(AgentStatusDto::Pending).get_untracked(),
        [nas, mini],
        "the NAS and the mini stay as the copy held them"
    );
    assert!(listed.paused());
}

/// Paused, a refused registered machine the hub lists under a new key
/// (paired again) shows as the hub lists it, even while the copy holds
/// a machine waiting after a recovery.
#[test]
fn a_refusal_of_a_registered_machine_beside_a_waiting_one_shows_its_new_key() {
    let waiting = recovered("demo-nas", "agent-nas", "key-nas");
    let listed = listed(vec![
        agent("demo-laptop", AgentStatusDto::Pending, 5),
        waiting.clone(),
    ]);
    listed.pause();
    let mut repaired = agent("demo-laptop", AgentStatusDto::Pending, 1);
    repaired.key = "key-again".to_owned();
    listed.read_after_refusal("agent-demo-laptop", "key-demo-laptop");
    listed.agents.set(vec![repaired.clone(), waiting.clone()]);
    listed.answered(false);
    assert_eq!(
        listed.of(AgentStatusDto::Pending).get_untracked(),
        [repaired, waiting]
    );
}

/// A refusal of one of two machines under one machine ID, paused, shows
/// that row as the hub lists it under its ID and key, never the other
/// row's key or name over it; the other row stays as the copy holds
/// it.
#[test]
fn a_refusal_shows_only_the_row_under_its_id_and_key() {
    let laptop = recovered("demo-laptop", "agent-twin", "key-laptop");
    let copy = recovered("demo-copy", "agent-twin", "key-copy");
    let listed = listed(vec![laptop.clone(), copy.clone()]);
    listed.pause();
    listed.read_after_refusal("agent-twin", "key-copy");
    let mut copy_now = copy;
    copy_now.shares_name = true;
    copy_now.seconds_ago = 60;
    let mut laptop_now = laptop.clone();
    laptop_now.seconds_ago = 60;
    laptop_now.shares_name = true;
    listed.agents.set(vec![laptop_now, copy_now.clone()]);
    listed.answered(false);
    assert_eq!(
        listed.of(AgentStatusDto::Pending).get_untracked(),
        [laptop.clone(), copy_now]
    );
    // The copy rejected meanwhile on another tab: it leaves the copy,
    // the laptop under the same ID stays.
    listed.read_after_refusal("agent-twin", "key-copy");
    listed.agents.set(vec![laptop.clone()]);
    listed.answered(false);
    assert_eq!(listed.of(AgentStatusDto::Pending).get_untracked(), [laptop]);
}

/// A refusal asks once per machine ID and key: the same pair twice
/// keeps one row, while another key or another ID keeps its own.
#[test]
fn a_refusal_asks_once_per_id_and_key() {
    let listed = Listed::new();
    listed.read_after_refusal("agent-twin", "key-laptop");
    listed.read_after_refusal("agent-twin", "key-laptop");
    listed.read_after_refusal("agent-twin", "key-copy");
    listed.read_after_refusal("agent-other", "key-laptop");
    assert_eq!(
        listed.refusals.with_value(Clone::clone),
        [
            pair("agent-twin", "key-laptop"),
            pair("agent-twin", "key-copy"),
            pair("agent-other", "key-laptop"),
        ]
    );
}

/// An approval drops every other row under its machine ID, the one it
/// approves never, even when that row isn't the one waiting after a
/// recovery, and a row under another ID with its key that shares its
/// name.
#[test]
fn dropped_with_drops_the_other_rows_never_the_approved_one() {
    let mut laptop = recovered("demo-laptop", "agent-twin", "key-laptop");
    laptop.recovered = false;
    let mut copy = recovered("demo-laptop", "agent-twin", "key-copy");
    copy.shares_name = true;
    let mut stranger = recovered("demo-laptop", "agent-stranger", "key-copy");
    stranger.shares_id = false;
    stranger.shares_name = true;
    assert_eq!(
        dropped_with(&[laptop, copy, stranger], "agent-twin", "key-copy"),
        Some(vec![
            pair("agent-twin", "key-laptop"),
            pair("agent-stranger", "key-copy"),
        ])
    );
}

/// The machine `hostname`, approved, flagged for a second computer the
/// hub refused `at`, when given.
fn flagged(hostname: &str, at: Option<&str>) -> HubAgentDto {
    let mut row = agent(hostname, AgentStatusDto::Approved, 60);
    row.second_machine_at = at.map(str::to_owned);
    row
}

/// A read says only the machines it newly flags: not one already
/// flagged, even refused again since, and not one whose flag went.
#[test]
fn a_read_says_only_the_machines_it_newly_flags() {
    let before = [
        flagged("demo-laptop", Some("2026-11-21T09:00:00Z")),
        flagged("demo-desktop", None),
        flagged("demo-server", Some("2026-11-21T09:00:00Z")),
    ];
    let now = [
        flagged("demo-laptop", Some("2026-11-21T09:30:00Z")),
        flagged("demo-desktop", Some("2026-11-21T09:40:00Z")),
        flagged("demo-server", None),
        flagged("demo-tablet", Some("2026-11-21T09:50:00Z")),
    ];
    assert_eq!(
        newly_refused(&before, &now),
        ["demo-desktop", "demo-tablet"]
    );
    assert!(newly_refused(&now, &now).is_empty());
}

/// The resume says each machine a read flagged while the lists were
/// paused; lists that aren't paused, or a copy taken before any read
/// answered, say none.
#[test]
fn a_refusal_while_paused_is_told_on_resume() {
    let listed = listed(vec![flagged("demo-laptop", None)]);
    assert!(listed.refused_while_paused().is_empty());
    listed.pause();
    listed
        .agents
        .set(vec![flagged("demo-laptop", Some("2026-11-21T10:00:30Z"))]);
    assert_eq!(listed.refused_while_paused(), ["demo-laptop"]);

    let early = Listed::new();
    early.pause();
    early
        .agents
        .set(vec![flagged("demo-laptop", Some("2026-11-21T10:00:30Z"))]);
    early.state.set(State::Ready);
    assert!(early.refused_while_paused().is_empty());
}

/// An approval made on the page keeps how long ago the hub refused a
/// second computer: the row's now stays the hub's, not when the machine
/// started waiting.
#[test]
fn an_approval_on_the_page_keeps_how_long_ago_a_refusal_was() {
    // Waiting since 10:00:00, read 3600 s later (11:00:00); refused at 10:30:00.
    let mut desktop = agent("demo-desktop", AgentStatusDto::Pending, 3600);
    desktop.second_machine_at = Some("2026-11-21T10:30:00Z".to_owned());
    let listed = listed(vec![desktop]);
    listed.pause();
    listed.approved("agent-demo-desktop", "key-demo-desktop");
    let approved = listed.of(AgentStatusDto::Approved).get_untracked();
    let note = approved.first().and_then(second_computer);
    assert_eq!(
        note.as_ref().map(said),
        Some(format!(
            "The hub refused another computer as demo-desktop 30 min 0 s ago. {POINTER}"
        ))
    );
}

/// The machine `demo-laptop`'s person said its previous hub is gone, at
/// `at`.
fn stated(mut row: HubAgentDto, at: &str) -> HubAgentDto {
    row.old_hub_gone = Some(api::OldHubGoneDto {
        fingerprint: None,
        stated_at: at.to_owned(),
        hold_until: None,
        shown_for: 3_600,
    });
    row
}

/// A read says a hold or an old hub's note the page didn't show, as the
/// row's note says it, once: not one that only ran on, a hold whose end
/// only moved, or a note that went (#2078, A3).
#[test]
fn a_read_says_only_the_notes_it_newly_shows() {
    let quiet = agent("demo-laptop", AgentStatusDto::Pending, 60);
    let both = stated(held("2026-11-08T13:00:00Z", 3_600), "2026-11-08T10:00:00Z");
    assert_eq!(
        newly_noted(
            std::slice::from_ref(&quiet),
            std::slice::from_ref(&both),
            None
        ),
        [
            old_hub_gone(&both, None).unwrap(),
            held_after_leaving(&both, None).unwrap()
        ]
    );
    let ran_on = stated(held("2026-11-08T13:01:00Z", 3_000), "2026-11-08T10:00:00Z");
    assert_eq!(
        newly_noted(
            std::slice::from_ref(&both),
            std::slice::from_ref(&ran_on),
            None
        ),
        []
    );
    let said_again = stated(held("2026-11-08T13:00:00Z", 3_600), "2026-11-08T11:00:00Z");
    assert_eq!(
        newly_noted(
            std::slice::from_ref(&both),
            std::slice::from_ref(&said_again),
            None
        ),
        [old_hub_gone(&said_again, None).unwrap()]
    );
    assert_eq!(
        newly_noted(
            std::slice::from_ref(&both),
            std::slice::from_ref(&quiet),
            None
        ),
        []
    );
}

/// The resume says each note a read brought while the lists were
/// paused; lists that aren't paused, or a copy taken before any read
/// answered, say none (#2078, A3).
#[test]
fn a_note_while_paused_is_told_on_resume() {
    let quiet = agent("demo-laptop", AgentStatusDto::Pending, 60);
    let now = held("2026-11-08T13:00:00Z", 3_600);
    let listed = listed(vec![quiet.clone()]);
    assert!(listed.noted_while_paused(None).is_empty());
    listed.pause();
    listed.agents.set(vec![now.clone()]);
    assert_eq!(
        listed.noted_while_paused(None),
        [held_after_leaving(&now, None).unwrap()]
    );

    let early = Listed::new();
    early.pause();
    early.agents.set(vec![now]);
    early.state.set(State::Ready);
    assert!(early.noted_while_paused(None).is_empty());
}

#[test]
fn a_recovered_machine_is_reviewed_by_what_it_shows_not_by_a_pairing() {
    let mut row = agent("laptop", AgentStatusDto::Pending, 5);
    assert_eq!(review_body(&row), msg::UI_MACHINES_REVIEW_BODY);
    assert_eq!(reject_body(&row), msg::UI_MACHINES_REJECT_BODY);
    row.recovered = true;
    assert_eq!(review_body(&row), msg::UI_MACHINES_REVIEW_BODY_RECOVERED);
    assert_eq!(reject_body(&row), msg::UI_MACHINES_REJECT_BODY_RECOVERED);
}

#[test]
fn two_rows_under_one_machine_id_get_distinct_control_ids() {
    let first = agent("laptop", AgentStatusDto::Pending, 5);
    let mut second = first.clone();
    second.key = "key-other".to_owned();
    assert_ne!(
        row_control_id("approve", &first),
        row_control_id("approve", &second)
    );
    assert_ne!(
        row_control_id("approve", &first),
        row_control_id("leave", &first)
    );
    assert_eq!(
        row_control_id("approve", &first),
        row_control_id("approve", &first.clone())
    );
}

fn words(id: l10n::MessageId, args: &[(&'static str, &str)]) -> Words {
    Words {
        id,
        args: args
            .iter()
            .map(|(name, value)| (*name, MsgArg::Text((*value).to_owned())))
            .collect(),
    }
}

/// A machine waiting after the recovery, its fingerprint grouped as the
/// Key cell shows it.
fn back(hostname: &str) -> HubAgentDto {
    let mut row = agent(hostname, AgentStatusDto::Pending, 5);
    row.recovered = true;
    row.fingerprint = "7K3Q-PX2M-9ABC".to_owned();
    row
}

fn lookalike(hostname: &str) -> LookalikeDto {
    LookalikeDto {
        machine_id: format!("agent-{hostname}"),
        hostname: hostname.to_owned(),
        last_seen: "2026-11-21T09:00:00Z".to_owned(),
    }
}

/// Each state a waiting row can be in notes what it is, in the table's
/// order: back after the recovery, its machine ID shared, its name
/// shared, the machine it looks like, a second computer refused.
#[test]
fn a_rows_notes_say_each_flag_in_order() {
    let plain = agent("laptop", AgentStatusDto::Pending, 5);
    let unknown = || words(msg::UI_MACHINES_SUMMARY_UNKNOWN_NOTE, &[]);
    assert_eq!(row_notes(&plain), [unknown()]);
    let mut paired_lookalike = plain.clone();
    paired_lookalike.looks_like = Some(lookalike("lapt0p"));
    assert_eq!(
        row_notes(&paired_lookalike),
        [
            words(msg::UI_MACHINES_LOOKS_LIKE, &[("hostname", "lapt0p")]),
            unknown(),
        ]
    );
    assert_eq!(
        row_notes(&back("laptop")),
        [words(msg::UI_MACHINES_RECOVERED, &[]), unknown()]
    );
    let mut both = back("laptop");
    both.shares_name = true;
    both.shares_id = true;
    both.looks_like = Some(lookalike("lapt0p"));
    assert_eq!(
        row_notes(&both),
        [
            words(msg::UI_MACHINES_RECOVERED, &[]),
            words(msg::UI_MACHINES_SHARES_ID, &[]),
            words(msg::UI_MACHINES_SHARES_NAME, &[]),
            words(msg::UI_MACHINES_LOOKS_LIKE, &[("hostname", "lapt0p")]),
            unknown(),
        ]
    );
    let mut refused = plain;
    refused.second_machine_at = Some("2026-11-21T10:00:00Z".to_owned());
    assert_eq!(
        row_notes(&refused),
        [
            second_computer(&refused).expect("the refusal's note"),
            unknown()
        ]
    );
}

/// An open review follows what its own machine says: another row under its
/// machine ID or its key isn't it, and a machine the rows no longer list
/// leaves the review as it was (#2218).
#[test]
fn a_review_follows_what_its_own_machine_says() {
    let said = |name: &str| {
        Some(api::PairingSummaryDto {
            pausing: vec![name.to_owned()],
            pausing_more: 0,
            hub_commands: true,
            left_out: vec![],
            left_out_more: 0,
            consent: false,
        })
    };
    let laptop = agent("laptop", AgentStatusDto::Pending, 5);
    let mut same_id = laptop.clone();
    same_id.key = "key-other".to_owned();
    same_id.summary = said("docs");
    let mut same_key = laptop.clone();
    same_key.machine_id = "agent-other".to_owned();
    same_key.summary = said("music");
    let others = [same_id, same_key];
    assert_eq!(summary_now(&laptop, &others), None);
    let mut now = laptop.clone();
    let rows = |now: &HubAgentDto| [others[0].clone(), others[1].clone(), now.clone()];
    assert_eq!(summary_now(&laptop, &rows(&now)), Some(None));
    now.summary = said("photos");
    assert_eq!(summary_now(&laptop, &rows(&now)), Some(said("photos")));
}

/// An open review tells every change of what its machine says, not only the
/// first, and shows how many there were; a read that says the same, or no
/// longer lists the machine, changes nothing it shows (#2218).
#[test]
fn a_review_tells_each_change_of_what_its_machine_says() {
    let saying = |name: &str| {
        let mut row = agent("laptop", AgentStatusDto::Pending, 5);
        row.summary = Some(api::PairingSummaryDto {
            pausing: vec![name.to_owned()],
            pausing_more: 0,
            hub_commands: true,
            left_out: vec![],
            left_out_more: 0,
            consent: false,
        });
        row
    };
    let opened = agent("laptop", AgentStatusDto::Pending, 5);
    let mut review = ReviewedSummary::opened(&opened);
    assert!(!review.tells(None), "as it opened");
    assert_eq!(review.changed(), None);
    for (rows, said, changes) in [
        (vec![opened.clone()], None, 0),
        (vec![saying("photos")], Some("photos"), 1),
        (vec![saying("photos")], Some("photos"), 1),
        (vec![saying("docs")], Some("docs"), 2),
        (vec![], Some("docs"), 2),
        (vec![opened.clone()], None, 3),
    ] {
        let before = review.changes;
        review = review.followed(&opened, &rows);
        assert_eq!(review.said, said.and_then(|name| saying(name).summary));
        assert_eq!(review.changes, changes);
        assert_eq!(review.tells(Some(before)), changes > before, "{rows:?}");
        let counted = Words {
            id: msg::UI_MACHINES_SUMMARY_CHANGES,
            args: vec![("count", MsgArg::Count(changes))],
        };
        assert_eq!(review.changed(), (changes > 0).then_some(counted));
    }
}

/// What an approved machine says of pairing isn't shown, so it is no change
/// a paused list waits to show (#2218).
#[test]
fn an_approved_machines_summary_is_no_change_of_its_row() {
    let before = agent("laptop", AgentStatusDto::Approved, 5);
    let mut now = before.clone();
    now.summary = Some(api::PairingSummaryDto {
        pausing: vec![],
        pausing_more: 0,
        hub_commands: true,
        left_out: vec![],
        left_out_more: 0,
        consent: false,
    });
    let held = Held {
        agents: vec![before],
        state: State::Ready,
    };
    assert_eq!(changes_since(&held, &[now], State::Ready), 0);
}

/// A waiting row with a summary no longer notes that it hasn't said, and
/// the review says what pauses, whether hub commands are on, and what the
/// report leaves out, with counts past the first four (#2218).
#[test]
fn a_summary_says_what_pauses_commands_and_what_is_left_out() {
    let mut row = agent("laptop", AgentStatusDto::Pending, 5);
    row.summary = Some(api::PairingSummaryDto {
        pausing: vec!["photos".to_owned(), "docs".to_owned()],
        pausing_more: 0,
        hub_commands: true,
        left_out: vec!["spare".to_owned()],
        left_out_more: 0,
        consent: false,
    });
    assert_eq!(row_notes(&row), []);
    assert_eq!(
        summary_paragraphs(row.summary.as_ref()),
        [
            words(
                msg::UI_MACHINES_SUMMARY_PAUSES,
                &[("names", "photos, docs")]
            ),
            words(msg::UI_MACHINES_SUMMARY_COMMANDS_ON, &[]),
            words(msg::UI_MACHINES_SUMMARY_LEFT_OUT, &[("names", "spare")]),
        ]
    );
    row.summary = Some(api::PairingSummaryDto {
        pausing: vec!["photos".to_owned()],
        pausing_more: 2,
        hub_commands: false,
        left_out: vec!["spare".to_owned()],
        left_out_more: 3,
        consent: false,
    });
    assert_eq!(
        summary_paragraphs(row.summary.as_ref()),
        [
            Words {
                id: msg::UI_MACHINES_SUMMARY_PAUSES_MORE,
                args: vec![
                    ("names", MsgArg::Text("photos".to_owned())),
                    ("more", MsgArg::Count(2)),
                ],
            },
            words(msg::UI_MACHINES_SUMMARY_COMMANDS_OFF, &[]),
            Words {
                id: msg::UI_MACHINES_SUMMARY_LEFT_OUT_MORE,
                args: vec![
                    ("names", MsgArg::Text("spare".to_owned())),
                    ("more", MsgArg::Count(3)),
                ],
            },
        ]
    );
    row.summary = Some(api::PairingSummaryDto {
        pausing: vec![],
        pausing_more: 0,
        hub_commands: false,
        left_out: vec![],
        left_out_more: 0,
        consent: false,
    });
    assert_eq!(
        summary_paragraphs(row.summary.as_ref()),
        [
            words(msg::UI_MACHINES_SUMMARY_PAUSES_NONE, &[]),
            words(msg::UI_MACHINES_SUMMARY_COMMANDS_OFF, &[]),
            words(msg::UI_MACHINES_SUMMARY_LEFT_OUT_NONE, &[]),
        ]
    );
    row.summary = Some(api::PairingSummaryDto {
        pausing: vec![],
        pausing_more: 0,
        hub_commands: true,
        left_out: vec![],
        left_out_more: 0,
        consent: true,
    });
    assert_eq!(
        summary_paragraphs(row.summary.as_ref()),
        [
            words(msg::UI_MACHINES_SUMMARY_PAUSES_NONE, &[]),
            words(msg::UI_MACHINES_SUMMARY_COMMANDS_ASK, &[]),
            words(msg::UI_MACHINES_SUMMARY_LEFT_OUT_NONE, &[]),
        ]
    );
    row.summary = None;
    assert_eq!(
        summary_paragraphs(row.summary.as_ref()),
        [words(msg::UI_MACHINES_SUMMARY_UNKNOWN, &[])]
    );
}

/// A row whose name or machine ID another shares has buttons named by
/// its key's first group, as its Key cell shows it; any other row's are
/// named by its hostname alone.
#[test]
fn a_shared_rows_buttons_are_told_apart_by_its_keys_first_group() {
    let plain = back("laptop");
    assert_eq!(
        action_words(&plain, RowAction::Approve, &[]),
        words(msg::UI_MACHINES_APPROVE, &[("hostname", "laptop")])
    );
    assert_eq!(
        action_words(&plain, RowAction::Reject, &[]),
        words(msg::UI_MACHINES_REJECT, &[("hostname", "laptop")])
    );
    let mut looks = back("laptop");
    looks.looks_like = Some(lookalike("lapt0p"));
    assert_eq!(
        action_words(&looks, RowAction::Approve, &[]),
        words(msg::UI_MACHINES_APPROVE, &[("hostname", "laptop")])
    );
    for flag in [0, 1] {
        let mut shared = back("laptop");
        shared.shares_name = flag == 0;
        shared.shares_id = flag == 1;
        let keyed = [("hostname", "laptop"), ("key", "7K3Q")];
        assert_eq!(
            action_words(&shared, RowAction::Approve, &[]),
            words(msg::UI_MACHINES_APPROVE_KEYED, &keyed)
        );
        assert_eq!(
            action_words(&shared, RowAction::Reject, &[]),
            words(msg::UI_MACHINES_REJECT_KEYED, &keyed)
        );
    }
    let approved = agent("nas", AgentStatusDto::Approved, 5);
    assert_eq!(
        action_words(&approved, RowAction::Remove, &[]),
        words(msg::UI_MACHINES_REMOVE, &[("hostname", "nas")])
    );
}

/// The review warns, after the fingerprint, of a machine ID shared
/// before a name shared, and of the lookalike last; a row with no flag
/// gets no warning.
#[test]
fn a_review_warns_of_each_flag_id_first() {
    assert_eq!(review_warnings(&back("laptop")), []);
    let mut all = back("laptop");
    all.shares_name = true;
    all.shares_id = true;
    all.looks_like = Some(lookalike("lapt0p"));
    assert_eq!(
        review_warnings(&all),
        [
            words(msg::UI_MACHINES_REVIEW_SHARES_ID, &[("hostname", "laptop")]),
            words(msg::UI_MACHINES_REVIEW_SHARES_NAME, &[]),
            words(
                msg::UI_MACHINES_REVIEW_LOOKALIKE_RECOVERED,
                &[("hostname", "lapt0p")]
            ),
        ]
    );
    let mut name = back("laptop");
    name.shares_name = true;
    assert_eq!(
        review_warnings(&name),
        [words(msg::UI_MACHINES_REVIEW_SHARES_NAME, &[])]
    );
    // A machine paired with a token is warned to check the pairing.
    let mut paired = agent("laptop", AgentStatusDto::Pending, 5);
    paired.looks_like = Some(lookalike("lapt0p"));
    assert_eq!(
        review_warnings(&paired),
        [words(
            msg::UI_MACHINES_REVIEW_LOOKALIKE,
            &[("hostname", "lapt0p")]
        )]
    );
}

/// Two flagged rows of one hostname whose fingerprints begin alike take
/// groups until their names differ; a row of another fingerprint takes
/// one, and a row of another hostname doesn't count.
#[test]
fn flagged_rows_whose_keys_begin_alike_take_more_groups() {
    let flagged = |machine_id: &str, key: &str, fingerprint: &str| {
        let mut row = back("laptop");
        row.machine_id = machine_id.to_owned();
        row.key = key.to_owned();
        row.fingerprint = fingerprint.to_owned();
        row.shares_id = true;
        row
    };
    let first = flagged("agent-twin", "key-1", "7K3Q-PX2M-9ABC");
    let second = flagged("agent-twin", "key-2", "7K3Q-PX2N-9ABC");
    let third = flagged("agent-other", "key-3", "M4RT-PX2M-9ABC");
    let mut elsewhere = flagged("agent-nas", "key-4", "7K3Q-PX2M-9ABD");
    elsewhere.hostname = "nas".to_owned();
    elsewhere.name_key = "nas".to_owned();
    let rows = [first.clone(), second.clone(), third.clone(), elsewhere];
    let key = |row: &HubAgentDto| {
        let said = action_words(row, RowAction::Approve, &rows);
        assert_eq!(said.id, msg::UI_MACHINES_APPROVE_KEYED);
        said.args
            .into_iter()
            .find(|(name, _)| *name == "key")
            .map(|(_, key)| key)
    };
    let text = |key: &str| Some(MsgArg::Text(key.to_owned()));
    assert_eq!(key(&first), text("7K3Q-PX2M"));
    assert_eq!(key(&second), text("7K3Q-PX2N"));
    assert_eq!(key(&third), text("M4RT"));
    // Two rows under one key, as a copy under another machine ID is,
    // take the whole fingerprint and the first groups of the machine ID
    // that tell them apart.
    let one = flagged(
        "0192ab34-5c6d-7e8f-9a0b-1c2d3e4f5a6b",
        "key-1",
        "7K3Q-PX2M-9ABC",
    );
    let copy = flagged(
        "0192ab34-ffff-7e8f-9a0b-1c2d3e4f5a6b",
        "key-1",
        "7K3Q-PX2M-9ABC",
    );
    let both = [one.clone(), copy.clone()];
    let reject = |id: &str| {
        words(
            msg::UI_MACHINES_REJECT_KEYED_ID,
            &[
                ("hostname", "laptop"),
                ("key", "7K3Q-PX2M-9ABC"),
                ("id", id),
            ],
        )
    };
    assert_eq!(
        action_words(&one, RowAction::Reject, &both),
        reject("0192ab34-5c6d")
    );
    assert_eq!(
        action_words(&copy, RowAction::Reject, &both),
        reject("0192ab34-ffff")
    );
    assert_ne!(
        action_words(&one, RowAction::Approve, &both),
        action_words(&copy, RowAction::Approve, &both)
    );
}

/// Two flagged rows whose hostnames are written apart but are one name
/// on the hub, by its name key, as "Café" composed and decomposed are,
/// are told apart as rows of one hostname are.
#[test]
fn rows_of_one_name_key_are_told_apart_however_written() {
    let cafe = |hostname: &str, machine_id: &str, fingerprint: &str| {
        let mut row = back(hostname);
        row.name_key = "caf\u{e9}".to_owned();
        row.machine_id = machine_id.to_owned();
        row.fingerprint = fingerprint.to_owned();
        row.shares_name = true;
        row
    };
    let composed = cafe("Caf\u{e9}", "agent-1", "7K3Q-PX2M-9ABC");
    let decomposed = cafe("Cafe\u{301}", "agent-2", "7K3Q-PX2N-9ABC");
    let rows = [composed.clone(), decomposed.clone()];
    let key = |row: &HubAgentDto| {
        action_words(row, RowAction::Approve, &rows)
            .args
            .into_iter()
            .find(|(name, _)| *name == "key")
            .map(|(_, key)| key)
    };
    assert_eq!(key(&composed), Some(MsgArg::Text("7K3Q-PX2M".to_owned())));
    assert_eq!(key(&decomposed), Some(MsgArg::Text("7K3Q-PX2N".to_owned())));
}

/// A flagged row whose fingerprint gives no group keeps the plain
/// name: there is no group to tell it apart by.
#[test]
fn a_flagged_row_whose_fingerprint_does_not_read_keeps_the_plain_name() {
    let mut row = back("laptop");
    row.shares_name = true;
    row.fingerprint = String::new();
    assert_eq!(
        action_words(&row, RowAction::Approve, std::slice::from_ref(&row)),
        words(msg::UI_MACHINES_APPROVE, &[("hostname", "laptop")])
    );
}

/// An approval made on the page drops the row's lookalike, as the hub
/// lists an approved machine with none.
#[test]
fn an_approval_on_the_page_drops_the_rows_lookalike() {
    let mut row = agent("lapt0p", AgentStatusDto::Pending, 5);
    row.looks_like = Some(lookalike("laptop"));
    let listed = listed(vec![row]);
    listed.approved("agent-lapt0p", "key-lapt0p");
    let shown = listed.of(AgentStatusDto::Approved).get_untracked();
    assert!(
        matches!(shown.as_slice(), [row] if row.looks_like.is_none()),
        "{shown:?}"
    );
}

/// The list's button shows only while two or more machines wait after the
/// recovery; one keeps its room, and none, or only machines paired with a
/// token, keep nothing.
#[test]
fn the_list_is_offered_at_two_machines_back_after_the_recovery() {
    let paired = agent("nas", AgentStatusDto::Pending, 5);
    assert_eq!(several_shown(&[]), SeveralShown::Hidden);
    assert_eq!(
        several_shown(std::slice::from_ref(&paired)),
        SeveralShown::Hidden
    );
    assert_eq!(
        several_shown(&[paired.clone(), back("laptop")]),
        SeveralShown::KeptRoom
    );
    assert_eq!(
        several_shown(&[back("laptop"), paired, back("desktop")]),
        SeveralShown::Offered
    );
}

/// The review lists the machines back after the recovery, in the table's
/// order, and no machine paired with a token.
#[test]
fn the_list_holds_the_machines_back_after_the_recovery_in_order() {
    let paired = agent("nas", AgentStatusDto::Pending, 5);
    let chosen = choosable(&[back("laptop"), paired, back("desktop")]);
    let names: Vec<&str> = chosen.iter().map(|row| row.hostname.as_str()).collect();
    assert_eq!(names, ["laptop", "desktop"]);
}

/// A box is named by its hostname, or told apart by its key's first
/// groups, and its machine ID's when the key is another's too, as the
/// row's Approve button is beside every waiting row, one paired with a
/// token included.
#[test]
fn a_box_is_named_as_its_rows_approve_button_is_told_apart() {
    let plain = back("laptop");
    assert_eq!(
        choice_words(&plain, std::slice::from_ref(&plain)),
        words(msg::UI_MACHINES_CHOOSE, &[("hostname", "laptop")])
    );
    let mut waiting = back("laptop");
    waiting.shares_name = true;
    let mut paired = agent("laptop", AgentStatusDto::Pending, 5);
    paired.machine_id = "agent-paired".to_owned();
    paired.key = "key-paired".to_owned();
    paired.fingerprint = "7K3Q-PX2N-9ABC".to_owned();
    let rows = [waiting.clone(), paired];
    assert_eq!(
        choice_words(&waiting, &rows),
        words(
            msg::UI_MACHINES_CHOOSE_KEYED,
            &[("hostname", "laptop"), ("key", "7K3Q-PX2M")]
        )
    );
    let twin = |machine_id: &str| {
        let mut row = back("laptop");
        row.machine_id = machine_id.to_owned();
        row.shares_name = true;
        row
    };
    let (one, copy) = (twin("0192ab34-5c6d"), twin("0192ab34-ffff"));
    assert_eq!(
        choice_words(&one, &[one.clone(), copy]),
        words(
            msg::UI_MACHINES_CHOOSE_KEYED_ID,
            &[
                ("hostname", "laptop"),
                ("key", "7K3Q-PX2M-9ABC"),
                ("id", "0192ab34-5c6d")
            ]
        )
    );
}

/// What a box says under its name: its machine ID, then each warning the
/// single review gives, in its order, and no note that it came back after
/// the recovery, which every box would carry.
#[test]
fn a_box_says_its_machine_id_then_the_reviews_warnings() {
    let id = |row: &HubAgentDto| {
        words(
            msg::UI_MACHINES_CHOOSE_ID,
            &[("id", row.machine_id.as_str())],
        )
    };
    let plain = back("laptop");
    assert_eq!(choice_description(&plain), [id(&plain)]);
    let mut flagged = back("laptop");
    flagged.shares_id = true;
    flagged.looks_like = Some(lookalike("lapt0p"));
    let mut said = vec![id(&flagged)];
    said.extend(review_warnings(&flagged));
    assert_eq!(said.len(), 3);
    assert_eq!(choice_description(&flagged), said);
}

/// The done line counts the machines approved.
#[test]
fn the_done_line_counts_the_machines_approved() {
    assert_eq!(
        approved_many(2),
        Words {
            id: msg::UI_MACHINES_SEVERAL_APPROVED,
            args: vec![("count", MsgArg::Count(2))],
        }
    );
}

/// The line draws nothing with no machine back after the recovery, keeps
/// its room with the button out of reach with one, and offers it with two.
#[test]
fn the_line_keeps_room_only_while_one_machine_is_back() {
    assert_eq!(SeveralShown::Hidden.reachable(), None);
    assert_eq!(SeveralShown::KeptRoom.reachable(), Some(false));
    assert_eq!(SeveralShown::Offered.reachable(), Some(true));
}

/// Only the ticked boxes are sent, in the review's order: an unticked
/// machine's fingerprint wasn't compared.
#[test]
fn only_the_ticked_machines_are_sent_in_order() {
    let rows = [back("laptop"), back("desktop"), back("nas")];
    let sent = ticked(rows.iter().zip([true, false, true]));
    let names: Vec<&str> = sent.iter().map(|row| row.hostname.as_str()).collect();
    assert_eq!(names, ["laptop", "nas"]);
    assert_eq!(ticked(rows.iter().zip([false; 3])), []);
}

/// Nothing ticked keeps the list from being sent, focus going to the first
/// box; so do two ticked under one machine ID, naming the later one, whose
/// box takes focus. Two ticked under two machine IDs, or one under a
/// shared ID left unticked, can be sent.
#[test]
fn none_ticked_or_two_under_one_machine_id_keep_the_list_from_being_sent() {
    let twin = |key: &str| {
        let mut row = back("laptop");
        row.machine_id = "agent-twin".to_owned();
        row.key = key.to_owned();
        row
    };
    let rows = [back("desktop"), twin("key-1"), back("nas"), twin("key-2")];
    let empty = choice_problem(rows.iter().zip([false; 4]), &[]);
    assert_eq!(empty, Some(ChoiceProblem::Empty));
    assert_eq!(empty.as_ref().map(ChoiceProblem::focused), Some(0));
    assert_eq!(
        empty.and_then(|problem| problem.words()),
        Some(words(msg::UI_MACHINES_CHOOSE_NONE, &[]))
    );
    let shared = choice_problem(rows.iter().zip([true, true, true, true]), &[]);
    assert_eq!(
        shared,
        Some(ChoiceProblem::SharedId {
            later: 3,
            hostname: "laptop".to_owned(),
        })
    );
    assert_eq!(shared.as_ref().map(ChoiceProblem::focused), Some(3));
    assert_eq!(
        shared.and_then(|problem| problem.words()),
        Some(words(
            msg::UI_MACHINES_CHOOSE_SHARED_ID,
            &[("hostname", "laptop")]
        ))
    );
    assert_eq!(
        choice_problem(rows.iter().zip([true, true, true, false]), &[]),
        None
    );
    assert_eq!(
        choice_problem(rows.iter().zip([false, false, true, true]), &[]),
        None
    );
}

/// A machine back after the recovery named `hostname` under `machine_id`,
/// with a key of its own.
fn twin_named(hostname: &str, machine_id: &str) -> HubAgentDto {
    let mut row = back(hostname);
    row.machine_id = machine_id.to_owned();
    row.key = format!("key-{machine_id}");
    row
}

/// A machine back after the recovery named `hostname` under `machine_id`,
/// whose name key, the hub's, is `name_key`.
fn hub_named(hostname: &str, machine_id: &str, name_key: &str) -> HubAgentDto {
    let mut row = twin_named(hostname, machine_id);
    name_key.clone_into(&mut row.name_key);
    row
}

/// A box is gone once the live rows no longer list its machine waiting
/// under its machine ID and key: approved, absent, or listed under another
/// key. The boxes still waiting aren't.
#[test]
fn the_boxes_whose_machine_no_longer_waits_are_gone() {
    let snapshot = [back("laptop"), back("desktop"), back("nas"), back("pi")];
    let mut approved = back("desktop");
    approved.status = AgentStatusDto::Approved;
    let mut rekeyed = back("pi");
    rekeyed.key = "key-other".to_owned();
    let live = [back("laptop"), approved, rekeyed];
    assert_eq!(gone_choices(&snapshot, &live), [1, 2, 3]);
    assert_eq!(gone_choices(&snapshot, &snapshot), Vec::<usize>::new());
}

/// Two ticked under one name, however its case is written, keep the list
/// from being sent, naming the later box, which takes focus and says it;
/// two under one machine ID say that first.
#[test]
fn two_ticked_under_one_name_keep_the_list_from_being_sent() {
    // One name written two ways, its accent composed and decomposed: the
    // hub's name key (NFC, then lowercase) is the same, which a page-local
    // lowercase of the hostnames isn't.
    let (composed, decomposed) = ("Caf\u{e9}", "cafe\u{301}");
    let rows = [
        back("desktop"),
        hub_named(composed, "agent-1", "caf\u{e9}"),
        hub_named(decomposed, "agent-2", "caf\u{e9}"),
    ];
    assert_ne!(composed.to_lowercase(), decomposed.to_lowercase());
    let shared = choice_problem(rows.iter().zip([true, true, true]), &[]);
    assert_eq!(
        shared,
        Some(ChoiceProblem::SharedName {
            later: 2,
            hostname: decomposed.to_owned(),
        })
    );
    assert_eq!(shared.as_ref().map(ChoiceProblem::focused), Some(2));
    let said = Some(words(
        msg::UI_MACHINES_CHOOSE_SHARED_NAME,
        &[("hostname", decomposed)],
    ));
    assert_eq!(shared.as_ref().and_then(ChoiceProblem::words), said);
    assert_eq!(shared.as_ref().and_then(ChoiceProblem::box_words), said);
    assert_eq!(
        choice_problem(rows.iter().zip([true, false, true]), &[]),
        None
    );
    // Hostnames equal in any case under two name keys are two names to the
    // hub, so the page sends them.
    let two_keys = [
        hub_named("laptop", "agent-1", "laptop"),
        hub_named("Laptop", "agent-2", "laptop-2"),
    ];
    assert_eq!(choice_problem(two_keys.iter().zip([true, true]), &[]), None);
    let same_id = [
        twin_named("laptop", "agent-1"),
        twin_named("laptop", "agent-1"),
    ];
    assert!(matches!(
        choice_problem(same_id.iter().zip([true, true]), &[]),
        Some(ChoiceProblem::SharedId { later: 1, .. })
    ));
}

/// A ticked box that no longer waits keeps the list from being sent: focus
/// goes to the first such box, which says it, and the group says nothing.
/// An unticked gone box doesn't, and none ticked is said first.
#[test]
fn a_ticked_gone_box_keeps_the_list_from_being_sent() {
    let rows = [back("laptop"), back("desktop"), back("nas")];
    let gone = choice_problem(rows.iter().zip([true, true, true]), &[2, 1]);
    assert_eq!(gone, Some(ChoiceProblem::Gone { first: 1 }));
    assert_eq!(gone.as_ref().map(ChoiceProblem::focused), Some(1));
    assert_eq!(gone.as_ref().and_then(ChoiceProblem::words), None);
    assert_eq!(
        gone.as_ref().and_then(ChoiceProblem::box_words),
        Some(gone_mark())
    );
    assert_eq!(gone_mark(), words(msg::UI_MACHINES_CHOOSE_GONE, &[]));
    assert_eq!(
        choice_problem(rows.iter().zip([true, false, false]), &[1, 2]),
        None
    );
    assert_eq!(
        choice_problem(rows.iter().zip([false; 3]), &[0]),
        Some(ChoiceProblem::Empty)
    );
    assert_eq!(ChoiceProblem::Empty.box_words(), None);
    let twins = [
        twin_named("laptop", "agent-1"),
        twin_named("laptop", "agent-1"),
    ];
    assert!(matches!(
        ChoiceProblem::SharedId { later: 1, hostname: "laptop".to_owned() }.box_words(),
        Some(said) if said.id == msg::UI_MACHINES_CHOOSE_SHARED_ID
    ));
    assert_eq!(
        choice_problem(twins.iter().zip([true, true]), &[1]),
        Some(ChoiceProblem::Gone { first: 1 })
    );
}

/// The hub's refusal of a machine that no longer waits, or whose name a
/// registered machine holds, falls on the ticked box under its machine ID;
/// one that names no ticked box falls on the first ticked box, and any
/// other refusal on no box.
#[test]
fn the_hubs_refusal_falls_on_the_box_it_names() {
    let rows = [
        twin_named("laptop", "agent-1"),
        back("desktop"),
        twin_named("laptop", "agent-2"),
        back("nas"),
    ];
    let ticks = [false, true, true, true];
    let named = |id: &str| vec![("machine_id".to_owned(), MsgArg::Text(id.to_owned()))];
    let gone = refused_choice(
        api::ErrorCode::ApprovalNotWaiting,
        &named("agent-2"),
        rows.iter().zip(ticks),
    );
    assert_eq!(gone, Some(RefusedChoice::Gone { at: 2 }));
    assert_eq!(gone.as_ref().map(RefusedChoice::focused), Some(2));
    assert_eq!(gone.as_ref().map(RefusedChoice::words), Some(gone_mark()));
    let mut taken_args = named("agent-nas");
    taken_args.push(("hostname".to_owned(), MsgArg::Text("nas".to_owned())));
    taken_args.push(("holder".to_owned(), MsgArg::Text("demo-nas".to_owned())));
    let taken = refused_choice(
        api::ErrorCode::ApprovalNameTaken,
        &taken_args,
        rows.iter().zip(ticks),
    );
    assert_eq!(
        taken,
        Some(RefusedChoice::NameTaken {
            at: 3,
            holder: "demo-nas".to_owned(),
        })
    );
    assert_eq!(taken.as_ref().map(RefusedChoice::focused), Some(3));
    assert_eq!(
        taken.as_ref().map(RefusedChoice::words),
        Some(words(
            msg::UI_MACHINES_CHOOSE_NAME_TAKEN,
            &[("holder", "demo-nas")]
        ))
    );
    assert_eq!(gone.as_ref().map(RefusedChoice::sticks), Some(true));
    assert_eq!(taken.as_ref().map(RefusedChoice::sticks), Some(false));
    // A refusal naming only an unticked box, or no machine at all, falls on
    // no box: the review's alert says it, and focus stays where it was.
    assert_eq!(
        refused_choice(
            api::ErrorCode::ApprovalNotWaiting,
            &named("agent-1"),
            rows.iter().zip(ticks),
        ),
        None
    );
    assert_eq!(
        refused_choice(
            api::ErrorCode::ApprovalNotWaiting,
            &[],
            rows.iter().zip(ticks),
        ),
        None
    );
    // A name-taken refusal that leaves out its holder names no one on the
    // box: the alert says the hub's sentence alone.
    assert_eq!(
        refused_choice(
            api::ErrorCode::ApprovalNameTaken,
            &named("agent-nas"),
            rows.iter().zip(ticks),
        ),
        None
    );
    assert_eq!(
        refused_choice(
            api::ErrorCode::ApprovalSelectionShared,
            &named("agent-2"),
            rows.iter().zip(ticks),
        ),
        None
    );
}

/// A press clears every box's error but a gone box's mark, so a problem the
/// reader fixed isn't said again: two ticked under one name, pressed, then
/// the earlier one unticked and pressed again, sends the list, the later
/// box's stale error cleared.
#[test]
fn a_press_clears_the_errors_the_reader_since_fixed() {
    let rows = [
        twin_named("laptop", "agent-1"),
        twin_named("laptop", "agent-2"),
    ];
    let first = pressed(
        rows.iter()
            .zip([true, true])
            .map(|(row, ticked)| (row, ticked, false)),
        &rows,
    );
    assert_eq!(
        first,
        Pressed {
            marks: vec![Mark::Cleared, Mark::Cleared],
            problem: Some(ChoiceProblem::SharedName {
                later: 1,
                hostname: "laptop".to_owned(),
            }),
        }
    );
    let again = pressed(
        rows.iter()
            .zip([false, true])
            .map(|(row, ticked)| (row, ticked, false)),
        &rows,
    );
    assert_eq!(
        again,
        Pressed {
            marks: vec![Mark::Cleared, Mark::Cleared],
            problem: None,
        }
    );
}

/// On a press, a box already marked gone stays gone, ticked or not, even
/// once the live rows list its machine waiting again; a box whose machine
/// the live rows, read on the press whether paused or not, no longer list
/// waiting becomes gone; and a ticked gone box keeps the list from being
/// sent while an unticked one doesn't.
#[test]
fn a_press_marks_the_boxes_whose_machine_no_longer_waits() {
    let rows = [back("laptop"), back("desktop"), back("nas")];
    let live = [back("laptop"), back("nas")];
    let unticked = pressed(
        [
            (&rows[0], true, false),
            (&rows[1], false, false),
            (&rows[2], false, true),
        ],
        &live,
    );
    assert_eq!(
        unticked,
        Pressed {
            marks: vec![Mark::Cleared, Mark::Gone, Mark::Gone],
            problem: None,
        }
    );
    let ticked = pressed(
        [
            (&rows[0], true, false),
            (&rows[1], true, false),
            (&rows[2], true, true),
        ],
        &live,
    );
    assert_eq!(ticked.marks, [Mark::Cleared, Mark::Gone, Mark::Gone]);
    assert_eq!(ticked.problem, Some(ChoiceProblem::Gone { first: 1 }));
    assert_eq!(
        pressed([(&rows[0], true, false)], &rows).marks,
        [Mark::Cleared]
    );
}

/// The boxes are marked gone as the live rows change only while the review
/// is open and no approval is on its way: the hub's own approval, which
/// takes the machines out of the list, marks none.
#[test]
fn boxes_are_marked_gone_only_while_the_review_holds_still() {
    let snapshot = [back("laptop"), back("desktop")];
    let live = [back("laptop")];
    assert_eq!(marked_live(&snapshot, &live, true, false), [1]);
    assert_eq!(
        marked_live(&snapshot, &live, true, true),
        Vec::<usize>::new()
    );
    assert_eq!(
        marked_live(&snapshot, &live, false, false),
        Vec::<usize>::new()
    );
    assert_eq!(
        marked_live(&snapshot, &snapshot, true, false),
        Vec::<usize>::new()
    );
}

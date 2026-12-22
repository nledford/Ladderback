use api::{MachinePlanDto, MachinePlansDto};

use super::*;

/// The hub's own machine as its card shows it, with `plans`, each its ID
/// and its last run's instant and status, if any.
fn machine(plans: &[(&str, Option<(&str, &str)>)]) -> HubMachineDto {
    HubMachineDto {
        machine_id: "agent-demo-hub".to_owned(),
        hostname: "demo-hub".to_owned(),
        last_seen: String::new(),
        online: true,
        zone: None,
        version: None,
        reports_dropped: 0,
        operations: Vec::new(),
        plans: Some(MachinePlansDto {
            plans: plans
                .iter()
                .map(|(plan, last)| MachinePlanDto {
                    plan: (*plan).to_owned(),
                    last_run: last.map(|(at, status)| MachinePlanRunDto {
                        at: at.to_owned(),
                        status: status.to_owned(),
                    }),
                    last_success: None,
                    next_run: None,
                })
                .collect(),
            left_out: 0,
            skipped_in_a_row: Vec::new(),
        }),
        progress: None,
        accepts: Vec::new(),
        coverage: None,
        repository_attention: Vec::new(),
        repository_attention_left_out: 0,
        refused_claims: Vec::new(),
        refused_connection: None,
    }
}

const EARLIER: &str = "2026-12-01T08:00:00Z";
const LATER: &str = "2026-12-03T09:00:00Z";
const LATEST: &str = "2026-12-03T10:00:00Z";

fn named(id: l10n::MessageId, plan: &str) -> Words {
    Words {
        id,
        args: vec![("plan", MsgArg::Text(plan.to_owned()))],
    }
}

/// A refusal's sentence, as the page puts the hub's code into words.
fn refusal() -> Sentence {
    Sentence {
        before: "The plan is already running.".to_owned(),
        detail: None,
    }
}

/// The line beside the button names the plan: starting while the request
/// is on its way, started once the hub answered; it gives way to the alert
/// when the hub didn't confirm the start or refused it.
#[test]
fn the_line_says_the_plans_backup_is_starting_then_started() {
    let mut start = Some(Start::pressed(1, "demo-home", None));
    let line = |start: &Option<Start>| start.as_ref().and_then(Start::line);
    assert_eq!(
        line(&start),
        Some(named(msg::UI_DASHBOARD_BACKUP_STARTING, "demo-home"))
    );
    assert!(start.as_ref().is_some_and(Start::on_its_way), "busy");
    assert!(Start::answered(&mut start, 1, Standing::Started));
    assert!(!start.as_ref().is_some_and(Start::on_its_way), "answered");
    assert_eq!(
        line(&start),
        Some(named(msg::UI_BACKUP_STARTED, "demo-home"))
    );
    for standing in [Standing::Unconfirmed, Standing::Refused(refusal())] {
        let mut start = Some(Start::pressed(1, "demo-home", None));
        assert!(Start::answered(&mut start, 1, standing.clone()));
        assert_eq!(line(&start), None, "{standing:?}");
    }
}

/// The room the line keeps holds both of a plan's lines.
#[test]
fn the_lines_of_a_plan_are_its_starting_and_its_started() {
    assert_eq!(
        lines_of("demo-docs"),
        [
            named(msg::UI_DASHBOARD_BACKUP_STARTING, "demo-docs"),
            named(msg::UI_BACKUP_STARTED, "demo-docs"),
        ]
    );
}

/// A start the hub didn't confirm is a warning, naming the plan and the
/// seconds waited, never a "didn't start"; a refusal is an error, naming
/// the plan, its own reason after it. Nothing is alerted while the start
/// is on its way or once it started.
#[test]
fn an_unconfirmed_start_warns_and_a_refused_one_keeps_its_reason() {
    let alert = |standing: Standing| {
        let mut start = Some(Start::pressed(4, "demo-home", None));
        assert!(Start::answered(&mut start, 4, standing));
        start.and_then(|start| start.alert(15))
    };
    assert_eq!(
        alert(Standing::Unconfirmed),
        Some(StartAlert {
            tone: AlertTone::Warning,
            words: Words {
                id: msg::UI_DASHBOARD_BACKUP_UNCONFIRMED,
                args: vec![
                    ("plan", MsgArg::Text("demo-home".to_owned())),
                    ("seconds", MsgArg::Count(15)),
                ],
            },
            refusal: None,
        })
    );
    assert_eq!(
        alert(Standing::Refused(refusal())),
        Some(StartAlert {
            tone: AlertTone::Error,
            words: named(msg::UI_DASHBOARD_BACKUP_REFUSED, "demo-home"),
            refusal: Some(refusal()),
        })
    );
    assert_eq!(alert(Standing::Started), None);
    assert_eq!(Start::pressed(4, "demo-home", None).alert(15), None);
}

/// An answer lands on its own press's start only: a later press's start
/// keeps how it stands, and a start that went stays gone.
#[test]
fn an_answer_lands_on_its_own_press_only() {
    let mut start = Some(Start::pressed(2, "demo-docs", None));
    assert!(!Start::answered(&mut start, 1, Standing::Unconfirmed));
    assert_eq!(
        start.as_ref().and_then(Start::line),
        Some(named(msg::UI_DASHBOARD_BACKUP_STARTING, "demo-docs"))
    );
    let mut gone = None;
    assert!(!Start::answered(&mut gone, 2, Standing::Started));
    assert_eq!(gone, None);
}

/// What the card says goes once the card shows the plan's run since the
/// press, running or ended; never for a queued run, which the card doesn't
/// show, another plan's run, the run the card showed at the press, nor
/// while the request is on its way.
#[test]
fn what_the_card_says_goes_once_it_shows_the_plans_run() {
    let at_press = machine(&[
        ("demo-home", Some((EARLIER, "succeeded"))),
        ("demo-docs", None),
    ]);
    for standing in [
        Standing::Started,
        Standing::Unconfirmed,
        Standing::Refused(refusal()),
    ] {
        let mut start = Some(Start::pressed(1, "demo-home", Some(&at_press)));
        assert!(Start::answered(&mut start, 1, standing.clone()));
        let Some(start) = start else {
            panic!("the start went");
        };
        assert!(!start.goes(&at_press), "{standing:?}: the run at the press");
        for (status, goes) in [
            ("queued", false),
            ("running", true),
            ("succeeded", true),
            ("failed", true),
        ] {
            let since = machine(&[("demo-home", Some((LATER, status))), ("demo-docs", None)]);
            assert_eq!(start.goes(&since), goes, "{standing:?}: {status}");
        }
        let other = machine(&[
            ("demo-home", Some((EARLIER, "succeeded"))),
            ("demo-docs", Some((LATER, "running"))),
        ]);
        assert!(!start.goes(&other), "{standing:?}: another plan's run");
    }
    let running = machine(&[("demo-home", Some((LATER, "running")))]);
    let starting = Start::pressed(1, "demo-home", Some(&at_press));
    assert!(!starting.goes(&running), "on its way");
}

/// A plan that had never run goes once its first run shows.
#[test]
fn a_plans_first_run_shows_too() {
    let never = machine(&[("demo-home", None)]);
    let mut start = Some(Start::pressed(1, "demo-home", Some(&never)));
    assert!(Start::answered(&mut start, 1, Standing::Started));
    let Some(start) = start else {
        panic!("the start went");
    };
    assert!(!start.goes(&never));
    assert!(start.goes(&machine(&[("demo-home", Some((LATER, "running")))])));
}

/// A run of the plan queued or running at the press isn't this press's:
/// its own end doesn't make what the card says go, a later run running
/// does, even one that starts the same instant the queued run was.
#[test]
fn a_run_on_its_way_at_the_press_goes_only_for_a_later_run_running() {
    for at_press in ["queued", "running"] {
        let before = machine(&[("demo-home", Some((EARLIER, at_press)))]);
        let mut start = Some(Start::pressed(1, "demo-home", Some(&before)));
        assert!(Start::answered(&mut start, 1, Standing::Unconfirmed));
        let Some(start) = start else {
            panic!("the start went");
        };
        for status in ["succeeded", "failed", "cancelled"] {
            let its_end = machine(&[("demo-home", Some((LATER, status)))]);
            assert!(!start.goes(&its_end), "{at_press}: that run {status}");
        }
        let later = machine(&[("demo-home", Some((LATEST, "running")))]);
        assert!(start.goes(&later), "{at_press}: a later run running");
    }
    let queued = machine(&[("demo-home", Some((EARLIER, "queued")))]);
    let mut start = Some(Start::pressed(1, "demo-home", Some(&queued)));
    assert!(Start::answered(&mut start, 1, Standing::Started));
    let Some(start) = start else {
        panic!("the start went");
    };
    let starts = machine(&[("demo-home", Some((EARLIER, "running")))]);
    assert!(start.goes(&starts), "a run running the same instant");
}

/// The run told apart is the one the hub's live machine had at the press,
/// while a pause holds the card at an older one: the held card's older run
/// doesn't make what the card says go, nor the live run once the resume
/// shows it; a run after it does.
#[test]
fn a_card_held_by_a_pause_shows_no_run_since_the_press() {
    let held = machine(&[("demo-home", Some((EARLIER, "succeeded")))]);
    let live = machine(&[("demo-home", Some((LATER, "succeeded")))]);
    let mut start = Some(Start::pressed(1, "demo-home", Some(&live)));
    assert!(Start::answered(&mut start, 1, Standing::Unconfirmed));
    let Some(start) = start else {
        panic!("the start went");
    };
    assert!(!start.goes(&held), "the held card's older run");
    assert!(!start.goes(&live), "the live run, once the resume shows it");
    let since = machine(&[("demo-home", Some((LATEST, "succeeded")))]);
    assert!(start.goes(&since), "a run since");
}

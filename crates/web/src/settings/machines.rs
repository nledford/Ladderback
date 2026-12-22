//! The Machines tab's machines, on a hub (§16, decision 121, "Waiting for
//! approval"): the machines waiting for approval, each with its hostname,
//! agent ID, key fingerprint in full, how long it has waited and a note when
//! its hostname looks like another machine's, and the machines approved.
//! A machine under whose ID the hub refused a second computer says so in its
//! note in either table, with how long ago, and a warning above the tables
//! names it and gives the two ways back (decision 150).
//! Approve opens a review that names the machine, shows its fingerprint to
//! compare with the machine's own screen, says what pairing changes on it
//! (#2218) and asks for the step-up each time; it starts on Cancel. The page
//! approves the agent ID under the key it listed, never a hostname alone
//! (decision 120, "Pending approval"). Reject,
//! beside Approve, and Remove, on each approved machine, open a review of
//! their own that names the machine and shows its fingerprint, with no
//! step-up: either only takes authority away (decision 154).
//!
//! The list is read when the tab is built (Settings builds every tab's panel
//! once, so this one listens while another tab is shown too), again each
//! time the events stream opens, the first time and after a reconnect, and
//! at once after an approval. Between reads, the hub's events say when a
//! machine starts waiting for approval, is approved or is removed (#569):
//! each reads the list again, and a machine that starts waiting is said
//! politely while the tables aren't paused, as is a note a read newly brings,\n//! an old hub's or a hold after leaving (#2078). "Pause live updates" holds both
//! tables still, and the unused pairing tokens' list below the token form
//! (A3, decision 65); what they show while paused, and what the resume
//! says, is `machines_list.rs`'s and `pairing/unused.rs`'s. The same stream
//! asks that list to be read again. A link leads to the hub's dashboard,
//! its start page (§16, decision 173).
//!
//! While the hub is in recovery mode, read when the tab is built, a warning
//! leads the tab: a machine proved a lease the hub doesn't count, as after
//! a restore from an older backup, so it grants and renews none. Its button
//! opens a review that asks for the step-up, as an approval does, and ends
//! recovery mode once the person confirms the old hub is stopped or gone
//! (decision 137). On another computer than its data folder records, the
//! warning says so and names `ladderback hub-recover`, the only way out
//! there, with no button.
//!
//! While two or more machines wait after the hub's recovery, "Approve
//! several machines" above the waiting table opens a review of them all,
//! each with a checkbox, that approves the ones chosen with one step-up
//! (decision 185; `machines/several.rs`).

use std::sync::Arc;
use std::time::Duration;

use api::{
    AgentStatusDto, ApproveAgentDto, EndRecoveryDto, ErrorCode, HUB_MACHINES_PATH,
    HUB_RECOVERY_CONFIRMATION_PATH, HUB_RECOVERY_PATH, HubAgentDto, HubAgentsDto, HubRecoveryDto,
    MsgArg, RemoveAgentDto, machine_approval_path, machine_rejection_path, machine_removal_path,
};
use l10n::{Localizer, msg};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::announcer::Politeness;
use crate::backend::Rereads;
use crate::components::alert::rules::AlertTone;
use crate::components::button::Content;
use crate::components::link::rules::{Destination, LinkPlacement, Matching};
use crate::components::{
    ACTIONS, Alert, Button, Column, Confirmation, Fingerprint, Link, Name, PauseUpdates,
    ReviewDialog, RowNote, Sentences, State, StepUp, StepUpField, Table, Working,
    dialog_refusal_alert, focus_element,
};
use crate::live::{DialogRegion, reply, say};
use crate::machines_list::{
    Heard, Listed, ReviewedSummary, RowAction, WaysBack, action_words, heard, held_after_leaving,
    in_viewer_zone, newly_noted, newly_refused, old_hub_gone, read_again_in, reject_body,
    review_body, review_warnings, row_control_id, row_notes, shown_ms, summary_paragraphs,
    ways_back,
};
use crate::pairing::unused::UnusedTokens;
use crate::pairing::{Paired, paired};
use crate::pause;
use crate::recovery_hold::{HoldLine, hold_news, hold_words, recovery_ended};
use crate::recovery_kit_page::KitSection;
use crate::repositories::Sentence;
use crate::routes::{refused_sentence, text_with};
use crate::text;
use crate::variants::{Rem, Size, Tone};
use crate::visit::Visit;
use crate::wording::Words;
use crate::ws::{self, Posted};

mod several;

use several::{SeveralReview, approve_several, open_review, several_line, several_review};

/// The waiting machines' heading, which names their table and takes focus
/// when the review's way back is gone: the machine it approved has left the
/// table.
const WAITING_HEADING_ID: &str = "machines-waiting-heading";
/// The approved machines' heading, which names their table.
const APPROVED_HEADING_ID: &str = "machines-approved-heading";
/// What the review says first, its description.
const REVIEW_BODY_ID: &str = "machines-review-body";
/// What the review of rejecting or removing a machine says first.
const LEAVE_BODY_ID: &str = "machines-leave-body";
/// The review's step-up field, where focus goes when the step-up is refused.
const STEP_UP_ID: &str = "machines-confirmation";
/// The banner beside the pause button while the tables are paused.
const PAUSED_ID: &str = "machines-paused";
/// How long one read of the list may take before it counts as unanswered.
const READ_PATIENCE: Duration = Duration::from_secs(5);
/// How often the tab reads the hub's recovery hold again while it stays
/// open. The hub counts the hold only while it runs, so the page asks it
/// rather than counting down by its own clock (decision 185).
const HOLD_READ_EVERY: Duration = Duration::from_secs(5 * 60);
/// How long the tab waits before it asks again after a read that went
/// unanswered while none had answered: the "few seconds" it says.
const ASK_AGAIN: Duration = Duration::from_secs(3);
/// The recovery-mode notice's heading, which names its section.
const RECOVERY_HEADING_ID: &str = "machines-recovery-heading";
/// The button that opens the review of ending recovery mode, where focus
/// returns when the review is dismissed.
const RECOVERY_BUTTON_ID: &str = "machines-end-recovery";
/// What the review of ending recovery mode says first.
const RECOVERY_BODY_ID: &str = "machines-recovery-body";
/// That review's step-up field.
const RECOVERY_STEP_UP_ID: &str = "machines-recovery-confirmation";

/// The id of `row`'s Approve button, where focus returns when its review
/// is dismissed.
fn approve_id(row: &HubAgentDto) -> String {
    row_control_id("approve", row)
}

/// The id of `row`'s Reject or Remove button, where focus returns when its
/// review is dismissed.
fn leave_id(row: &HubAgentDto) -> String {
    row_control_id("leave", row)
}

/// What rejecting a waiting machine, or removing an approved one, says, the
/// heading of its table, where focus goes once its row is gone, and where
/// the page asks for it: a rejection takes only a machine that still waits,
/// so one another tab approved meanwhile stays (decision 154, as amended).
struct LeaveWords {
    action: RowAction,
    title: l10n::MessageId,
    body: l10n::MessageId,
    working: l10n::MessageId,
    done: l10n::MessageId,
    heading: &'static str,
    path: fn(&str) -> String,
}

impl LeaveWords {
    fn of(row: &HubAgentDto) -> Self {
        match row.status {
            AgentStatusDto::Pending => Self {
                action: RowAction::Reject,
                title: msg::UI_MACHINES_REJECT_TITLE,
                body: reject_body(row),
                working: msg::UI_MACHINES_REJECTING,
                done: msg::UI_MACHINES_REJECTED,
                heading: WAITING_HEADING_ID,
                path: machine_rejection_path,
            },
            AgentStatusDto::Approved => Self {
                action: RowAction::Remove,
                title: msg::UI_MACHINES_REMOVE_TITLE,
                body: msg::UI_MACHINES_REMOVE_BODY,
                working: msg::UI_MACHINES_REMOVING,
                done: msg::UI_MACHINES_REMOVED,
                heading: APPROVED_HEADING_ID,
                path: machine_removal_path,
            },
        }
    }
}

/// What `id` says of a machine named `hostname`.
pub(super) fn of_machine(localizer: &Localizer, id: l10n::MessageId, hostname: &str) -> String {
    text_with(
        localizer,
        id,
        &[("hostname", MsgArg::Text(hostname.to_owned()))],
    )
}

/// Reads the list into `listed`, paced by `rereads` (`ws::reread_hub`). A
/// read that brings in a refused second computer the tables didn't show is
/// said politely, unless the tables are paused, whose resume says it, or it
/// is the first answer, whose warnings are the page's own.
fn read(listed: Listed, rereads: StoredValue<Rereads>, visit: &Visit, localizer: &Arc<Localizer>) {
    let localizer = Arc::clone(localizer);
    ws::reread_hub(
        format!("{}{HUB_MACHINES_PATH}", ws::origin()),
        rereads,
        visit,
        (READ_PATIENCE, ASK_AGAIN),
        move |read: Option<HubAgentsDto>| {
            let answered = read.is_some();
            let before = (listed.state.try_get_untracked() == Some(State::Ready)
                && !listed.paused_untracked())
            .then(|| listed.agents.try_get_untracked())
            .flatten();
            let waiting = listed.land(read.map(|read| read.machines));
            if answered {
                let owed = rereads.try_with_value(Rereads::owes).unwrap_or(false);
                listed.answered(owed);
            }
            if let Some(before) = before {
                let now = listed.agents.try_get_untracked().unwrap_or_default();
                say_refused(&localizer, newly_refused(&before, &now));
                let viewer = l10n::viewer_zone();
                say_noted(&localizer, newly_noted(&before, &now, viewer.as_ref()));
            }
            waiting
        },
    );
}

/// Says politely, one by one, that the hub refused a second computer as each
/// of `hostnames`: the warnings they bring are no live region (A3).
fn say_refused(localizer: &Localizer, hostnames: Vec<String>) {
    for hostname in hostnames {
        let words = of_machine(localizer, msg::UI_MACHINES_SECOND_COMPUTER_SAID, &hostname);
        say(Politeness::Polite, &words);
    }
}

/// Says politely, one by one, each note a read newly brought, an old hub's
/// or a hold after leaving, as its row says it: a row's note is no live
/// region (A3, #2078).
fn say_noted(localizer: &Localizer, notes: Vec<Words>) {
    for words in notes {
        say(
            Politeness::Polite,
            &text_with(localizer, words.id, &words.args),
        );
    }
}

/// Reads the list into `listed` now, and again when the events stream
/// opens, when an event of the hub's asks for it and when a refusal does,
/// until Settings is left, paused or not: a pause holds what the page
/// shows, not the reads. A machine that starts waiting is said politely
/// unless the tables are paused, whose resume counts it instead. The
/// stream's opening and a machine that may have used a token ask the unused
/// `tokens` to be read again too, and such a machine goes to `on_paired`,
/// for the pairing dialog to follow, so the tab holds one stream.
fn follow(
    localizer: &Arc<Localizer>,
    listed: Listed,
    tokens: UnusedTokens,
    on_paired: Callback<Paired>,
) {
    let rereads = StoredValue::new(Rereads::default());
    let (visit, departure) = Visit::begin();
    on_cleanup(move || drop(departure));
    read(listed, rereads, &visit, localizer);
    // A refusal's read, here or in the pairing dialog, goes through the
    // same reader, so it lands in turn with the others.
    let (asking, asked_by) = (visit.clone(), Arc::clone(localizer));
    Effect::new(move |seen: Option<()>| {
        listed.track_asked();
        if seen.is_some() {
            read(listed, rereads, &asking, &asked_by);
        }
    });
    // The list is read again when the first note of an old hub it shows
    // ends, which the hub then no longer lists (#2078): one timer, set again
    // at each answer.
    let ending = StoredValue::new(None::<TimeoutHandle>);
    let end_ending = move || {
        if let Some(Some(handle)) = ending.try_update_value(Option::take) {
            handle.clear();
        }
    };
    on_cleanup(end_ending);
    Effect::new(move |_| {
        let after = listed.agents.with(|agents| read_again_in(agents));
        end_ending();
        if let Some(after) = after
            && let Ok(handle) = set_timeout_with_handle(move || listed.read_again(), after)
        {
            ending.set_value(Some(handle));
        }
    });
    let localizer = Arc::clone(localizer);
    let (opening, hearing) = (visit.clone(), visit.clone());
    let (opened, heard_by) = (Arc::clone(&localizer), Arc::clone(&localizer));
    ws::listen(
        &ws::origin(),
        &visit,
        move || {
            read(listed, rereads, &opening, &opened);
            tokens.ask();
        },
        move |event| {
            if let Some(paired) = paired(&event) {
                tokens.ask();
                on_paired.run(paired);
            }
            match heard(&event) {
                Heard::Nothing => {}
                Heard::ReadAgain => read(listed, rereads, &hearing, &heard_by),
                Heard::Waiting(hostname) => {
                    if !listed.paused_untracked() {
                        let words =
                            of_machine(&localizer, msg::UI_MACHINES_STARTED_WAITING, &hostname);
                        say(Politeness::Polite, &words);
                    }
                    read(listed, rereads, &hearing, &heard_by);
                }
            }
        },
    );
}

/// The Machines tab's tables, and "Pause live updates", which holds the
/// unused `tokens` still with them (A3). The tab reads the machines into
/// `listed`, which the pairing dialog shares, and hands it each machine
/// that pairs (`on_paired`).
#[component]
pub(crate) fn Machines(
    localizer: Arc<Localizer>,
    step_up: StepUp,
    tokens: UnusedTokens,
    listed: Listed,
    on_paired: Callback<Paired>,
) -> impl IntoView {
    let t = {
        let localizer = Arc::clone(&localizer);
        move |id| text(&localizer, id)
    };
    follow(&localizer, listed, tokens, on_paired);
    let (pause_label, paused_said) = (
        text(&localizer, msg::UI_LIVE_PAUSE),
        text(&localizer, msg::UI_LIVE_PAUSED),
    );
    let banner_localizer = Arc::clone(&localizer);
    let resume_localizer = Arc::clone(&localizer);
    let on_resume = Callback::new(move |()| {
        say_refused(&resume_localizer, listed.refused_while_paused());
        let viewer = l10n::viewer_zone();
        say_noted(
            &resume_localizer,
            listed.noted_while_paused(viewer.as_ref()),
        );
        tokens.resume();
        let words = listed.resume();
        text_with(&resume_localizer, words.id, &words.args)
    });
    let chosen = RwSignal::new(None::<HubAgentDto>);
    let open = RwSignal::new(false);
    let confirmation = RwSignal::new(String::new());
    let step_up_error = RwSignal::new(None::<String>);
    let problem = RwSignal::new(None::<Sentence>);
    let said = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);

    let choose = Callback::new(move |agent: HubAgentDto| {
        // The step-up is asked for again each time (decision 121).
        confirmation.set(String::new());
        step_up_error.set(None);
        problem.set(None);
        chosen.set(Some(agent));
        open.set(true);
    });

    let approve_localizer = Arc::clone(&localizer);
    let approve = Callback::new(move |()| {
        let Some(agent) = chosen.get_untracked() else {
            return;
        };
        if busy.get_untracked() {
            return;
        }
        problem.set(None);
        step_up_error.set(None);
        let typed = confirmation.get_untracked();
        // The review always asks for the step-up (decision 193): with
        // nothing typed, it says so as it says a wrong one, and asks the
        // hub nothing, so no same-sitting approval is spent here.
        if typed.is_empty() {
            step_up_error.set(Some(text(
                &approve_localizer,
                msg::UI_MACHINES_STEP_UP_FAILED,
            )));
            focus_element(STEP_UP_ID);
            return;
        }
        let ask = ApproveAgentDto {
            key: agent.key.clone(),
            confirmation: typed,
        };
        confirmation.set(String::new());
        busy.set(true);
        let localizer = Arc::clone(&approve_localizer);
        spawn_local(async move {
            let url = format!(
                "{}{}",
                ws::origin(),
                machine_approval_path(&agent.machine_id)
            );
            let answer = ws::post(&url, &ask).await;
            if busy.try_set(false).is_some() {
                // The tab was left while the approval was on its way.
                return;
            }
            match answer {
                Some(Posted::Done(_)) => {
                    listed.approved(&agent.machine_id, &agent.key);
                    let words = of_machine(&localizer, msg::UI_MACHINES_APPROVED, &agent.hostname);
                    // Said through the announcer: the line below is set
                    // while the modal still makes it inert, so it changes
                    // no live region a reader hears.
                    reply(Politeness::Polite, &words);
                    said.set(Some(words));
                    open.set(false);
                    // The hub's `AgentApproved` reads the list again.
                }
                Some(Posted::Refused(ErrorCode::StepUpFailed, ..)) => {
                    step_up_error.set(Some(text(&localizer, msg::UI_MACHINES_STEP_UP_FAILED)));
                    focus_element(STEP_UP_ID);
                }
                Some(Posted::Refused(code, args, detail)) => {
                    let args = in_viewer_zone(args, l10n::viewer_zone().as_ref());
                    problem.set(Some(refused_sentence(
                        &localizer,
                        code,
                        &args,
                        detail.as_deref(),
                    )));
                    // The list may have changed under the review: another
                    // tab approved it, or it paired again under a new key.
                    // The refusal answers the reader, so that row shows as
                    // the read it asks for finds it, even while paused.
                    listed.read_after_refusal(&agent.machine_id, &agent.key);
                }
                None => problem.set(Some(Sentence::new(
                    &text(&localizer, msg::UI_PAIRING_UNANSWERED),
                    None,
                ))),
            }
        });
    });

    let leaving = RwSignal::new(None::<HubAgentDto>);
    let leave_open = RwSignal::new(false);
    let leave_problem = RwSignal::new(None::<Sentence>);
    let leave_busy = RwSignal::new(false);
    let choose_leave = Callback::new(move |agent: HubAgentDto| {
        leave_problem.set(None);
        leaving.set(Some(agent));
        leave_open.set(true);
    });
    let leave_localizer = Arc::clone(&localizer);
    let leave = Callback::new(move |()| {
        let Some(agent) = leaving.get_untracked() else {
            return;
        };
        if leave_busy.get_untracked() {
            return;
        }
        leave_problem.set(None);
        let ask = RemoveAgentDto {
            key: agent.key.clone(),
        };
        leave_busy.set(true);
        let localizer = Arc::clone(&leave_localizer);
        spawn_local(async move {
            let words = LeaveWords::of(&agent);
            let url = format!("{}{}", ws::origin(), (words.path)(&agent.machine_id));
            let answer = ws::post(&url, &ask).await;
            if leave_busy.try_set(false).is_some() {
                // The tab was left while the removal was on its way.
                return;
            }
            match answer {
                Some(Posted::Done(_)) => {
                    listed.removed(&agent.machine_id, &agent.key);
                    let said_now = of_machine(&localizer, words.done, &agent.hostname);
                    // Said through the announcer, as an approval is.
                    reply(Politeness::Polite, &said_now);
                    said.set(Some(said_now));
                    leave_open.set(false);
                    // The hub's `AgentRemoved` reads the list again.
                }
                Some(Posted::Refused(code, args, detail)) => {
                    leave_problem.set(Some(refused_sentence(
                        &localizer,
                        code,
                        &args,
                        detail.as_deref(),
                    )));
                    // Another tab removed it or approved it, or it paired
                    // again under a new key: the row shows as the read it
                    // asks for finds it.
                    listed.read_after_refusal(&agent.machine_id, &agent.key);
                }
                None => leave_problem.set(Some(Sentence::new(
                    &text(&localizer, msg::UI_PAIRING_UNANSWERED),
                    None,
                ))),
            }
        });
    });

    // Each table's rows, which a row's button names are told apart beside.
    let (waiting_rows, approved_rows) = (
        listed.of(AgentStatusDto::Pending),
        listed.of(AgentStatusDto::Approved),
    );
    // The review of approving several machines back after the recovery,
    // holding the rows shown as it opened (decision 185).
    let several = SeveralReview::new();
    let open_several = open_review(several, waiting_rows);
    let approve_many = approve_several(&localizer, several, listed, said);
    let (waiting_header, waiting_columns) =
        waiting_columns(&localizer, choose, choose_leave, waiting_rows);
    let (approved_header, approved_columns) =
        approved_columns(&localizer, choose_leave, approved_rows);
    let (waiting_note, approved_note) = (leaving_note(&localizer), leaving_note(&localizer));
    let review_localizer = Arc::clone(&localizer);
    let several_localizer = Arc::clone(&localizer);
    let several_step_up = step_up.clone();
    let several_button = several_line(&localizer, waiting_rows, open_several);
    let leave_review_localizer = Arc::clone(&localizer);
    let link_localizer = Arc::clone(&localizer);
    let dashboard_link = t(msg::UI_MACHINES_DASHBOARD_LINK);
    let recovery = recovery_notice(&localizer, step_up.clone());
    let kit_localizer = Arc::clone(&localizer);
    // One warning for each machine the hub refused a second computer for,
    // in the tables' order, as the rows the tables show (paused or not).
    // Drawn again only when they change, so a read that changes none keeps
    // a selection of the command, or a screen reader's place in it.
    let warnings = {
        let (waiting, approved) = (waiting_rows, approved_rows);
        let warned = Memo::new(move |_| {
            let (waiting, approved) = (waiting.get(), approved.get());
            ways_back(waiting.iter().chain(&approved))
        });
        let localizer = Arc::clone(&localizer);
        move || {
            warned
                .get()
                .into_iter()
                .map(|ways| ways_back_alert(&localizer, ways))
                .collect_view()
        }
    };
    view! {
        {recovery}
        <KitSection localizer=kit_localizer />
        <PauseUpdates
            label=pause_label
            paused_said=paused_said
            paused=Signal::derive(move || listed.paused())
            banner=Signal::derive(move || {
                let words = pause::banner(listed.pending().saturating_add(tokens.pending()));
                text_with(&banner_localizer, words.id, &words.args)
            })
            banner_id=PAUSED_ID
            on_pause=Callback::new(move |()| {
                listed.pause();
                tokens.pause();
            })
            on_resume=on_resume
        />
        <p>{move || said.get()}</p>
        <p>
            {Destination::route("/", Matching::Exact)
                .map(|to| {
                    view! {
                        <Link
                            to=to
                            localizer=Arc::clone(&link_localizer)
                            placement=LinkPlacement::InText
                        >
                            {dashboard_link}
                        </Link>
                    }
                })}
        </p>
        {warnings}
        <h3 id=WAITING_HEADING_ID tabindex="-1">
            {t(msg::UI_MACHINES_WAITING_HEADING)}
        </h3>
        {several_button}
        <Table
            name=Name::Heading(WAITING_HEADING_ID.to_owned())
            row_header=waiting_header
            columns=waiting_columns
            rows=listed.of(AgentStatusDto::Pending)
            key=|row: &HubAgentDto| (row.machine_id.clone(), row.key.clone())
            row_focus_fallback=WAITING_HEADING_ID
            row_note=waiting_note
            state=listed.shown_state()
            sentences=Sentences {
                loading: t(msg::UI_MACHINES_LOADING),
                empty: t(msg::UI_MACHINES_NONE_WAITING),
                unreachable: t(msg::UI_MACHINES_UNREACHABLE),
            }
        />
        <h3 id=APPROVED_HEADING_ID tabindex="-1">
            {t(msg::UI_MACHINES_APPROVED_HEADING)}
        </h3>
        <Table
            name=Name::Heading(APPROVED_HEADING_ID.to_owned())
            row_header=approved_header
            columns=approved_columns
            rows=listed.of(AgentStatusDto::Approved)
            key=|row: &HubAgentDto| (row.machine_id.clone(), row.key.clone())
            row_focus_fallback=APPROVED_HEADING_ID
            row_note=approved_note
            state=listed.shown_state()
            sentences=Sentences {
                loading: t(msg::UI_MACHINES_LOADING),
                empty: t(msg::UI_MACHINES_NONE_APPROVED),
                unreachable: t(msg::UI_MACHINES_UNREACHABLE),
            }
        />
        {move || {
            chosen
                .get()
                .map(|agent| {
                    review(
                        &review_localizer,
                        agent,
                        &waiting_rows.get_untracked(),
                        waiting_rows,
                        Review {
                            open,
                            step_up: step_up.clone(),
                            confirmation,
                            step_up_error,
                            problem,
                            approve,
                            busy,
                        },
                    )
                })
        }}
        {move || {
            several
                .rows
                .get()
                .map(|rows| {
                    several_review(
                        &several_localizer,
                        rows,
                        &waiting_rows.get_untracked(),
                        waiting_rows,
                        several,
                        several_step_up.clone(),
                        approve_many,
                    )
                })
        }}
        {move || {
            leaving
                .get()
                .map(|agent| {
                    let rows = match agent.status {
                        AgentStatusDto::Pending => waiting_rows,
                        AgentStatusDto::Approved => approved_rows,
                    };
                    leave_review(
                        &leave_review_localizer,
                        agent,
                        &rows.get_untracked(),
                        LeaveReview {
                            open: leave_open,
                            problem: leave_problem,
                            leave,
                            busy: leave_busy,
                        },
                    )
                })
        }}
    }
}

/// Reads the hub's recovery hold again every [`HOLD_READ_EVERY`] while the
/// tab stays open, and says through the announcer when it begins, ends, or
/// becomes unreadable. An unanswered read leaves the line as it was.
async fn watch_hold(localizer: Arc<Localizer>, hold: RwSignal<Option<HoldLine>>) {
    let url = format!("{}{HUB_RECOVERY_PATH}", ws::origin());
    loop {
        gloo_timers::future::sleep(HOLD_READ_EVERY).await;
        let Some(was) = hold.try_get_untracked() else {
            // The tab was left.
            return;
        };
        let Some(read) = ws::poll::<HubRecoveryDto>(&url, READ_PATIENCE).await else {
            continue;
        };
        let now = HoldLine::of(&read);
        if hold.try_set(now).is_some() {
            return;
        }
        if let Some(words) = hold_news(&localizer, was, now) {
            say(Politeness::Polite, &words);
        }
    }
}

/// The recovery-mode notice, while the hub is in recovery mode, and the
/// review that ends it with the step-up (decision 137). Read when the tab
/// is built. On another computer than its data folder records, only
/// `ladderback hub-recover` ends it: the notice says so, with no button.
/// Above it, one line says how long the hub's recovery hold still runs,
/// which ending recovery mode doesn't end; it is read again every
/// [`HOLD_READ_EVERY`] while the tab stays open (decision 185).
fn recovery_notice(localizer: &Arc<Localizer>, step_up: StepUp) -> impl IntoView + use<> {
    let recovering = RwSignal::new(false);
    let handover = RwSignal::new(false);
    let hold = RwSignal::new(None::<HoldLine>);
    let watch_localizer = Arc::clone(localizer);
    spawn_local(async move {
        let url = format!("{}{HUB_RECOVERY_PATH}", ws::origin());
        if let Some(read) = ws::poll::<HubRecoveryDto>(&url, READ_PATIENCE).await {
            if hold.try_set(HoldLine::of(&read)).is_some() {
                return;
            }
            let _ = handover.try_set(read.needs_handover);
            let _ = recovering.try_set(read.recovering);
        }
        watch_hold(watch_localizer, hold).await;
    });
    let open = RwSignal::new(false);
    let confirmation = RwSignal::new(String::new());
    let step_up_error = RwSignal::new(None::<String>);
    let problem = RwSignal::new(None::<Sentence>);
    let said = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let choose = Callback::new(move |()| {
        // The step-up is asked for again each time, as an approval's is.
        confirmation.set(String::new());
        step_up_error.set(None);
        problem.set(None);
        open.set(true);
    });
    let end_localizer = Arc::clone(localizer);
    let end = Callback::new(move |()| {
        if busy.get_untracked() {
            return;
        }
        problem.set(None);
        step_up_error.set(None);
        let ask = EndRecoveryDto {
            confirmation: confirmation.get_untracked(),
        };
        confirmation.set(String::new());
        busy.set(true);
        let localizer = Arc::clone(&end_localizer);
        spawn_local(async move {
            let url = format!("{}{HUB_RECOVERY_CONFIRMATION_PATH}", ws::origin());
            let answer = ws::post(&url, &ask).await;
            if busy.try_set(false).is_some() {
                // The tab was left while the confirmation was on its way.
                return;
            }
            match answer {
                Some(Posted::Done(_)) => {
                    // The hold is read again: the tab may have been open
                    // since it ran out.
                    let url = format!("{}{HUB_RECOVERY_PATH}", ws::origin());
                    if let Some(read) = ws::poll::<HubRecoveryDto>(&url, READ_PATIENCE).await
                        && hold.try_set(HoldLine::of(&read)).is_some()
                    {
                        // The tab was left meanwhile.
                        return;
                    }
                    let words = text(&localizer, recovery_ended(hold.get_untracked()));
                    // Said through the announcer, as an approval is.
                    reply(Politeness::Polite, &words);
                    said.set(Some(words));
                    recovering.set(false);
                    open.set(false);
                }
                Some(Posted::Refused(ErrorCode::StepUpFailed, ..)) => {
                    step_up_error.set(Some(text(
                        &localizer,
                        msg::UI_MACHINES_RECOVERY_STEP_UP_FAILED,
                    )));
                    focus_element(RECOVERY_STEP_UP_ID);
                }
                Some(Posted::Refused(code, args, detail)) => {
                    problem.set(Some(refused_sentence(
                        &localizer,
                        code,
                        &args,
                        detail.as_deref(),
                    )));
                }
                None => problem.set(Some(Sentence::new(
                    &text(&localizer, msg::UI_PAIRING_UNANSWERED),
                    None,
                ))),
            }
        });
    });
    let t = {
        let localizer = Arc::clone(localizer);
        move |id| text(&localizer, id)
    };
    let button_label = StoredValue::new(t(msg::UI_MACHINES_END_RECOVERY));
    let heading = StoredValue::new(t(msg::UI_MACHINES_RECOVERY_HEADING));
    let notice = StoredValue::new(t(msg::UI_MACHINES_RECOVERY_NOTICE));
    let handover_notice = StoredValue::new(t(msg::UI_MACHINES_RECOVERY_HANDOVER_NOTICE));
    let alert_localizer = Arc::clone(localizer);
    let field_localizer = Arc::clone(localizer);
    let problem_localizer = Arc::clone(localizer);
    let hold_localizer = Arc::clone(localizer);
    view! {
        <p>{move || said.get()}</p>
        {move || { hold.get().map(|line| view! { <p>{hold_words(&hold_localizer, line)}</p> }) }}
        {move || {
            recovering
                .get()
                .then(|| {
                    view! {
                        <section aria-labelledby=RECOVERY_HEADING_ID>
                            <h3 id=RECOVERY_HEADING_ID tabindex="-1">
                                {heading.get_value()}
                            </h3>
                            <Alert localizer=Arc::clone(&alert_localizer) tone=AlertTone::Warning>
                                {if handover.get() {
                                    handover_notice.get_value()
                                } else {
                                    notice.get_value()
                                }}
                            </Alert>
                            {(!handover.get())
                                .then(|| {
                                    view! {
                                        <Button
                                            id=RECOVERY_BUTTON_ID
                                            content=Content::Text(button_label.get_value().into())
                                            on_press=choose
                                        />
                                    }
                                })}
                        </section>
                    }
                })
        }}
        <ReviewDialog
            open=open
            title=t(msg::UI_MACHINES_RECOVERY_REVIEW_TITLE)
            dismiss_label=t(msg::UI_REVIEW_CANCEL)
            confirm=Some(Confirmation {
                label: t(msg::UI_MACHINES_END_RECOVERY),
                tone: Tone::Primary,
                action: end,
            })
            returns_to=RECOVERY_BUTTON_ID.to_owned()
            described_by=RECOVERY_BODY_ID.to_owned()
            working=Working {
                active: busy.into(),
                status: t(msg::UI_MACHINES_RECOVERY_ENDING),
            }
            fallback=WAITING_HEADING_ID.to_owned()
        >
            <p id=RECOVERY_BODY_ID>{t(msg::UI_MACHINES_RECOVERY_REVIEW_BODY)}</p>
            {move || {
                problem.get().map(|sentence| dialog_refusal_alert(&problem_localizer, sentence))
            }}
            <StepUpField
                id=RECOVERY_STEP_UP_ID
                localizer=field_localizer
                step_up=step_up
                value=confirmation
                error=step_up_error
            />
        </ReviewDialog>
    }
}

/// The signals and the action a review shares with its tab.
struct Review {
    open: RwSignal<bool>,
    step_up: StepUp,
    confirmation: RwSignal<String>,
    step_up_error: RwSignal<Option<String>>,
    problem: RwSignal<Option<Sentence>>,
    approve: Callback<()>,
    /// Whether the approval is on its way, while the review holds still.
    busy: RwSignal<bool>,
}

/// The review of approving `agent`: its fingerprint in full, a warning for
/// each flag on its row, its machine ID or name shared or its hostname
/// looking like another machine's, what pairing changes on it as the
/// `shown` waiting rows say it, and the step-up.
fn review(
    localizer: &Arc<Localizer>,
    agent: HubAgentDto,
    rows: &[HubAgentDto],
    shown: Signal<Vec<HubAgentDto>>,
    review: Review,
) -> impl IntoView + use<> {
    let hostname = &agent.hostname;
    let warnings = review_warnings(&agent)
        .into_iter()
        .map(|words| {
            let words = text_with(localizer, words.id, &words.args);
            view! {
                <Alert localizer=Arc::clone(localizer) tone=AlertTone::Warning>
                    {words}
                </Alert>
            }
        })
        .collect_view();
    let title = of_machine(localizer, msg::UI_MACHINES_REVIEW_TITLE, hostname);
    let approve = action_words(&agent, RowAction::Approve, rows);
    let label = text_with(localizer, approve.id, &approve.args);
    let body = of_machine(localizer, review_body(&agent), hostname);
    let region = DialogRegion::new();
    let summary = pairing_changes(localizer, &agent, shown, region);
    let fingerprint_name = of_machine(localizer, msg::UI_MACHINES_FINGERPRINT, hostname);
    let returns_to = approve_id(&agent);
    let working = Working {
        active: review.busy.into(),
        status: of_machine(localizer, msg::UI_MACHINES_APPROVING, hostname),
    };
    let fingerprint = agent.fingerprint;
    let field_localizer = Arc::clone(localizer);
    let problem_localizer = Arc::clone(localizer);
    let problem = review.problem;
    view! {
        <ReviewDialog
            open=review.open
            title=title
            dismiss_label=text(localizer, msg::UI_REVIEW_CANCEL)
            confirm=Some(Confirmation {
                label,
                tone: Tone::Primary,
                action: review.approve,
            })
            returns_to=returns_to
            described_by=REVIEW_BODY_ID.to_owned()
            working=working
            fallback=WAITING_HEADING_ID.to_owned()
        >
            <p id=REVIEW_BODY_ID>{body}</p>
            <Fingerprint value=fingerprint name=fingerprint_name />
            {summary}
            {region.view()}
            {warnings}
            {move || {
                problem.get().map(|sentence| dialog_refusal_alert(&problem_localizer, sentence))
            }}
            <StepUpField
                id=STEP_UP_ID
                localizer=field_localizer
                step_up=review.step_up
                value=review.confirmation
                error=review.step_up_error
            />
        </ReviewDialog>
    }
}

/// What pairing changes on `machine`, under its heading, in the review of
/// approving it, alone or among several (#2218). It follows the `shown`
/// waiting rows, so a machine that first says it, or says otherwise, while
/// its review is open is approved on what it says now. Above the words, the
/// review counts the changes since it opened, and tells each in its
/// `region`: the words are no live region (A3).
fn pairing_changes(
    localizer: &Arc<Localizer>,
    machine: &HubAgentDto,
    shown: Signal<Vec<HubAgentDto>>,
    region: DialogRegion,
) -> impl IntoView + use<> {
    let heading = of_machine(
        localizer,
        msg::UI_MACHINES_SUMMARY_HEADING,
        &machine.hostname,
    );
    let changed_said = of_machine(
        localizer,
        msg::UI_MACHINES_SUMMARY_CHANGED,
        &machine.hostname,
    );
    let machine = machine.clone();
    let summary = Memo::new(move |before: Option<&ReviewedSummary>| {
        let opened = ReviewedSummary::opened(&machine);
        shown.with(|rows| before.unwrap_or(&opened).followed(&machine, rows))
    });
    Effect::new(move |before: Option<u64>| {
        summary.with(|summary| {
            if summary.tells(before) {
                region.say(changed_said.clone());
            }
            summary.changes
        })
    });
    let localizer = Arc::clone(localizer);
    let count_localizer = Arc::clone(&localizer);
    view! {
        <div class="mt-4">
            <h4 class="my-0 text-base font-semibold">{heading}</h4>
            {move || {
                summary
                    .with(ReviewedSummary::changed)
                    .map(|words| {
                        let sentence = text_with(&count_localizer, words.id, &words.args);
                        view! { <p class="my-0">{sentence}</p> }
                    })
            }}
            <div class="mt-2 flex flex-col gap-2 [&>p]:my-0">
                {move || {
                    summary
                        .with(|summary| summary_paragraphs(summary.said.as_ref()))
                        .into_iter()
                        .map(|words| {
                            let sentence = text_with(&localizer, words.id, &words.args);
                            view! { <p>{sentence}</p> }
                        })
                        .collect_view()
                }}
            </div>
        </div>
    }
}

/// The signals and the action a review of rejecting or removing shares with
/// its tab.
struct LeaveReview {
    open: RwSignal<bool>,
    problem: RwSignal<Option<Sentence>>,
    leave: Callback<()>,
    /// Whether the rejection or removal is on its way.
    busy: RwSignal<bool>,
}

/// The review of rejecting `agent` while it waits, or removing it once
/// approved: its fingerprint in full, and no step-up (decision 154).
fn leave_review(
    localizer: &Arc<Localizer>,
    agent: HubAgentDto,
    rows: &[HubAgentDto],
    review: LeaveReview,
) -> impl IntoView + use<> {
    let hostname = &agent.hostname;
    let words = LeaveWords::of(&agent);
    let working = Working {
        active: review.busy.into(),
        status: of_machine(localizer, words.working, hostname),
    };
    let fingerprint_name = of_machine(localizer, msg::UI_MACHINES_FINGERPRINT, hostname);
    let body = of_machine(localizer, words.body, hostname);
    let button = action_words(&agent, words.action, rows);
    let problem_localizer = Arc::clone(localizer);
    let problem = review.problem;
    view! {
        <ReviewDialog
            open=review.open
            title=of_machine(localizer, words.title, hostname)
            dismiss_label=text(localizer, msg::UI_REVIEW_CANCEL)
            confirm=Some(Confirmation {
                label: text_with(localizer, button.id, &button.args),
                tone: Tone::Error,
                action: review.leave,
            })
            returns_to=leave_id(&agent)
            described_by=LEAVE_BODY_ID.to_owned()
            working=working
            fallback=words.heading.to_owned()
        >
            <p id=LEAVE_BODY_ID>{body}</p>
            <Fingerprint value=agent.fingerprint name=fingerprint_name />
            {move || {
                problem.get().map(|sentence| dialog_refusal_alert(&problem_localizer, sentence))
            }}
        </ReviewDialog>
    }
}

/// The name of `row`'s button that does `action` beside `rows`, its table's:
/// a signal, so a read that flags the row, or brings another under its
/// name, renames the button in place and focus stays on it.
fn action_label(
    localizer: &Arc<Localizer>,
    row: Signal<HubAgentDto>,
    rows: Signal<Vec<HubAgentDto>>,
    action: fn(&HubAgentDto) -> RowAction,
) -> Signal<String> {
    let localizer = Arc::clone(localizer);
    Signal::derive(move || {
        let words = row.with(|row| rows.with(|rows| action_words(row, action(row), rows)));
        text_with(&localizer, words.id, &words.args)
    })
}

/// A cell of the row's Reject or Remove button, which `choose` opens the
/// review with, named beside `rows`, its table's. Drawn once, as the
/// Approve button is, its name following the row; focus goes to its
/// table's heading as its row leaves the table (the table's
/// `row_focus_fallback`).
fn leave_button(
    localizer: &Arc<Localizer>,
    row: Signal<HubAgentDto>,
    rows: Signal<Vec<HubAgentDto>>,
    choose: Callback<HubAgentDto>,
) -> AnyView {
    let id = row.with_untracked(leave_id);
    let label = action_label(localizer, row, rows, |row| LeaveWords::of(row).action);
    let press = Callback::new(move |()| choose.run(row.get_untracked()));
    view! { <Button id=id content=Content::Text(label) size=Size::Small on_press=press /> }
        .into_any()
}

/// A cell of the row's hostname.
fn hostname_column(localizer: &Localizer) -> Column<HubAgentDto> {
    Column::new(
        "hostname",
        text(localizer, msg::UI_MACHINES_HOSTNAME),
        Rem::tenths(80),
        |row: Signal<HubAgentDto>| {
            view! { <bdi>{move || row.with(|row| row.hostname.clone())}</bdi> }.into_any()
        },
    )
}

/// A cell of the row's agent ID, which wraps at its hyphens.
fn agent_id_column(localizer: &Localizer) -> Column<HubAgentDto> {
    Column::new(
        "agent-id",
        text(localizer, msg::UI_MACHINES_AGENT_ID),
        Rem::tenths(70),
        |row: Signal<HubAgentDto>| {
            view! { <bdi>{move || row.with(|row| row.machine_id.clone())}</bdi> }.into_any()
        },
    )
}

/// A cell of the row's key fingerprint, in full.
fn fingerprint_column(localizer: &Arc<Localizer>) -> Column<HubAgentDto> {
    let names = Arc::clone(localizer);
    Column::new(
        "key",
        text(localizer, msg::UI_MACHINES_KEY),
        Rem::tenths(80),
        move |row: Signal<HubAgentDto>| {
            // A row's key doesn't change under its agent ID, so the cell is
            // drawn once rather than again at each read of the list.
            let (value, hostname) =
                row.with_untracked(|row| (row.fingerprint.clone(), row.hostname.clone()));
            let name = of_machine(&names, msg::UI_MACHINES_FINGERPRINT, &hostname);
            view! { <Fingerprint value=value name=name /> }.into_any()
        },
    )
}

/// A column `column` of how long ago the row's status began, in `id`'s words.
fn ago_column(
    localizer: &Arc<Localizer>,
    column: &'static str,
    header: l10n::MessageId,
    id: l10n::MessageId,
) -> Column<HubAgentDto> {
    let words = Arc::clone(localizer);
    Column::new(
        column,
        text(localizer, header),
        Rem::tenths(60),
        move |row: Signal<HubAgentDto>| {
            let words = Arc::clone(&words);
            (move || {
                let seconds = row.with(|row| row.seconds_ago);
                text_with(
                    &words,
                    id,
                    &[("duration", MsgArg::DurationMs(shown_ms(seconds)))],
                )
            })
            .into_any()
        },
    )
}

/// The warning above the tables for one machine the hub refused a second
/// computer for (decision 150): its words, then the command on a line of
/// its own, left to right in any language. The command's words are kept
/// whole on a line; the hostname, last, wraps where it must, so a long one
/// still reflows (1.4.10), and keeps each of its spaces, so a name with a
/// run of them is copied as the hub knows it.
fn ways_back_alert(localizer: &Arc<Localizer>, ways: WaysBack) -> impl IntoView + use<> {
    let words = text_with(localizer, ways.words.id, &ways.words.args);
    let last = ways.command.len().saturating_sub(1);
    let command = ways
        .command
        .into_iter()
        .enumerate()
        .map(|(at, word)| {
            let class = if at == last {
                "whitespace-break-spaces wrap-anywhere"
            } else {
                "whitespace-nowrap"
            };
            view! {
                {(at > 0).then_some(" ")}
                <span class=class>{word}</span>
            }
        })
        .collect_view();
    view! {
        <Alert localizer=Arc::clone(localizer) tone=AlertTone::Warning>
            <p>{words}</p>
            <p>
                <code class="font-mono" dir="ltr" translate="no">
                    {command}
                </code>
            </p>
        </Alert>
    }
}

/// A cell of the row's notes, each a paragraph, as `row_notes` gives them:
/// a waiting machine's flags after the recovery (decision 185), the machine
/// its hostname looks like, and the second computer the hub refused under
/// its ID, with how long ago and where the warning with the ways back is
/// (decision 150). Each read of the list draws them again: they hold no
/// control.
fn note_column(localizer: &Arc<Localizer>) -> Column<HubAgentDto> {
    let notes = Arc::clone(localizer);
    Column::new(
        "note",
        text(localizer, msg::UI_MACHINES_NOTE),
        Rem::tenths(60),
        move |row: Signal<HubAgentDto>| {
            let notes = Arc::clone(&notes);
            (move || {
                row.with(|row| {
                    let paragraphs = row_notes(row)
                        .into_iter()
                        .map(|words| view! { <p>{text_with(&notes, words.id, &words.args)}</p> })
                        .collect_view();
                    // The paragraphs' own margins go: the cell's padding and
                    // the gap set them apart, so the first starts at the
                    // row's top, level with the cells beside it.
                    view! { <div class="flex flex-col gap-2 [&>p]:my-0">{paragraphs}</div> }
                })
            })
            .into_any()
        },
    )
}

/// The note under a machine's row of the hub it left (#2078), each a
/// paragraph, its times in the viewer's zone: what its person said of that
/// hub, and the hold after leaving it told this hub of, while it runs.
/// Sentences too long for the Note column, which would stand them a word
/// to a line, so they read across the table instead. Each names the
/// machine first. Each read of the list draws them again: they hold no
/// control.
fn leaving_note(localizer: &Arc<Localizer>) -> RowNote<HubAgentDto> {
    let notes = Arc::clone(localizer);
    let viewer = Arc::new(l10n::viewer_zone());
    RowNote::new(
        |row: &HubAgentDto| row.old_hub_gone.is_some() || row.held_after_leaving.is_some(),
        move |row: Signal<HubAgentDto>| {
            let notes = Arc::clone(&notes);
            let viewer = Arc::clone(&viewer);
            (move || {
                row.with(|row| {
                    let viewer = (*viewer).as_ref();
                    let paragraph =
                        |words: Words| view! { <p>{text_with(&notes, words.id, &words.args)}</p> };
                    let said = old_hub_gone(row, viewer).map(paragraph);
                    let held = held_after_leaving(row, viewer).map(paragraph);
                    // As in the Note column: the gap sets the paragraphs
                    // apart, not their own margins.
                    view! { <div class="flex flex-col gap-2 [&>p]:my-0">{said}{held}</div> }
                })
            })
            .into_any()
        },
    )
}

/// The waiting machines' columns: the hostname, the row's header, its agent
/// ID, its fingerprint, how long it has waited, its notes, and its Approve
/// and Reject buttons, which `choose` and `leave` open their reviews with.
/// The columns add up to 42 rem, under the Machines panel's 44 rem at the
/// page's default width with CI's wider fonts, so the table fits and no row
/// action is cut off at the frame's edge; each button's label wraps inside
/// it.
fn waiting_columns(
    localizer: &Arc<Localizer>,
    choose: Callback<HubAgentDto>,
    leave: Callback<HubAgentDto>,
    rows: Signal<Vec<HubAgentDto>>,
) -> (Column<HubAgentDto>, Vec<Column<HubAgentDto>>) {
    let labels = Arc::clone(localizer);
    let action = Column::new(
        "action",
        text(localizer, msg::UI_MACHINES_ACTION),
        Rem::tenths(70),
        move |row: Signal<HubAgentDto>| {
            // Drawn once, so a read of the list every few seconds never
            // replaces the button focus is on, only its name; focus goes to
            // the heading as its row leaves the table (the table's
            // `row_focus_fallback`).
            let id = row.with_untracked(approve_id);
            let label = action_label(&labels, row, rows, |_| RowAction::Approve);
            let press = Callback::new(move |()| choose.run(row.get_untracked()));
            let reject = leave_button(&labels, row, rows, leave);
            view! {
                <div class=ACTIONS>
                    <Button id=id content=Content::Text(label) size=Size::Small on_press=press />
                    {reject}
                </div>
            }
            .into_any()
        },
    );
    (
        hostname_column(localizer),
        vec![
            agent_id_column(localizer),
            fingerprint_column(localizer),
            ago_column(
                localizer,
                "waited",
                msg::UI_MACHINES_WAITED,
                msg::UI_MACHINES_WAITED_FOR,
            ),
            note_column(localizer),
            action,
        ],
    )
}

/// The approved machines' columns: the hostname, the row's header, its agent
/// ID, its fingerprint, how long ago it was approved, its notes, and its
/// Remove button, which `leave` opens the review with. They add up to 42
/// rem, as the waiting machines' do.
fn approved_columns(
    localizer: &Arc<Localizer>,
    leave: Callback<HubAgentDto>,
    rows: Signal<Vec<HubAgentDto>>,
) -> (Column<HubAgentDto>, Vec<Column<HubAgentDto>>) {
    let labels = Arc::clone(localizer);
    let action = Column::new(
        "action",
        text(localizer, msg::UI_MACHINES_ACTION),
        Rem::tenths(70),
        move |row: Signal<HubAgentDto>| leave_button(&labels, row, rows, leave),
    );
    (
        hostname_column(localizer),
        vec![
            agent_id_column(localizer),
            fingerprint_column(localizer),
            ago_column(
                localizer,
                "approved",
                msg::UI_MACHINES_APPROVED_SINCE,
                msg::UI_MACHINES_APPROVED_AGO,
            ),
            note_column(localizer),
            action,
        ],
    )
}

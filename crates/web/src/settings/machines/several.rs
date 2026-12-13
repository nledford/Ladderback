//! "Approve several machines" on the hub's Machines tab (§16, decision 185):
//! the line above the waiting machines' table that holds its button, and the
//! review it opens, which lists every machine back after the recovery with
//! a checkbox, its machine ID and warnings, and its key fingerprint, and
//! approves the ones chosen with one step-up, all or none. The boxes start
//! unchecked: each tick is the person's word that they compared that
//! fingerprint. The page sends nothing with no box ticked, or two under one
//! machine ID, and says so on the boxes; the hub checks the list whole, and
//! a list it refuses is said in the review's alert, with nothing approved.
//! `machines_list` decides what is shown and what is sent; this module draws
//! it.

use std::sync::Arc;

use api::{ApproveAgentsDto, ChosenMachineDto, ErrorCode, HubAgentDto, MACHINE_APPROVALS_PATH};
use l10n::{Localizer, msg};
use leptos::prelude::*;
use leptos::task::spawn_local;

use super::{WAITING_HEADING_ID, of_machine};
use crate::announcer::Politeness;
use crate::components::button::Content;
use crate::components::{
    Button, Checkbox, Confirmation, Fingerprint, ReviewDialog, StepUp, StepUpField, Working,
    dialog_refusal_alert, focus_element, hand_focus_when_gone,
};
use crate::live::reply;
use crate::machines_list::{
    ChoiceProblem, Listed, approved_many, choice_description, choice_problem, choice_words,
    choosable, in_viewer_zone, row_control_id, several_shown, ticked,
};
use crate::repositories::Sentence;
use crate::routes::{refused_sentence, text_with};
use crate::text;
use crate::variants::{Size, Tone};
use crate::ws::{self, Posted};

/// The button that opens the review, where focus returns when it closes.
const BUTTON_ID: &str = "machines-approve-several";
/// What the review says first, its description.
const BODY_ID: &str = "machines-several-body";
/// The hint under the boxes' legend, which describes their group.
const HINT_ID: &str = "machines-several-hint";
/// What keeps the ticked boxes from being sent, under the hint.
const GROUP_ERROR_ID: &str = "machines-several-error";
/// The review's step-up field, where focus goes when the step-up is refused.
const STEP_UP_ID: &str = "machines-several-confirmation";

/// The line above the waiting machines' table: nothing while no machine
/// back after the recovery is shown, its room kept with the button undrawn
/// and out of reach while one is, and the button, which `open` opens the
/// review with, while two or more are. Drawn again only when that changes;
/// focus on the button as it goes moves to the waiting machines' heading.
pub(super) fn several_line(
    localizer: &Arc<Localizer>,
    rows: Signal<Vec<HubAgentDto>>,
    open: Callback<()>,
) -> impl IntoView + use<> {
    let shown = Memo::new(move |_| rows.with(|rows| several_shown(rows)));
    let label = text(localizer, msg::UI_MACHINES_APPROVE_SEVERAL);
    move || {
        let offered = shown.get().reachable()?;
        let node = NodeRef::new();
        if offered {
            hand_focus_when_gone(node, WAITING_HEADING_ID.to_owned());
        }
        Some(view! {
            <p class:invisible=!offered inert=!offered>
                <Button
                    id=BUTTON_ID
                    content=Content::Text(label.clone().into())
                    size=Size::Small
                    on_press=open
                    node_ref=node
                />
            </p>
        })
    }
}

/// A box of the review: the machine it approves, whether it is ticked, and
/// what keeps it from being sent.
#[derive(Clone)]
struct Choice {
    row: HubAgentDto,
    checked: RwSignal<bool>,
    error: RwSignal<Option<String>>,
}

/// The review's state, which its tab and its approval share.
#[derive(Clone, Copy)]
pub(super) struct SeveralReview {
    /// The rows the review holds, taken as it opened; none while it was
    /// never opened.
    pub(super) rows: RwSignal<Option<Vec<HubAgentDto>>>,
    open: RwSignal<bool>,
    confirmation: RwSignal<String>,
    step_up_error: RwSignal<Option<String>>,
    /// What keeps the ticked boxes from being sent, said by their group.
    group_error: RwSignal<Option<String>>,
    /// The hub's refusal, in the review's alert.
    problem: RwSignal<Option<Sentence>>,
    /// Whether the approval is on its way, while the review holds still.
    busy: RwSignal<bool>,
    /// The review's boxes, as it last drew them, for the approval to read.
    choices: StoredValue<Vec<Choice>>,
}

impl SeveralReview {
    pub(super) fn new() -> Self {
        Self {
            rows: RwSignal::new(None),
            open: RwSignal::new(false),
            confirmation: RwSignal::new(String::new()),
            step_up_error: RwSignal::new(None),
            group_error: RwSignal::new(None),
            problem: RwSignal::new(None),
            busy: RwSignal::new(false),
            choices: StoredValue::new(Vec::new()),
        }
    }
}

/// Opens the review on the machines back after the recovery among the
/// waiting `rows` the page shows, the step-up asked for again each time
/// (decision 121).
pub(super) fn open_review(review: SeveralReview, rows: Signal<Vec<HubAgentDto>>) -> Callback<()> {
    Callback::new(move |()| {
        review.confirmation.set(String::new());
        review.step_up_error.set(None);
        review.group_error.set(None);
        review.problem.set(None);
        review
            .rows
            .set(Some(rows.with_untracked(|rows| choosable(rows))));
        review.open.set(true);
    })
}

/// The review of approving the machines `snapshot` holds, in its order,
/// each box named beside the `waiting` rows of the table as its row's
/// Approve button is. The rows hold still while it is open (A3).
pub(super) fn several_review(
    localizer: &Arc<Localizer>,
    snapshot: Vec<HubAgentDto>,
    waiting: &[HubAgentDto],
    review: SeveralReview,
    step_up: StepUp,
    approve: Callback<()>,
) -> impl IntoView + use<> {
    let choices: Vec<Choice> = snapshot
        .into_iter()
        .map(|row| Choice {
            row,
            checked: RwSignal::new(false),
            error: RwSignal::new(None),
        })
        .collect();
    review.choices.set_value(choices.clone());
    let boxes = choices
        .into_iter()
        .map(
            |Choice {
                 row,
                 checked,
                 error,
             }| {
                let words = choice_words(&row, waiting);
                let description = choice_description(&row)
                    .iter()
                    .map(|words| text_with(localizer, words.id, &words.args))
                    .collect::<Vec<_>>()
                    .join(" ");
                let fingerprint_name =
                    of_machine(localizer, msg::UI_MACHINES_FINGERPRINT, &row.hostname);
                view! {
                    <div class="flex flex-col gap-2">
                        <Checkbox
                            id=row_control_id("choose", &row)
                            label=text_with(localizer, words.id, &words.args)
                            description=description
                            error=error
                            checked=checked
                        />
                        <Fingerprint value=row.fingerprint name=fingerprint_name />
                    </div>
                }
            },
        )
        .collect_view();
    let working = Working {
        active: review.busy.into(),
        status: text(localizer, msg::UI_MACHINES_SEVERAL_APPROVING),
    };
    let (field_localizer, problem_localizer) = (Arc::clone(localizer), Arc::clone(localizer));
    let (problem, group_error) = (review.problem, review.group_error);
    let (body, legend, hint) = (
        text(localizer, msg::UI_MACHINES_SEVERAL_BODY),
        text(localizer, msg::UI_MACHINES_SEVERAL_LEGEND),
        text(localizer, msg::UI_MACHINES_SEVERAL_HINT),
    );
    // The API token form's pattern: the group's error under its hint, both
    // describing it while there is one.
    let described = move || {
        if group_error.with(Option::is_some) {
            format!("{HINT_ID} {GROUP_ERROR_ID}")
        } else {
            HINT_ID.to_owned()
        }
    };
    view! {
        <ReviewDialog
            open=review.open
            title=text(localizer, msg::UI_MACHINES_SEVERAL_TITLE)
            dismiss_label=text(localizer, msg::UI_REVIEW_CANCEL)
            confirm=Some(Confirmation {
                label: text(localizer, msg::UI_MACHINES_SEVERAL_CONFIRM),
                tone: Tone::Primary,
                action: approve,
            })
            returns_to=BUTTON_ID.to_owned()
            described_by=BODY_ID.to_owned()
            working=working
            fallback=WAITING_HEADING_ID.to_owned()
        >
            <p id=BODY_ID>{body}</p>
            <fieldset class="choices" aria-describedby=described>
                <legend>{legend}</legend>
                <p id=HINT_ID>{hint}</p>
                {move || {
                    group_error
                        .get()
                        .map(|error| {
                            view! {
                                <p id=GROUP_ERROR_ID class="form-error">
                                    {error}
                                </p>
                            }
                        })
                }}
                <div class="flex flex-col gap-4">{boxes}</div>
            </fieldset>
            {move || {
                problem.get().map(|sentence| dialog_refusal_alert(&problem_localizer, sentence))
            }}
            <StepUpField
                id=STEP_UP_ID
                localizer=field_localizer
                step_up=step_up
                value=review.confirmation
                error=review.step_up_error
            />
        </ReviewDialog>
    }
}

/// Asks the hub to approve the ticked machines in one request with the
/// step-up typed, which the review always asks for (decision 193). With no
/// box ticked, or two under one machine ID, it says so on the boxes; with
/// nothing typed, it says so as it says a wrong one; either way it asks the
/// hub nothing and keeps what was typed. Done, each machine leaves the
/// waiting table at once, the count is said, and the review closes.
pub(super) fn approve_several(
    localizer: &Arc<Localizer>,
    review: SeveralReview,
    listed: Listed,
    said: RwSignal<Option<String>>,
) -> Callback<()> {
    let localizer = Arc::clone(localizer);
    Callback::new(move |()| {
        review.problem.set(None);
        review.step_up_error.set(None);
        // What keeps the ticked boxes from being sent is said in their
        // group and on the box concerned, which takes focus, so its own
        // description says it (A6).
        let refused = review.choices.with_value(|choices| {
            for choice in choices {
                choice.error.set(None);
            }
            let problem = choice_problem(
                choices
                    .iter()
                    .map(|choice| (&choice.row, choice.checked.get_untracked())),
                &[],
            )?;
            let refused = problem
                .words()
                .map(|words| text_with(&localizer, words.id, &words.args));
            let focused = choices.get(problem.focused())?;
            if let ChoiceProblem::SharedId { .. } = problem {
                focused.error.set(refused.clone());
            }
            Some((refused, row_control_id("choose", &focused.row)))
        });
        review
            .group_error
            .set(refused.as_ref().and_then(|(refused, _)| refused.clone()));
        if let Some((_, id)) = refused {
            focus_element(&id);
            return;
        }
        let typed = review.confirmation.get_untracked();
        if typed.is_empty() {
            let failed = text(&localizer, msg::UI_MACHINES_SEVERAL_STEP_UP_FAILED);
            review.step_up_error.set(Some(failed));
            focus_element(STEP_UP_ID);
            return;
        }
        let chosen = review.choices.with_value(|choices| {
            ticked(
                choices
                    .iter()
                    .map(|choice| (&choice.row, choice.checked.get_untracked())),
            )
        });
        let ask = ApproveAgentsDto {
            machines: chosen
                .iter()
                .map(|row| ChosenMachineDto {
                    machine_id: row.machine_id.clone(),
                    key: row.key.clone(),
                })
                .collect(),
            confirmation: typed,
        };
        review.confirmation.set(String::new());
        review.busy.set(true);
        let localizer = Arc::clone(&localizer);
        spawn_local(async move {
            let url = format!("{}{MACHINE_APPROVALS_PATH}", ws::origin());
            let answer = ws::post(&url, &ask).await;
            if review.busy.try_set(false).is_some() {
                // The tab was left while the approval was on its way.
                return;
            }
            match answer {
                Some(Posted::Done(_)) => {
                    for row in &chosen {
                        listed.approved(&row.machine_id, &row.key);
                    }
                    let words = approved_many(chosen.len());
                    let words = text_with(&localizer, words.id, &words.args);
                    // Said through the announcer, as a single approval is.
                    reply(Politeness::Polite, &words);
                    said.set(Some(words));
                    review.open.set(false);
                }
                Some(Posted::Refused(ErrorCode::StepUpFailed, ..)) => {
                    let failed = text(&localizer, msg::UI_MACHINES_SEVERAL_STEP_UP_FAILED);
                    review.step_up_error.set(Some(failed));
                    focus_element(STEP_UP_ID);
                }
                Some(Posted::Refused(code, args, detail)) => {
                    let args = in_viewer_zone(args, l10n::viewer_zone().as_ref());
                    review.problem.set(Some(refused_sentence(
                        &localizer,
                        code,
                        &args,
                        detail.as_deref(),
                    )));
                    // The list may have changed under the review: each
                    // machine chosen shows as the read it asks for finds it,
                    // even while paused.
                    for row in &chosen {
                        listed.read_after_refusal(&row.machine_id, &row.key);
                    }
                }
                None => review.problem.set(Some(Sentence::new(
                    &text(&localizer, msg::UI_PAIRING_UNANSWERED),
                    None,
                ))),
            }
        });
    })
}

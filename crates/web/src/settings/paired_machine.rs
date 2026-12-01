//! The machine that paired with the token the pairing dialog shows, in the
//! token's place (§16, decision 121, "Approving in the pairing dialog"; #1665,
//! slices 4 and 6 of decision 193): a group named for the machine with its
//! hostname, machine ID and key fingerprint in full, the lookalike warning,
//! Approve and Reject. With sign-in on, Approve approves at once, since the
//! password that made the token stands for it; should the hub find it no
//! longer does, or with sign-in off, Approve puts the step-up in place, with
//! no second modal. Reject asks again in place, starting on Keep waiting;
//! Escape or Cancel goes back to the choice. The group's status line says
//! each outcome, since the announcer waits while the dialog is open. The
//! page approves or rejects the machine ID under the key the hub listed, as
//! the Machines tab does, and keeps the last listing it saw, so a
//! rejection, which drops the row from the list, leaves the group whole. It
//! is DOM glue: which machine the dialog follows, and what Approve asks
//! first, are `pairing.rs`'s.

use std::sync::Arc;

use api::{
    AgentStatusDto, ApproveAgentDto, HubAgentDto, RemoveAgentDto, machine_approval_path,
    machine_rejection_path,
};
use l10n::{Localizer, msg};
use leptos::prelude::*;
use leptos::task::spawn_local;

use super::machines::of_machine;
use crate::components::alert::rules::AlertTone;
use crate::components::button::{Appearance, Content};
use crate::components::{
    ACTIONS, Alert, Button, Fingerprint, StepUp, StepUpField, dialog_refusal_alert, focus_element,
};
use crate::machines_list::Listed;
use crate::pairing::{ApprovalRefusal, Paired, approval_refusal, approves_at_once};
use crate::repositories::Sentence;
use crate::routes::refused_sentence;
use crate::text;
use crate::variants::Tone;
use crate::ws::{self, Posted};

/// The machine's group, where focus goes when the token's controls go and
/// when its own buttons do.
pub(super) const GROUP_ID: &str = "pairing-paired";
/// The step-up field Approve puts in place.
const STEP_UP_ID: &str = "pairing-paired-confirmation";
/// The choice's buttons, where focus returns from the step-up and from the
/// question Reject asks.
const APPROVE_ID: &str = "pairing-paired-approve";
const REJECT_ID: &str = "pairing-paired-reject";
/// The button Reject's question starts on.
const KEEP_WAITING_ID: &str = "pairing-paired-keep-waiting";
/// The group's status line, which says why Approve and Reject no longer act.
const STATUS_ID: &str = "pairing-paired-status";

/// Where the group stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Approve and Reject.
    Choice,
    /// The step-up, "Approve laptop" and Cancel.
    Approving,
    /// Reject asked again: "Reject laptop" and Keep waiting.
    Rejecting,
    /// Approved or rejected: no button is left.
    Done,
}

/// Moves focus to `id` once the group is drawn again.
fn focus_next(id: &'static str) {
    request_animation_frame(move || {
        focus_element(id);
    });
}

/// The signals the group's actions share.
#[derive(Clone, Copy)]
struct Group {
    step: RwSignal<Step>,
    confirmation: RwSignal<String>,
    step_up_error: RwSignal<Option<String>>,
    problem: RwSignal<Option<Sentence>>,
    /// Whether an approval or a rejection is on its way.
    busy: RwSignal<bool>,
    /// What the status line says of the outcome.
    said: RwSignal<Option<String>>,
}

impl Group {
    /// Goes back to Approve and Reject, focus on `to`, unless a request is on
    /// its way, while the group holds still.
    fn back(self, to: &'static str) {
        if self.busy.get_untracked() {
            return;
        }
        self.confirmation.set(String::new());
        self.step_up_error.set(None);
        self.step.set(Step::Choice);
        focus_next(to);
    }

    /// The outcome: no button is left, the status line says `words`, and
    /// focus goes to the group.
    fn done(self, words: String) {
        self.said.set(Some(words));
        self.step.set(Step::Done);
        focus_next(GROUP_ID);
    }

    /// A refusal of the hub's: said in the group, and the machine's row
    /// shown as the read it asks of the Machines tab's reader finds it,
    /// since another tab may have approved or rejected it, or it paired
    /// again under a new key.
    fn refused(self, listed: Listed, machine: &str, sentence: Sentence) {
        self.problem.set(Some(sentence));
        listed.read_after_refusal(machine);
    }
}

/// The group of the machine that `paired` with the dialog's token, read from
/// `listed` and approved with `step_up`. It puts in `on_escape` what Escape
/// does in the dialog while the group shows, and in `escape_held` whether
/// its request is on its way, when Escape must not close the dialog at all.
#[component]
pub(super) fn PairedMachine(
    localizer: Arc<Localizer>,
    paired: Paired,
    listed: Listed,
    step_up: StepUp,
    on_escape: StoredValue<Option<Callback<(), bool>>>,
    escape_held: StoredValue<Option<Signal<bool>>>,
) -> impl IntoView {
    // The machine's last listing: kept once the list holds it, and updated
    // while it does, so a rejection, which drops it, leaves the group whole.
    let row = RwSignal::new(None::<HubAgentDto>);
    let machine = paired.machine.clone();
    let waiting_machine = paired.machine.clone();
    Effect::new(move |_| {
        let found = listed.agents.with(|agents| {
            agents
                .iter()
                .find(|agent| agent.machine_id == machine)
                .cloned()
        });
        if found.is_some() {
            row.set(found);
        }
    });
    // Whether the latest list still shows the machine waiting: once another
    // page approves, rejects or removes it, Approve and Reject no longer act,
    // and the group keeps its fingerprint and says why.
    let waits = Memo::new(move |_| {
        listed.agents.with(|agents| {
            agents.iter().any(|agent| {
                agent.machine_id == waiting_machine && agent.status == AgentStatusDto::Pending
            })
        })
    });
    let gone = Signal::derive(move || row.with(Option::is_some) && !waits.get());
    let gone_said = Signal::derive(move || gone.get().then(|| STATUS_ID.to_owned()));
    let group = Group {
        step: RwSignal::new(Step::Choice),
        confirmation: RwSignal::new(String::new()),
        step_up_error: RwSignal::new(None),
        problem: RwSignal::new(None),
        busy: RwSignal::new(false),
        said: RwSignal::new(None),
    };
    let hostname = paired.hostname.clone();
    let at_once = approves_at_once(&step_up);

    let approve_localizer = Arc::clone(&localizer);
    let approve = Callback::new(move |()| {
        let Some(agent) = row.get_untracked() else {
            return;
        };
        if group.busy.get_untracked() {
            return;
        }
        // Asked from the choice, the approval stands on the password that
        // made the token, with nothing typed (decision 193).
        let asked_at_once = group.step.get_untracked() == Step::Choice;
        group.problem.set(None);
        group.step_up_error.set(None);
        let ask = ApproveAgentDto {
            key: agent.key.clone(),
            confirmation: group.confirmation.get_untracked(),
        };
        group.confirmation.set(String::new());
        group.busy.set(true);
        let localizer = Arc::clone(&approve_localizer);
        spawn_local(async move {
            let url = format!(
                "{}{}",
                ws::origin(),
                machine_approval_path(&agent.machine_id)
            );
            let answer = ws::post(&url, &ask).await;
            if group.busy.try_set(false).is_some() {
                // The dialog was left while the approval was on its way.
                return;
            }
            match answer {
                Some(Posted::Done(_)) => {
                    listed.approved(&agent.machine_id);
                    group.done(of_machine(
                        &localizer,
                        msg::UI_MACHINES_APPROVED,
                        &agent.hostname,
                    ));
                }
                Some(Posted::Refused(code, args, detail)) => {
                    match approval_refusal(asked_at_once, code) {
                        ApprovalRefusal::AskStepUp => {
                            group.step.set(Step::Approving);
                            focus_next(STEP_UP_ID);
                        }
                        ApprovalRefusal::StepUpWrong => {
                            group
                                .step_up_error
                                .set(Some(text(&localizer, msg::UI_MACHINES_STEP_UP_FAILED)));
                            focus_element(STEP_UP_ID);
                        }
                        ApprovalRefusal::Said => {
                            let sentence =
                                refused_sentence(&localizer, code, &args, detail.as_deref());
                            group.refused(listed, &agent.machine_id, sentence);
                        }
                    }
                }
                None => group.problem.set(Some(Sentence::new(
                    &text(&localizer, msg::UI_PAIRING_UNANSWERED),
                    None,
                ))),
            }
        });
    });

    let choose_approve = Callback::new(move |()| {
        if at_once {
            approve.run(());
            return;
        }
        // With sign-in off, the step-up is asked for each time (decision
        // 121).
        group.confirmation.set(String::new());
        group.step_up_error.set(None);
        group.problem.set(None);
        group.step.set(Step::Approving);
        focus_next(STEP_UP_ID);
    });
    let choose_reject = Callback::new(move |()| {
        // An approval asked at once is on its way: the group holds still.
        if group.busy.get_untracked() {
            return;
        }
        group.problem.set(None);
        group.step.set(Step::Rejecting);
        focus_next(KEEP_WAITING_ID);
    });
    let cancel = Callback::new(move |()| group.back(APPROVE_ID));
    let keep_waiting = Callback::new(move |()| group.back(REJECT_ID));

    let reject_localizer = Arc::clone(&localizer);
    let reject = Callback::new(move |()| {
        let Some(agent) = row.get_untracked() else {
            return;
        };
        if group.busy.get_untracked() {
            return;
        }
        group.problem.set(None);
        let ask = RemoveAgentDto {
            key: agent.key.clone(),
        };
        group.busy.set(true);
        let localizer = Arc::clone(&reject_localizer);
        spawn_local(async move {
            let url = format!(
                "{}{}",
                ws::origin(),
                machine_rejection_path(&agent.machine_id)
            );
            let answer = ws::post(&url, &ask).await;
            if group.busy.try_set(false).is_some() {
                // The dialog was left while the rejection was on its way.
                return;
            }
            match answer {
                Some(Posted::Done(_)) => {
                    listed.removed(&agent.machine_id);
                    group.done(of_machine(
                        &localizer,
                        msg::UI_MACHINES_REJECTED,
                        &agent.hostname,
                    ));
                }
                Some(Posted::Refused(code, args, detail)) => {
                    let sentence = refused_sentence(&localizer, code, &args, detail.as_deref());
                    group.refused(listed, &agent.machine_id, sentence);
                }
                None => group.problem.set(Some(Sentence::new(
                    &text(&localizer, msg::UI_PAIRING_UNANSWERED),
                    None,
                ))),
            }
        });
    });

    // Escape takes the step-up or Reject's question back to the choice,
    // rather than closing the dialog, and does nothing while a request is
    // on its way. The dialog asks it first, wherever focus is in the dialog:
    // focus moves to the step-up or Keep waiting a frame after the press that
    // put it there, and an Escape pressed between them goes back too. An
    // Escape in a dialog opened above it, such as Sign in again, is that
    // dialog's. The callback goes with the group, so a dialog that no longer
    // shows it closes on Escape. While the request is on its way, the dialog
    // also holds Escape's key press back, since Chromium lets the cancel of a
    // second Escape through and would close it, the answer unsaid.
    on_escape.set_value(Some(Callback::new(move |()| {
        let to = match group.step.try_get_untracked() {
            Some(Step::Approving) => APPROVE_ID,
            Some(Step::Rejecting) => REJECT_ID,
            Some(Step::Choice | Step::Done) | None => return false,
        };
        group.back(to);
        true
    })));
    escape_held.set_value(Some(group.busy.into()));

    let name = of_machine(&localizer, msg::UI_PAIRING_PAIRED_NAME, &hostname);
    let fingerprint_name = of_machine(&localizer, msg::UI_MACHINES_FINGERPRINT, &hostname);
    let (approve_label, reject_label) = (
        of_machine(&localizer, msg::UI_MACHINES_APPROVE, &hostname),
        of_machine(&localizer, msg::UI_MACHINES_REJECT, &hostname),
    );
    let reject_ask = of_machine(&localizer, msg::UI_PAIRING_REJECT_ASK, &hostname);
    let gone_words = of_machine(&localizer, msg::UI_PAIRING_PAIRED_GONE, &hostname);
    let (approving, rejecting) = (
        of_machine(&localizer, msg::UI_MACHINES_APPROVING, &hostname),
        of_machine(&localizer, msg::UI_MACHINES_REJECTING, &hostname),
    );
    let key_label = text(&localizer, msg::UI_MACHINES_KEY);
    let lookalike_localizer = Arc::clone(&localizer);
    let problem_localizer = Arc::clone(&localizer);
    let step_localizer = Arc::clone(&localizer);
    let (cancel_label, keep_waiting_label) = (
        text(&localizer, msg::UI_REVIEW_CANCEL),
        text(&localizer, msg::UI_PAIRING_KEEP_WAITING),
    );
    let steps = move || {
        // Approve and Reject wait for the machine's listing, whose key they
        // send.
        row.with(Option::is_some).then_some(())?;
        let view = match group.step.get() {
            Step::Choice => view! {
                <p class=ACTIONS>
                    <Button
                        id=APPROVE_ID
                        content=Content::Text(approve_label.clone().into())
                        appearance=Appearance::Filled
                        tone=Tone::Primary
                        busy=group.busy
                        disabled=gone
                        described_by=gone_said
                        on_press=choose_approve
                    />
                    <Button
                        id=REJECT_ID
                        content=Content::Text(reject_label.clone().into())
                        tone=Tone::Error
                        disabled=gone
                        described_by=gone_said
                        on_press=choose_reject
                    />
                </p>
            }
            .into_any(),
            Step::Approving => view! {
                <StepUpField
                    id=STEP_UP_ID
                    localizer=Arc::clone(&step_localizer)
                    step_up=step_up.clone()
                    value=group.confirmation
                    error=group.step_up_error
                />
                <p class=ACTIONS>
                    <Button
                        content=Content::Text(approve_label.clone().into())
                        appearance=Appearance::Filled
                        tone=Tone::Primary
                        busy=group.busy
                        disabled=gone
                        described_by=gone_said
                        on_press=approve
                    />
                    <Button
                        content=Content::Text(cancel_label.clone().into())
                        disabled=group.busy
                        on_press=cancel
                    />
                </p>
            }
            .into_any(),
            Step::Rejecting => view! {
                <p>{reject_ask.clone()}</p>
                <p class=ACTIONS>
                    <Button
                        content=Content::Text(reject_label.clone().into())
                        appearance=Appearance::Filled
                        tone=Tone::Error
                        busy=group.busy
                        disabled=gone
                        described_by=gone_said
                        on_press=reject
                    />
                    <Button
                        id=KEEP_WAITING_ID
                        content=Content::Text(keep_waiting_label.clone().into())
                        disabled=group.busy
                        on_press=keep_waiting
                    />
                </p>
            }
            .into_any(),
            Step::Done => ().into_any(),
        };
        Some(view)
    };
    view! {
        <div
            id=GROUP_ID
            role="group"
            tabindex="-1"
            aria-label=name
            class="col-start-1 row-start-1 row-span-2 grid grid-rows-subgrid"
        >
            <div class="flex flex-col gap-4">
                <dl>
                    <dt>{text(&localizer, msg::UI_MACHINES_HOSTNAME)}</dt>
                    <dd>
                        <bdi>{hostname}</bdi>
                    </dd>
                    <dt>{text(&localizer, msg::UI_MACHINES_AGENT_ID)}</dt>
                    <dd>
                        <bdi>{paired.machine}</bdi>
                    </dd>
                    {move || {
                        row.with(|row| {
                            row.as_ref()
                                .map(|row| {
                                    view! {
                                        <dt>{key_label.clone()}</dt>
                                        <dd>
                                            <Fingerprint
                                                value=row.fingerprint.clone()
                                                name=fingerprint_name.clone()
                                            />
                                        </dd>
                                    }
                                })
                        })
                    }}
                </dl>
                {move || {
                    row.with(|row| {
                        row.as_ref()
                            .and_then(|row| row.looks_like.as_ref())
                            .map(|like| {
                                let words = of_machine(
                                    &lookalike_localizer,
                                    msg::UI_MACHINES_REVIEW_LOOKALIKE,
                                    &like.hostname,
                                );
                                view! {
                                    <Alert
                                        localizer=Arc::clone(&lookalike_localizer)
                                        tone=AlertTone::Warning
                                    >
                                        {words}
                                    </Alert>
                                }
                            })
                    })
                }}
                {move || {
                    group
                        .problem
                        .get()
                        .map(|sentence| dialog_refusal_alert(&problem_localizer, sentence))
                }}
            </div>
            <div class="flex flex-col gap-4">
                {steps} <p id=STATUS_ID role="status">
                    {move || {
                        if group.busy.get() {
                            Some(
                                if group.step.get() == Step::Rejecting {
                                    rejecting.clone()
                                } else {
                                    approving.clone()
                                },
                            )
                        } else {
                            group.said.get().or_else(|| gone.get().then(|| gone_words.clone()))
                        }
                    }}
                </p>
            </div>
        </div>
    }
}

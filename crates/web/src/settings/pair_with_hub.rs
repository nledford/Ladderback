//! Settings' "Pair with a hub" section, on a machine that isn't a hub (§16,
//! decisions 121, 193 and 260; #1665, #2221): a pairing token pasted here is
//! read by the daemon, which answers the hub it names, by address, key
//! fingerprint and certificate, and the default consent offered, before
//! anything is sent to that hub. A review shows them with what pairing
//! changes on this machine, or that it can't tell, when Pair can't be pressed
//! (#2219), and asks the person's word with the shared Checkbox whether this
//! hub may run and cancel backups on this machine and read their run logs;
//! confirming pairs this machine through the same use case as
//! `ladderback pair` and writes the answer to its pin, and the section then
//! says the machine waits for the hub's approval, with this machine's key
//! fingerprint to compare on the hub's page; the announcer says how the
//! pairing stands each time that changes (§4.5). "Pause live updates" holds
//! what the section shows while the reads go on, and its resume shows every
//! change at once and says once what changed (A3, decision 65; #2285). With
//! sign-in on, the review
//! asks for the admin password; with it off, confirming the review sends
//! the hub key fingerprint it showed as the step-up (decision 193,
//! answer 2). The token is held only in its field and in the review's
//! request, sent in a request's body, never its address (I4); a pairing
//! clears it from the page. On a page that isn't a secure context the
//! section takes no token and says why (decision 120). The `@ui` scenarios of
//! `features/ui/pairing_from_the_machines_page.feature` run it in Chromium.

use std::sync::Arc;

use api::{
    ErrorCode, MACHINE_PAIRING_PATH, MachineHeardDto, MachinePairedDto, MachinePairingDto,
    PAIRING_PATH, PAIRING_TOKEN_PATH, PairWithHubDto, PairingTokenReadDto, PairingTokenTextDto,
};
use l10n::{Localizer, MessageId, msg};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::announcer::Politeness;
use crate::components::alert::rules::AlertTone;
use crate::components::button::Content;
use crate::components::text_field::Kind;
use crate::components::{
    ACTIONS, Alert, Button, Checkbox, Confirmation, Fingerprint, PauseUpdates, ReviewDialog,
    StepUp, StepUpField, TextField, Working, dialog_refusal_alert, focus_element, point_at_refusal,
    refusal_alert, say_refusals,
};
use crate::live::{reply, say};
use crate::pairing::from_page::{
    Standing, WAITING_READ_EVERY, certificate_said, consent_not_kept_said, fork_said, held_said,
    left_its_hub, read_again, refused_said, review_summary_words, standing_said,
    step_up_failed_said,
};
use crate::pause;
use crate::repositories::Sentence;
use crate::routes::{refused_sentence, text_with};
use crate::text;
use crate::variants::Tone;
use crate::visit::Visit;
use crate::wording::Words;
use crate::ws::{self, Posted};

/// The `id` of the section's heading.
const HEADING_ID: &str = "pair-with-hub-heading";

/// The `id` of the field the token is pasted in.
const TOKEN_ID: &str = "pair-with-hub-token";

/// The `id` of the button that reads the token, which the review returns
/// focus to.
const READ_ID: &str = "pair-with-hub-read";

/// The `id` of what the review says, which describes it.
const BODY_ID: &str = "pair-with-hub-body";

/// The `id` of the admin password's field in the review, with sign-in on.
const STEP_UP_ID: &str = "pair-with-hub-password";

/// The `id` of the checkbox asking whether the hub may run commands here.
const CONSENT_ID: &str = "pair-with-hub-commands";

/// The `id` of the checkbox asking whether the hub may run commands here.
const CONSENT_ID: &str = "pair-with-hub-commands";

/// How long the tab waits for the daemon to say how the pairing stands.
const READ_PATIENCE: std::time::Duration = std::time::Duration::from_secs(10);

/// The `id` of what the section says of how the machine's pairing stands.
const PAIRED_ID: &str = "pair-with-hub-paired";

/// The `id` of the banner beside the pause button while the section is
/// paused.
const PAUSED_ID: &str = "pair-with-hub-paused";

/// What the section says when the daemon gave no answer it reads.
fn unanswered(localizer: &Localizer) -> Sentence {
    Sentence::new(&text(localizer, msg::UI_PAIR_WITH_HUB_UNANSWERED), None)
}

/// How the machine's pairing stands after a pairing that came to `done`.
fn standing_after(done: MachinePairedDto) -> MachinePairingDto {
    MachinePairingDto {
        hub: Some(done.hub),
        heard: Some(MachineHeardDto {
            approved: done.approved,
            fingerprint: done.fingerprint,
            held_as: done.held_as,
        }),
        // A token ends a fork the machine kept (decision 212).
        fork: None,
        // A pairing that passed reads the hub's frames.
        refused: None,
    }
}

/// The words for how the machine's `pairing` stands, none while it isn't
/// paired.
fn standing_words(localizer: &Localizer, pairing: &MachinePairingDto) -> Option<String> {
    standing_said(pairing).map(|(id, args)| text_with(localizer, id, &args))
}

/// The text of `words`.
fn worded(localizer: &Localizer, words: &Words) -> String {
    text_with(localizer, words.id, &words.args)
}

/// Reads how the machine's pairing stands into `standing` while `visit`
/// lasts: now, and again every [`WAITING_READ_EVERY`] while the machine
/// waits for the hub's approval, so the tab says it once the machine hears
/// of it. A read that answers the reader's Pair is replied with
/// (`Standing::land`). One read goes on at a time: `watching` holds
/// whether it does.
fn watch(
    standing: Standing,
    watching: StoredValue<bool>,
    visit: &Visit,
    localizer: &Arc<Localizer>,
) {
    if watching.try_get_value() != Some(false) {
        return;
    }
    watching.set_value(true);
    let url = format!("{}{MACHINE_PAIRING_PATH}", ws::origin());
    let visit = visit.clone();
    let localizer = Arc::clone(localizer);
    let viewer = l10n::viewer_zone();
    spawn_local(async move {
        let _ = visit
            .during(async move {
                loop {
                    let read = ws::poll::<MachinePairingDto>(&url, READ_PATIENCE).await;
                    let waiting = match read {
                        Some(read) => {
                            let waiting = read_again(Some(&read), None);
                            let Some(said) = standing.land(read, viewer.as_ref()) else {
                                return;
                            };
                            for words in said {
                                reply(Politeness::Polite, &worded(&localizer, &words));
                            }
                            waiting
                        }
                        None => {
                            standing
                                .live()
                                .try_with_untracked(|now| read_again(None, now.as_ref()))
                                == Some(true)
                        }
                    };
                    if !waiting {
                        break;
                    }
                    gloo_timers::future::sleep(WAITING_READ_EVERY).await;
                }
                let _ = watching.try_set_value(false);
            })
            .await;
    });
}

/// Settings' "Pair with a hub" section, `on` when sign-in is on.
#[component]
pub(super) fn PairWithHub(localizer: Arc<Localizer>, on: bool) -> impl IntoView {
    let t = {
        let localizer = Arc::clone(&localizer);
        move |id| text(&localizer, id)
    };
    let pasted = RwSignal::new(String::new());
    let token_error = RwSignal::new(None::<String>);
    let problem = RwSignal::new(None::<Sentence>);
    // Said beside the last pairing when it couldn't keep the person's
    // consent to the hub's commands (decision 260), until the next begins
    // or the machine leaves its hub.
    let not_kept = RwSignal::new(None::<MessageId>);
    say_refusals(problem);
    let reading = RwSignal::new(false);
    // The hub the review shows, with the token that named it: Pair sends
    // that token, never what the field holds by then.
    let shown = RwSignal::new(None::<(String, PairingTokenReadDto)>);
    let open = RwSignal::new(false);
    let consent = RwSignal::new(false);
    let password = RwSignal::new(String::new());
    let step_up_error = RwSignal::new(None::<String>);
    let dialog_problem = RwSignal::new(None::<Sentence>);
    let pairing = RwSignal::new(false);
    // How the machine's pairing stands, read as the tab opens, after a
    // pairing, and while the machine waits for the hub's approval, paused
    // or not: a pause holds what the tab shows, not the reads.
    let standing = Standing::new();
    let watching = StoredValue::new(false);
    let (visit, departure) = Visit::begin();
    on_cleanup(move || drop(departure));
    watch(standing, watching, &visit, &localizer);
    // The page's one live region is the announcer's (§4.5): it says how the
    // pairing stands when that is first read and each time it changes, as
    // the hub approves the machine, and the warning of two hubs recovered
    // from one Recovery Kit, first, when it appears or the fork changes. The
    // hub refusing this machine's build goes before all. A reread that
    // shows the same says nothing again, and while the tab is paused
    // nothing is said: the resume says it (`Standing::news`).
    let said_localizer = Arc::clone(&localizer);
    let said_viewer = l10n::viewer_zone();
    Effect::new(move |_| {
        for words in standing.news(said_viewer.as_ref()) {
            say(Politeness::Polite, &worded(&said_localizer, &words));
        }
    });
    Effect::new(move |_| {
        if standing
            .live()
            .with(|pairing| left_its_hub(pairing.as_ref()))
        {
            not_kept.set(None);
        }
    });
    let (pause_label, paused_said) = (
        text(&localizer, msg::UI_LIVE_PAUSE),
        text(&localizer, msg::UI_LIVE_PAUSED),
    );
    let banner_localizer = Arc::clone(&localizer);
    let resume_localizer = Arc::clone(&localizer);
    let resume_viewer = l10n::viewer_zone();
    let on_resume = Callback::new(move |()| {
        standing
            .resume(resume_viewer.as_ref())
            .iter()
            .map(|words| worded(&resume_localizer, words))
            .collect::<Vec<_>>()
            .join(" ")
    });

    let read_localizer = Arc::clone(&localizer);
    let read =
        Callback::new(move |()| {
            if reading.get_untracked() {
                return;
            }
            problem.set(None);
            let token = pasted.get_untracked();
            if token.trim().is_empty() {
                token_error.set(Some(text(
                    &read_localizer,
                    msg::UI_PAIR_WITH_HUB_TOKEN_MISSING,
                )));
                focus_element(TOKEN_ID);
                return;
            }
            token_error.set(None);
            reading.set(true);
            let localizer = Arc::clone(&read_localizer);
            spawn_local(async move {
                let ask = PairingTokenTextDto { token };
                let answer = ws::post(&format!("{}{PAIRING_TOKEN_PATH}", ws::origin()), &ask).await;
                if reading.try_set(false).is_some() {
                    return;
                }
                // A field changed while the token was read no longer holds
                // the token the answer is about: nothing of it is shown.
                if pasted.get_untracked() != ask.token {
                    return;
                }
                match answer {
                    Some(Posted::Done(body)) => {
                        match serde_json::from_str::<PairingTokenReadDto>(&body) {
                            Ok(read) => {
                                shown.set(Some((ask.token, read)));
                                consent.set(read.consent_default);
                                password.set(String::new());
                                step_up_error.set(None);
                                dialog_problem.set(None);
                                open.set(true);
                            }
                            Err(_) => problem.set(Some(unanswered(&localizer))),
                        }
                    }
                    Some(Posted::Refused(
                        code @ (ErrorCode::TokenMalformed | ErrorCode::TokenUnsupported),
                        args,
                        detail,
                    )) => {
                        let words =
                            refused_sentence(&localizer, code, &args, detail.as_deref()).plain();
                        token_error.set(Some(words.clone()));
                        point_at_refusal(TOKEN_ID, &words);
                    }
                    Some(Posted::Refused(code, args, detail)) => problem.set(Some(
                        refused_sentence(&localizer, code, &args, detail.as_deref()),
                    )),
                    None => problem.set(Some(unanswered(&localizer))),
                }
            });
        });

    let pair_localizer = Arc::clone(&localizer);
    let pair = Callback::new(move |()| {
        if pairing.get_untracked() {
            return;
        }
        let Some((token, read)) = shown.get_untracked() else {
            return;
        };
        dialog_problem.set(None);
        step_up_error.set(None);
        not_kept.set(None);
        // With sign-in off, the person's word on the review is the step-up:
        // the hub key fingerprint it showed (decision 193, answer 2).
        let confirmation = if on {
            password.get_untracked()
        } else {
            read.hub.fingerprint
        };
        // The step-up is asked for again each time.
        password.set(String::new());
        let ask = PairWithHubDto {
            token,
            confirmation,
            consent: consent.get_untracked(),
        };
        pairing.set(true);
        let localizer = Arc::clone(&pair_localizer);
        let visit = visit.clone();
        let viewer = l10n::viewer_zone();
        spawn_local(async move {
            let answer = ws::post(&format!("{}{PAIRING_PATH}", ws::origin()), &ask).await;
            if pairing.try_set(false).is_some() {
                return;
            }
            // No answer the page reads: the daemon may have paired all the
            // same, so the review closes, its token leaves the page, and
            // the section says what the daemon holds once it answers, paused
            // or not, since that answers the press (`Standing::land`).
            let lost = |localizer: &Localizer| {
                standing.await_answer();
                pasted.set(String::new());
                shown.set(None);
                open.set(false);
                problem.set(Some(Sentence::new(
                    &text(localizer, msg::UI_PAIR_WITH_HUB_PAIR_UNANSWERED),
                    None,
                )));
            };
            match answer {
                Some(Posted::Done(body)) => match serde_json::from_str::<MachinePairedDto>(&body) {
                    Ok(done) => {
                        // Used: the token leaves the page (I4).
                        pasted.set(String::new());
                        shown.set(None);
                        let unkept = consent_not_kept_said(&done);
                        not_kept.set(unkept);
                        // The answer to the press shows paused or not, and
                        // is said as a reply while paused (§4.5).
                        for words in standing.paired(standing_after(done), viewer.as_ref()) {
                            reply(Politeness::Polite, &worded(&localizer, &words));
                        }
                        if let Some(id) = unkept {
                            reply(Politeness::Polite, &text(&localizer, id));
                        }
                        open.set(false);
                        watch(standing, watching, &visit, &localizer);
                        return;
                    }
                    Err(_) => lost(&localizer),
                },
                Some(Posted::Refused(ErrorCode::StepUpFailed, ..)) => {
                    let words = text(&localizer, step_up_failed_said(on));
                    if on {
                        step_up_error.set(Some(words.clone()));
                        point_at_refusal(STEP_UP_ID, &words);
                    } else {
                        dialog_problem.set(Some(Sentence::new(&words, None)));
                    }
                }
                Some(Posted::Refused(code, args, detail)) => dialog_problem.set(Some(
                    refused_sentence(&localizer, code, &args, detail.as_deref()),
                )),
                None => lost(&localizer),
            }
            // Whatever went wrong, the tab reads what the daemon holds now.
            watch(standing, watching, &visit, &localizer);
        });
    });

    let held_localizer = Arc::clone(&localizer);
    let held = Signal::derive(move || {
        shown.with(|shown| {
            let (_, read) = shown.as_ref()?;
            held_said(read.summary.as_ref()).map(|id| text(&held_localizer, id))
        })
    });
    let problem_localizer = Arc::clone(&localizer);
    let not_kept_localizer = Arc::clone(&localizer);
    let dialog_localizer = Arc::clone(&localizer);
    let dialog_problem_localizer = Arc::clone(&localizer);
    let standing_localizer = Arc::clone(&localizer);
    // When two hubs from one Recovery Kit were first seen is read in the
    // viewer's own zone.
    let viewer = l10n::viewer_zone();
    let fingerprint_name = t(msg::UI_PAIRING_FINGERPRINT);
    let consent_label = t(msg::UI_PAIR_WITH_HUB_COMMANDS_LABEL);
    // A token is taken only in a secure context (decision 120): elsewhere
    // the page says why, and offers no field to paste it in.
    let secure = web_sys::window().is_some_and(|window| window.is_secure_context());
    let step_up_field = on.then(|| {
        view! {
            <StepUpField
                id=STEP_UP_ID
                localizer=Arc::clone(&localizer)
                step_up=StepUp::Password
                value=password
                error=step_up_error
            />
        }
    });
    view! {
        <section aria-labelledby=HEADING_ID>
            <h2 id=HEADING_ID tabindex="-1">
                {t(msg::UI_PAIR_WITH_HUB_HEADING)}
            </h2>
            <p>{t(msg::UI_PAIR_WITH_HUB_INTRO)}</p>
            <PauseUpdates
                label=pause_label
                paused_said=paused_said
                paused=Signal::derive(move || standing.paused())
                banner=Signal::derive(move || {
                    worded(&banner_localizer, &pause::banner(standing.pending()))
                })
                banner_id=PAUSED_ID
                on_pause=Callback::new(move |()| standing.pause())
                on_resume=on_resume
            />
            {move || problem.get().map(|sentence| refusal_alert(&problem_localizer, sentence))}
            {move || {
                not_kept
                    .get()
                    .map(|id| {
                        let localizer = Arc::clone(&not_kept_localizer);
                        let said = text(&localizer, id);
                        view! {
                            <Alert localizer=localizer tone=AlertTone::Warning>
                                {said}
                            </Alert>
                        }
                    })
            }}
            <div id=PAIRED_ID>
                {move || {
                    standing
                        .shown()
                        .and_then(|pairing| {
                            let localizer = Arc::clone(&standing_localizer);
                            let words = standing_words(&localizer, &pairing)?;
                            let forked = fork_said(&pairing, viewer.as_ref());
                            let refused = refused_said(&pairing)
                                .map(|(id, args)| {
                                    let said = text_with(&localizer, id, &args);
                                    let localizer = Arc::clone(&localizer);
                                    // Above all else: the hub refuses this machine's
                                    // build, and the words say which side to upgrade.
                                    view! {
                                        <Alert localizer=localizer tone=AlertTone::Warning>
                                            {said}
                                        </Alert>
                                    }
                                });
                            let MachinePairingDto { hub, heard, fork, .. } = pairing;
                            let forked = forked
                                .zip(fork)
                                .map(|((id, args), fork)| {
                                    let said = text_with(&localizer, id, &args);
                                    let first = text_with(
                                        &localizer,
                                        msg::UI_PAIR_WITH_HUB_FORKED_HUB,
                                        &args,
                                    );
                                    let second = text_with(
                                        &localizer,
                                        msg::UI_PAIR_WITH_HUB_FORKED_OTHER,
                                        &args,
                                    );
                                    // Above how the pairing stands: two hubs from one
                                    // Recovery Kit, then each by its key fingerprint
                                    // (decision 212). Not a live region: the page says
                                    // how the pairing stands through the announcer.
                                    view! {
                                        <Alert
                                            localizer=Arc::clone(&localizer)
                                            tone=AlertTone::Warning
                                        >
                                            {said}
                                        </Alert>
                                        <dl>
                                            <dt>{first.clone()}</dt>
                                            <dd>
                                                <Fingerprint value=fork.hub name=first />
                                            </dd>
                                            <dt>{second.clone()}</dt>
                                            <dd>
                                                <Fingerprint value=fork.other name=second />
                                            </dd>
                                        </dl>
                                    }
                                });
                            let name = text(&localizer, msg::UI_PAIR_WITH_HUB_MACHINE_FINGERPRINT);
                            let fingerprint = heard
                                .map(|heard| {
                                    view! {
                                        <dt>{name.clone()}</dt>
                                        <dd>
                                            <Fingerprint value=heard.fingerprint name=name.clone() />
                                        </dd>
                                    }
                                });
                            Some(
                                view! {
                                    {refused}
                                    {forked}
                                    <p>{words}</p>
                                    <dl>
                                        {fingerprint}
                                        <dt>{text(&localizer, msg::UI_PAIRING_ADDRESS)}</dt>
                                        <dd>{hub.map(|hub| hub.address)}</dd>
                                    </dl>
                                },
                            )
                        })
                }}
            </div>
            {if secure {
                view! {
                    <TextField
                        id=TOKEN_ID
                        localizer=Arc::clone(&localizer)
                        label=t(msg::UI_PAIR_WITH_HUB_TOKEN_LABEL)
                        description=t(msg::UI_PAIR_WITH_HUB_TOKEN_HINT)
                        error=token_error
                        value=pasted
                        kind=Kind::Code
                        token=true
                    />
                    <p class=ACTIONS>
                        <Button
                            id=READ_ID
                            content=Content::Text(t(msg::UI_PAIR_WITH_HUB_READ).into())
                            busy=reading
                            on_press=read
                        />
                    </p>
                }
                    .into_any()
            } else {
                view! { <p>{t(msg::UI_PAIR_WITH_HUB_INSECURE)}</p> }.into_any()
            }}
            <ReviewDialog
                open=open
                title=t(msg::UI_PAIR_WITH_HUB_REVIEW_TITLE)
                dismiss_label=t(msg::UI_REVIEW_CANCEL)
                confirm=Some(Confirmation {
                    label: t(msg::UI_PAIR_WITH_HUB_CONFIRM),
                    tone: Tone::Primary,
                    action: pair,
                })
                returns_to=READ_ID.to_owned()
                described_by=BODY_ID.to_owned()
                fallback=HEADING_ID.to_owned()
                working=Working {
                    active: pairing.into(),
                    status: t(msg::UI_PAIR_WITH_HUB_PAIRING),
                }
                held=held
            >
                <p id=BODY_ID>{t(msg::UI_PAIR_WITH_HUB_REVIEW_BODY)}</p>
                {move || {
                    let localizer = Arc::clone(&dialog_localizer);
                    let name = fingerprint_name.clone();
                    let consent_label = consent_label.clone();
                    shown
                        .get()
                        .map(|(_, PairingTokenReadDto { hub, summary })| {
                            let changes = review_summary_words(summary.as_ref())
                                .iter()
                                .map(|words| view! { <p>{worded(&localizer, words)}</p> })
                                .collect_view();
                            view! {
                                <dl>
                                    <dt>{text(&localizer, msg::UI_PAIRING_ADDRESS)}</dt>
                                    <dd>{hub.address}</dd>
                                    <dt>{name.clone()}</dt>
                                    <dd>
                                        <Fingerprint value=hub.fingerprint name=name />
                                    </dd>
                                    <dt>{text(&localizer, msg::UI_PAIRING_CERTIFICATE_LABEL)}</dt>
                                    <dd>{text(&localizer, certificate_said(hub.certificate))}</dd>
                                </dl>
                                <div class="mt-4">
                                    <h4 class="my-0 text-base font-semibold">
                                        {text(&localizer, msg::UI_PAIR_WITH_HUB_SUMMARY_HEADING)}
                                    </h4>
                                    <div class="mt-2 flex flex-col gap-2 [&>p]:my-0">{changes}</div>
                                </div>
                                <Checkbox id=CONSENT_ID label=consent_label checked=consent />
                            }
                        })
                }}
                {move || {
                    dialog_problem
                        .get()
                        .map(|sentence| dialog_refusal_alert(&dialog_problem_localizer, sentence))
                }}
                {step_up_field}
            </ReviewDialog>
        </section>
    }
}

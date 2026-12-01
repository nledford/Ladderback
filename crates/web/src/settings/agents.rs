//! Settings' Agents section, on a hub (§16, decision 121, "The hub's
//! dialog"): "Add a machine", its first action (decision 193), the form
//! that makes a pairing token, confirmed by a step-up each time, and the
//! dialog that shows the token once. On the hub's own https page the form
//! names the address and certificate it guessed, with Change; elsewhere it
//! asks for the address at once. The token's text is held in one signal
//! only while its dialog shows it: a cancel, a lapse, a machine pairing
//! with it or leaving the dialog clears it from the page (I4). Leaving the
//! dialog, by Close or Escape, keeps the token until it lapses (decision
//! 193): the unused tokens' list below the form shows it, with Revoke. Once
//! a machine pairs with the token the dialog shows, the dialog follows it:
//! the machine takes the token's place, with Approve and Reject
//! (`paired_machine.rs`). With sign-in off it warns that a hub behind a
//! reverse proxy must turn sign-in on (decision 120). It is DOM glue:
//! `pairing.rs` decides for it.

use std::sync::Arc;
use std::time::Duration;

use api::{
    ErrorCode, HUB_PATH, HubDto, MakePairingTokenDto, PAIRING_TOKENS_PATH, PairingTokenDto,
    TokenCertificateDto,
};
use l10n::{Localizer, msg};
use leptos::prelude::*;
use leptos::task::spawn_local;

use super::machines;
use super::paired_machine::{GROUP_ID, PairedMachine};
use super::pairing_tokens::PairingTokens;
use crate::announcer::{Clock, Politeness};
use crate::components::ACTIONS;
use crate::components::alert::rules::AlertTone;
use crate::components::button::Content;
use crate::components::link::rules::{Destination, LinkPlacement, LinkTone};
use crate::components::text_field::{Access, Kind};
use crate::components::{
    Alert, Button, Fingerprint, Link, RadioGroup, ReviewDialog, StepUp, StepUpField, TextField,
    focus_element, holds_focus, point_at_refusal, refusal_alert, say_refusals,
};
use crate::live::{PageClock, reply};
use crate::machines_list::Listed;
use crate::pairing::unused::UnusedTokens;
use crate::pairing::{
    self, AddressWarning, CA, ClosedCancel, Countdown, PINNED, Paired, Scheme, asked, lapsed,
    lapses, life, used,
};
use crate::repositories::Sentence;
use crate::routes::refused_sentence;
use crate::session::Standing;
use crate::text;
use crate::ws::{self, Posted};

/// The section's heading, where focus goes when the dialog's way back is gone.
const HEADING_ID: &str = "agents-heading";
/// The field of the address agents will use.
const ADDRESS_ID: &str = "pairing-address";
/// The address's warning, which describes its field while it shows.
const WARNING_ID: &str = "pairing-address-warning";
/// What the form says of the address and certificate it guessed, which
/// describes Change.
const GUESS_ID: &str = "pairing-guess";
/// The button that opens the address's field and the certificate's choice
/// in place of the guess.
const CHANGE_ID: &str = "pairing-change";
/// The field of the token's life.
const LIFE_ID: &str = "pairing-life";

/// The certificate choice's group; `pairing.rs` holds its two values.
const CERTIFICATE_GROUP: &str = "pairing-certificate";

/// The step-up field, where focus goes when the step-up is refused.
const STEP_UP_ID: &str = "pairing-confirmation";
/// The button that makes a token, which opens the dialog: focus returns to
/// it once the dialog closes (§4.5, "Dialog").
const MAKE_ID: &str = "pairing-make";
/// What the dialog says first, its description.
const BODY_ID: &str = "pairing-dialog-body";
/// The read-only field that holds the token's text, which a keyboard can
/// select and copy where the page can't.
const TOKEN_ID: &str = "pairing-token-text";
/// The dialog's buttons for a live token.
const COPY_ID: &str = "pairing-copy";
const CANCEL_ID: &str = "pairing-cancel";
/// The button that closes the dialog once its token is canceled or lapsed.
const MAKE_NEW_ID: &str = "pairing-make-new";
/// How often the dialog reads the page's clock to count the token down.
const TICK: Duration = Duration::from_millis(250);
/// The life a token is made with unless another is typed (decision 121).
const DEFAULT_LIFE: &str = "15";
/// How long the page waits for the hub's key: Settings is drawn without its
/// Machines tab once it has waited this long.
const READ_PATIENCE: Duration = Duration::from_secs(5);

/// Where the guide says a hub reached through a reverse proxy must turn
/// sign-in on, at the tag of the release this build is.
const PROXY_GUIDE_URL: &str = concat!(
    env!("CARGO_PKG_REPOSITORY"),
    "/blob/v",
    env!("CARGO_PKG_VERSION"),
    "/docs/guide/remote-access.md#a-hub-behind-a-reverse-proxy"
);

/// The hub's key as the page read it, which `App` provides, with the
/// standing it was read in: a key on a daemon serving as a hub, read with
/// sign-in off or in a session; `None` until the first read answers.
#[derive(Clone, Copy)]
pub(crate) struct HubKey(pub(crate) RwSignal<Option<(Standing, Option<HubDto>)>>);

/// Whether the daemon is a hub, once the page has read its key in the
/// standing it is in, for Settings to show its Machines tab; `None` until
/// then.
pub(crate) fn hub_known() -> impl Fn() -> Option<bool> + Copy + 'static {
    let key = use_context::<HubKey>().map(|HubKey(key)| key);
    let standing = use_context::<RwSignal<Standing>>();
    let known = Memo::new(move |_| {
        let Some(key) = key else {
            return Some(false);
        };
        let now = standing.map(|standing| standing.get());
        key.with(|read| {
            pairing::is_hub(read.as_ref().map(|(when, key)| (*when, key.is_some())), now)
        })
    });
    move || known.get()
}

/// The hub's key, the page's own read of it, or `None` on a daemon that
/// isn't a hub (it answers `route-unknown`), for any answer but the key,
/// and for none within `READ_PATIENCE`.
pub(crate) async fn read_hub() -> Option<HubDto> {
    ws::poll::<HubDto>(&format!("{}{HUB_PATH}", ws::origin()), READ_PATIENCE).await
}

/// What the dialog shows of a token made, its text apart.
#[derive(Clone)]
struct Shown {
    id: String,
    fingerprint: String,
    address: String,
    expires_at: String,
    /// The certificate the token's address shows: none for a plain
    /// `http://` address.
    certificate: Option<TokenCertificateDto>,
}

/// How a token the dialog showed ended while it was open.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ended {
    Canceled,
    Lapsed,
    /// A machine paired with it: the dialog follows that machine.
    Used,
}

/// The signals of a token the dialog shows, so its parts share them.
#[derive(Clone, Copy)]
struct Token {
    shown: RwSignal<Option<Shown>>,
    /// The token's text, only while the dialog shows it live (I4).
    secret: RwSignal<String>,
    ended: RwSignal<Option<Ended>>,
    /// The whole seconds left, counted on the page's monotonic clock.
    left: RwSignal<u64>,
    open: RwSignal<bool>,
    /// The ID of the token Cancel this token is canceling, while its cancel
    /// is on its way: this one's answer is what the page says, in the
    /// section once the dialog is closed.
    canceling: RwSignal<Option<String>>,
    /// What the section says once a closed dialog's token is canceled.
    page_said: RwSignal<Option<String>>,
    /// What the dialog says of Copy or of Cancel this token, for the token
    /// it shows only.
    said: RwSignal<Option<String>>,
    /// The ID of the last token the dialog showed: the section says its
    /// cancel's answer in full, and of an older token's that comes after
    /// it only that the older token still works.
    last_shown: StoredValue<Option<String>>,
    /// What the section says of an earlier token whose cancel failed once
    /// a later token was shown.
    earlier_said: RwSignal<Option<String>>,
    /// The unused tokens' list, asked to read itself again when a token is
    /// made or a cancel answered.
    unused: UnusedTokens,
    /// The machine that paired with the token the dialog shows, which the
    /// dialog follows in the token's place.
    following: RwSignal<Option<Paired>>,
}

impl Token {
    fn new() -> Self {
        Self {
            shown: RwSignal::new(None),
            secret: RwSignal::new(String::new()),
            ended: RwSignal::new(None),
            left: RwSignal::new(0),
            open: RwSignal::new(false),
            canceling: RwSignal::new(None),
            page_said: RwSignal::new(None),
            said: RwSignal::new(None),
            last_shown: StoredValue::new(None),
            earlier_said: RwSignal::new(None),
            unused: UnusedTokens::new(),
            following: RwSignal::new(None),
        }
    }

    /// Has the unused tokens' list read itself again.
    fn list_again(self) {
        self.unused.ask();
    }

    /// Says what the cancel of the closed token `id` came to: in full for
    /// the last token the dialog showed; for an earlier one, only that it
    /// still works, so its answer is never read as the later token's. The
    /// section shows it, and the announcer says it (§4.5): the section is
    /// no live region of its own.
    fn say_closed(self, localizer: &Localizer, id: &str, answer: Option<&Posted>) {
        let Some(closed) = pairing::closed_cancel(self.last_shown(id), answer) else {
            return;
        };
        let (said, shown) = match closed {
            ClosedCancel::Last(said) => (said, self.page_said),
            ClosedCancel::Earlier(said) => (Some(said), self.earlier_said),
        };
        let said = said.map(|said| text(localizer, said));
        // A section gone with Settings meanwhile has nobody to tell.
        if shown.try_set(said.clone()).is_some() {
            return;
        }
        if let Some(said) = said {
            reply(Politeness::Polite, &said);
        }
    }

    /// Whether `id` is the last token the dialog showed.
    fn last_shown(self, id: &str) -> bool {
        self.last_shown
            .try_with_value(|last| pairing::same_token(last.as_deref(), Some(id)))
            .unwrap_or(false)
    }

    /// Whether Cancel this token cancels the token `id`.
    fn cancelable(self, id: &str) -> bool {
        let ended = self.ended.with_untracked(Option::is_some);
        self.canceling
            .with_untracked(|canceling| pairing::cancelable(ended, canceling.as_deref(), id))
    }

    /// Whether the open dialog shows the token `id`.
    fn shows(self, id: &str) -> bool {
        let open = self.open.get_untracked();
        self.shown.with_untracked(|shown| {
            pairing::shows(open, shown.as_ref().map(|shown| shown.id.as_str()), id)
        })
    }

    /// Shows `made` in the dialog and starts counting its life down.
    fn show(self, made: PairingTokenDto) {
        let countdown = Countdown::new(made.seconds_left, PageClock.now());
        let id = made.token_id.clone();
        self.last_shown.set_value(Some(id.clone()));
        self.secret.set(made.token);
        self.left.set(made.seconds_left);
        self.ended.set(None);
        self.following.set(None);
        self.said.set(None);
        self.shown.set(Some(Shown {
            id: made.token_id,
            fingerprint: made.fingerprint,
            address: made.address,
            expires_at: made.expires_at,
            certificate: made.certificate,
        }));
        self.open.set(true);
        self.count_down(id, countdown);
    }

    /// Counts the token `id` down until it lapses, it ends otherwise, or
    /// the dialog shows another.
    fn count_down(self, id: String, countdown: Countdown) {
        spawn_local(async move {
            loop {
                gloo_timers::future::sleep(TICK).await;
                // A section gone with Settings meanwhile has nothing to count.
                let counting = self.shown.try_with_untracked(|shown| {
                    pairing::counts_down(
                        shown.as_ref().map(|shown| shown.id.as_str()),
                        &id,
                        self.ended.with_untracked(Option::is_some),
                    )
                });
                if counting != Some(true) {
                    return;
                }
                let left = countdown.left(PageClock.now());
                self.left.set(left);
                if left == 0 {
                    self.end(Ended::Lapsed);
                    return;
                }
            }
        });
    }

    /// Ends the live token: its text and buttons give way to a status and
    /// Make a new token, or to the machine that used it, which takes focus
    /// if the token's field or a button that went had it.
    fn end(self, how: Ended) {
        let had_focus = [TOKEN_ID, COPY_ID, CANCEL_ID].into_iter().any(|id| {
            web_sys::window()
                .and_then(|window| window.document())
                .and_then(|document| document.get_element_by_id(id))
                .is_some_and(|button| holds_focus(&button))
        });
        self.secret.set(String::new());
        self.ended.set(Some(how));
        if had_focus {
            let to = if how == Ended::Used {
                GROUP_ID
            } else {
                MAKE_NEW_ID
            };
            request_animation_frame(move || {
                focus_element(to);
            });
        }
    }

    /// Follows the machine that `paired`, in the token's place, when it
    /// paired with the token the open dialog shows and the dialog follows
    /// none yet. A section gone with Settings has no dialog to follow it.
    fn follow(self, paired: Paired) {
        let follows = self.open.try_get_untracked().is_some_and(|open| {
            self.shown.with_untracked(|shown| {
                self.following.with_untracked(|following| {
                    pairing::follows(
                        open,
                        shown.as_ref().map(|shown| shown.id.as_str()),
                        following.is_some(),
                        &paired,
                    )
                })
            })
        });
        if follows {
            self.following.set(Some(paired));
            self.end(Ended::Used);
        }
    }
}

/// A request the hub didn't answer, or answered with what isn't a token.
fn unanswered(localizer: &Localizer) -> Sentence {
    Sentence::new(&text(localizer, msg::UI_PAIRING_UNANSWERED), None)
}

/// The Agents section: what pairing is, the form that makes a token, and
/// the dialog that shows it. `on` is sign-in: the step-up asks for the
/// admin password then, and for the hub key's ID with sign-in off, which
/// anyone can read. So with sign-in off the section warns that a hub
/// reached through a reverse proxy, which makes a request from anywhere
/// look local, must turn sign-in on (decision 120, "Who may make a token,
/// approve or re-key").
#[component]
pub(crate) fn Agents(localizer: Arc<Localizer>, on: bool) -> impl IntoView {
    let t = {
        let localizer = Arc::clone(&localizer);
        move |id| text(&localizer, id)
    };
    let hub = use_context::<HubKey>()
        .and_then(|HubKey(key)| key.get_untracked())
        .and_then(|(_, key)| key);
    // The hub's own certificate is offered while it serves one, first when
    // the page came in over it; a certificate authority's otherwise.
    let serves_own = hub
        .as_ref()
        .is_some_and(|hub| hub.own_certificate.is_some());
    let certificate = RwSignal::new(pairing::first_choice(
        hub.as_ref().map(|hub| hub.certificate),
        serves_own,
    ));
    let fingerprint = hub.map(|key| key.fingerprint).unwrap_or_default();
    let (step_up, proxy_warning) = if on {
        (StepUp::Password, None)
    } else {
        let step_up = StepUp::Fingerprint {
            label: t(msg::UI_PAIRING_KEY_FINGERPRINT_LABEL),
            hint: t(msg::UI_PAIRING_KEY_FINGERPRINT_HINT),
            fingerprint,
        };
        let warning = view! { <ProxyWarning localizer=Arc::clone(&localizer) /> };
        (step_up, Some(warning))
    };
    // The page's own address is guessed where another machine can use it,
    // and named with Change; anywhere else it is asked for at once
    // (decision 193).
    let origin = ws::origin();
    let editing = RwSignal::new(!pairing::guessed(&origin));
    let address = RwSignal::new(origin);
    // "Add a machine" leads to the form's first control.
    let add = Callback::new(move |()| {
        focus_element(if editing.get_untracked() {
            ADDRESS_ID
        } else {
            CHANGE_ID
        });
    });
    let change = Callback::new(move |()| {
        editing.set(true);
        request_animation_frame(|| {
            focus_element(ADDRESS_ID);
        });
    });
    let life_typed = RwSignal::new(DEFAULT_LIFE.to_owned());
    let life_error = RwSignal::new(None::<String>);
    let confirmation = RwSignal::new(String::new());
    let step_up_error = RwSignal::new(None::<String>);
    let problem = RwSignal::new(None::<Sentence>);
    say_refusals(problem);
    let busy = RwSignal::new(false);
    let token = Token::new();
    // The Machines tab's list, which the dialog's machine shares, and each
    // machine that pairs, for the dialog to follow.
    let listed = Listed::new();
    let on_paired = Callback::new(move |paired: Paired| token.follow(paired));

    let make_localizer = Arc::clone(&localizer);
    let make = Callback::new(move |()| {
        if busy.get_untracked() {
            return;
        }
        problem.set(None);
        token.page_said.set(None);
        step_up_error.set(None);
        let Some(life_minutes) = life(&life_typed.get_untracked()) else {
            life_error.set(Some(text(&make_localizer, msg::UI_PAIRING_LIFE_INVALID)));
            focus_element(LIFE_ID);
            return;
        };
        life_error.set(None);
        let (asked_address, asked_certificate) =
            asked(&address.get_untracked(), certificate.get_untracked());
        let ask = MakePairingTokenDto {
            address: asked_address,
            certificate: asked_certificate,
            life_minutes: Some(life_minutes),
            confirmation: confirmation.get_untracked(),
        };
        // The step-up is asked for again each time (decision 121).
        confirmation.set(String::new());
        busy.set(true);
        let localizer = Arc::clone(&make_localizer);
        spawn_local(async move {
            let answer = ws::post(&format!("{}{PAIRING_TOKENS_PATH}", ws::origin()), &ask).await;
            if busy.try_get_untracked().is_none() {
                // Settings was left while the token was made: nobody saw it,
                // so no machine can be given it, and it is canceled.
                let made = match &answer {
                    Some(Posted::Done(body)) => serde_json::from_str::<PairingTokenDto>(body).ok(),
                    _ => None,
                };
                if let Some(made) = made {
                    ws::delete(&pairing::cancel_url(&ws::origin(), &made.token_id)).await;
                }
                return;
            }
            busy.set(false);
            match answer {
                Some(Posted::Done(body)) => match serde_json::from_str::<PairingTokenDto>(&body) {
                    Ok(made) => {
                        token.show(made);
                        token.list_again();
                    }
                    Err(_) => problem.set(Some(unanswered(&localizer))),
                },
                Some(Posted::Refused(ErrorCode::StepUpFailed, ..)) => {
                    let words = text(&localizer, msg::UI_PAIRING_STEP_UP_FAILED);
                    step_up_error.set(Some(words.clone()));
                    point_at_refusal(STEP_UP_ID, &words);
                }
                Some(Posted::Refused(code, args, detail)) => problem.set(Some(refused_sentence(
                    &localizer,
                    code,
                    &args,
                    detail.as_deref(),
                ))),
                None => problem.set(Some(unanswered(&localizer))),
            }
        });
    });

    // Leaving the dialog clears the token from the page and keeps it until
    // it lapses (decision 193): the unused tokens' list shows it. A cancel
    // Cancel this token sent, still on its way, answers for the token.
    Effect::new(move |was_open: Option<bool>| {
        let now = token.open.get();
        if pairing::left(was_open, now) {
            token.secret.set(String::new());
            token.shown.set(None);
            token.ended.set(None);
            token.following.set(None);
            token.said.set(None);
        }
        now
    });

    let fields_localizer = Arc::clone(&localizer);
    let guess_localizer = Arc::clone(&localizer);
    let problem_localizer = Arc::clone(&localizer);
    view! {
        <section aria-labelledby=HEADING_ID>
            <h2 id=HEADING_ID tabindex="-1">
                {t(msg::UI_AGENTS_HEADING)}
            </h2>
            <p>{t(msg::UI_AGENTS_INTRO)}</p>
            <p class=ACTIONS>
                <Button content=Content::Text(t(msg::UI_AGENTS_ADD_MACHINE).into()) on_press=add />
            </p>
            {proxy_warning}
            <p>{move || token.page_said.get()}</p>
            <p>{move || token.earlier_said.get()}</p>
            <machines::Machines
                localizer=Arc::clone(&localizer)
                step_up=step_up.clone()
                tokens=token.unused
                listed=listed
                on_paired=on_paired
            />
            <h3>{t(msg::UI_PAIRING_NEW_HEADING)}</h3>
            {move || problem.get().map(|sentence| refusal_alert(&problem_localizer, sentence))}
            {move || {
                if editing.get() {
                    view! {
                        <AddressFields
                            localizer=Arc::clone(&fields_localizer)
                            address=address
                            certificate=certificate
                            serves_own=serves_own
                        />
                    }
                        .into_any()
                } else {
                    let words = pairing::guess(
                        &guess_localizer,
                        &address.get_untracked(),
                        certificate.get_untracked(),
                    );
                    view! {
                        <p id=GUESS_ID>{words}</p>
                        <p class=ACTIONS>
                            <Button
                                id=CHANGE_ID
                                content=Content::Text(
                                    text(&guess_localizer, msg::UI_PAIRING_CHANGE).into(),
                                )
                                fuller_name=Signal::stored(
                                    text(&guess_localizer, msg::UI_PAIRING_CHANGE_NAME),
                                )
                                described_by=Some(GUESS_ID.to_owned())
                                on_press=change
                            />
                        </p>
                    }
                        .into_any()
                }
            }}
            <TextField
                id=LIFE_ID
                localizer=Arc::clone(&localizer)
                label=t(msg::UI_PAIRING_LIFE_LABEL)
                description=t(msg::UI_PAIRING_LIFE_HINT)
                error=life_error
                value=life_typed
            />
            <StepUpField
                id=STEP_UP_ID
                localizer=Arc::clone(&localizer)
                step_up=step_up.clone()
                value=confirmation
                error=step_up_error
                on_page=true
            />
            <p class=ACTIONS>
                <Button
                    id=MAKE_ID
                    content=Content::Text(t(msg::UI_PAIRING_MAKE).into())
                    busy=busy
                    on_press=make
                />
            </p>
            <PairingTokens localizer=Arc::clone(&localizer) list=token.unused />
            <PairingDialog
                localizer=Arc::clone(&localizer)
                token=token
                listed=listed
                step_up=step_up
            />
        </section>
    }
}

/// The address machines will use, with its warning while it is loopback or
/// plain, and the certificate the token trusts: a choice while the hub
/// serves its own and the address is `https://`, words otherwise. A plain
/// address shows no certificate, so it is offered no choice of one (#1343).
#[component]
fn AddressFields(
    localizer: Arc<Localizer>,
    address: RwSignal<String>,
    certificate: RwSignal<&'static str>,
    serves_own: bool,
) -> impl IntoView {
    let t = {
        let localizer = Arc::clone(&localizer);
        move |id| text(&localizer, id)
    };
    let plain = Memo::new(move |_| Scheme::plain(&address.get()));
    let warning = Memo::new(move |_| AddressWarning::of(&address.get()));
    let warning_localizer = Arc::clone(&localizer);
    let choice_t = t.clone();
    view! {
        <TextField
            id=ADDRESS_ID
            localizer=Arc::clone(&localizer)
            label=t(msg::UI_PAIRING_ADDRESS_LABEL)
            description=t(msg::UI_PAIRING_ADDRESS_HINT)
            also_described_by=Signal::derive(move || {
                warning.get().map(|_| WARNING_ID.to_owned())
            })
            value=address
        />
        {move || {
            warning
                .get()
                .map(|warning| {
                    let words = text(
                        &warning_localizer,
                        match warning {
                            AddressWarning::Loopback => msg::UI_PAIRING_WARNING_LOOPBACK,
                            AddressWarning::Plain => msg::UI_PAIRING_WARNING_PLAIN,
                        },
                    );
                    view! {
                        <div id=WARNING_ID>
                            <Alert localizer=Arc::clone(&warning_localizer) tone=AlertTone::Warning>
                                {words}
                            </Alert>
                        </div>
                    }
                })
        }}
        {move || {
            if plain.get() {
                let words = if serves_own {
                    msg::UI_PAIRING_CERTIFICATE_NONE
                } else {
                    msg::UI_PAIRING_CERTIFICATE_NONE_UNSERVED
                };
                view! { <p>{choice_t(words)}</p> }.into_any()
            } else if serves_own {
                view! {
                    <RadioGroup
                        name=CERTIFICATE_GROUP
                        legend=choice_t(msg::UI_PAIRING_CERTIFICATE_LEGEND)
                        description=choice_t(msg::UI_PAIRING_CERTIFICATE_HINT)
                        options=vec![
                            (PINNED, choice_t(msg::UI_PAIRING_CERTIFICATE_OWN)),
                            (CA, choice_t(msg::UI_PAIRING_CERTIFICATE_CA)),
                        ]
                        chosen=certificate
                    />
                }
                    .into_any()
            } else {
                view! { <p>{choice_t(msg::UI_PAIRING_CERTIFICATE)}</p> }.into_any()
            }
        }}
    }
}

/// The warning that a hub reached through a reverse proxy must turn
/// sign-in on, with the way to the guide's section that says why, in the
/// alert's own text color (§4.5, "Alert").
#[component]
fn ProxyWarning(localizer: Arc<Localizer>) -> impl IntoView {
    let words = text(&localizer, msg::UI_AGENTS_PROXY_SIGN_IN);
    let link = text(&localizer, msg::UI_AGENTS_PROXY_LINK);
    let link_localizer = Arc::clone(&localizer);
    view! {
        <Alert localizer=localizer tone=AlertTone::Warning>
            {words}
            " "
            {Destination::outside(PROXY_GUIDE_URL)
                .map(|to| {
                    view! {
                        <Link
                            to=to
                            localizer=link_localizer
                            tone=LinkTone::Inherit
                            placement=LinkPlacement::InText
                        >
                            {link}
                        </Link>
                    }
                })}
        </Alert>
    }
}

/// The dialog that shows a new pairing token, the only time it is shown:
/// the hub key's fingerprint in full, the address, the certificate and when
/// it lapses, counted down, then the token, which a printout leaves out. It
/// starts on Copy, so a stray Enter copies rather than throwing the token
/// away, and says beside Close that closing keeps it until it lapses. Once
/// a machine pairs with the token, the token, its details and its buttons
/// give way to a status line naming the machine and to the machine's group,
/// with Approve, by `step_up`, and Reject; it reads the machine from
/// `listed`, the Machines tab's list.
#[component]
fn PairingDialog(
    localizer: Arc<Localizer>,
    token: Token,
    listed: Listed,
    step_up: StepUp,
) -> impl IntoView {
    let t = {
        let localizer = Arc::clone(&localizer);
        move |id| text(&localizer, id)
    };
    let copy_button = NodeRef::<leptos::html::Button>::new();
    let fingerprint_name = t(msg::UI_PAIRING_FINGERPRINT);
    let copied = t(msg::UI_PAIRING_COPIED);
    let copy_refused = t(msg::UI_PAIRING_COPY_FAILED);
    let copy = Callback::new(move |()| {
        let secret = token.secret.get_untracked();
        if !secret.is_empty() {
            crate::components::copy_text(&secret, token.said, copied.clone(), copy_refused.clone());
        }
    });
    let cancel_localizer = Arc::clone(&localizer);
    let cancel = Callback::new(move |()| {
        let Some(id) = token
            .shown
            .with_untracked(|shown| shown.as_ref().map(|shown| shown.id.clone()))
        else {
            return;
        };
        if !token.cancelable(&id) {
            return;
        }
        token.canceling.set(Some(id.clone()));
        let localizer = Arc::clone(&cancel_localizer);
        spawn_local(async move {
            let answer = ws::delete(&pairing::cancel_url(&ws::origin(), &id)).await;
            if token.canceling.try_get_untracked().is_none() {
                return;
            }
            token.list_again();
            if token
                .canceling
                .with_untracked(|canceling| pairing::cancel_on_its_way(canceling.as_deref(), &id))
            {
                token.canceling.set(None);
            }
            // Left while the cancel was on its way: the section says its
            // answer, since closing the dialog sends no cancel of its own.
            if !token.shows(&id) {
                token.say_closed(&localizer, &id, answer.as_ref());
                return;
            }
            match answer {
                Some(Posted::Done(_)) => token.end(Ended::Canceled),
                Some(Posted::Refused(code, args, detail)) => {
                    token.said.set(Some(
                        refused_sentence(&localizer, code, &args, detail.as_deref()).plain(),
                    ));
                }
                None => token
                    .said
                    .set(Some(text(&localizer, msg::UI_PAIRING_UNANSWERED))),
            }
        });
    });
    // The zone the browser reads its clock in, asked once: the dialog writes
    // the token's lapse time in it, beside that zone's offset (§8.4).
    let viewer = l10n::viewer_zone();
    let status_viewer = viewer.clone();
    let shown_localizer = Arc::clone(&localizer);
    let status_localizer = Arc::clone(&localizer);
    let token_t = t.clone();
    let token_localizer = Arc::clone(&localizer);
    let new_t = t.clone();
    let paired_localizer = Arc::clone(&localizer);
    // True only while the token still works: a canceled, lapsed or used one
    // isn't kept by closing.
    let close_note = t(msg::UI_PAIRING_CLOSE_NOTE);
    // Whether a machine used the token, which then no longer matters: its
    // details give way to the machine's. They stay as an unseen, inert
    // spacer the machine's group stands over, so the group's Approve, which
    // may approve at once, falls below where Copy the token was and no click
    // aimed at Copy lands on it (decision 121).
    let used_up = Memo::new(move |_| token.ended.get() == Some(Ended::Used));
    // What Escape does while the machine that used the token shows, and
    // whether its request is on its way: its group puts them here, and they
    // go with the group.
    let paired_escape = StoredValue::new(None::<Callback<(), bool>>);
    let paired_held = StoredValue::new(None::<Signal<bool>>);
    let on_escape = Callback::new(move |()| {
        paired_escape
            .try_get_value()
            .flatten()
            .and_then(|escape| escape.try_run(()))
            == Some(true)
    });
    let holds_escape = Callback::new(move |()| {
        paired_held
            .try_get_value()
            .flatten()
            .and_then(|held| held.try_get_untracked())
            == Some(true)
    });
    view! {
        <ReviewDialog
            open=token.open
            title=t(msg::UI_PAIRING_DIALOG_TITLE)
            dismiss_label=t(msg::UI_REVIEW_CLOSE)
            confirm=None
            returns_to=MAKE_ID.to_owned()
            described_by=BODY_ID.to_owned()
            fallback=HEADING_ID.to_owned()
            starts_on=copy_button
            on_escape=on_escape
            holds_escape=holds_escape
        >
            <p id=BODY_ID>{t(msg::UI_PAIRING_DIALOG_BODY)}</p>
            <p role="status">
                {move || {
                    let ended = token.ended.get()?;
                    Some(
                        match ended {
                            Ended::Canceled => text(&status_localizer, msg::UI_PAIRING_CANCELED),
                            Ended::Lapsed => {
                                let expires_at = token
                                    .shown
                                    .with(|shown| {
                                        shown.as_ref().map(|shown| shown.expires_at.clone())
                                    })?;
                                lapsed(&status_localizer, status_viewer.as_ref(), &expires_at)
                            }
                            Ended::Used => {
                                token
                                    .following
                                    .with(|following| {
                                        following
                                            .as_ref()
                                            .map(|paired| {
                                                used(&status_localizer, status_viewer.as_ref(), paired)
                                            })
                                    })?
                            }
                        },
                    )
                }}
            </p>
            <div class="grid grid-cols-[minmax(0,1fr)] gap-4">
                <div
                    class="col-start-1 row-start-1 flex flex-col gap-4"
                    class:invisible=used_up
                    inert=move || used_up.get().then_some("")
                >
                    {move || {
                        let localizer = Arc::clone(&shown_localizer);
                        let name = fingerprint_name.clone();
                        token
                            .shown
                            .get()
                            .map(|shown| {
                                let lapses_localizer = Arc::clone(&localizer);
                                let lapses_viewer = viewer.clone();
                                let expires_at = shown.expires_at.clone();
                                view! {
                                    <dl>
                                        <dt>{name.clone()}</dt>
                                        <dd>
                                            <Fingerprint value=shown.fingerprint name=name />
                                        </dd>
                                        <dt>{text(&localizer, msg::UI_PAIRING_ADDRESS)}</dt>
                                        <dd>{shown.address}</dd>
                                        {shown
                                            .certificate
                                            .map(|certificate| {
                                                let said = text(
                                                    &localizer,
                                                    match certificate {
                                                        TokenCertificateDto::Pinned => {
                                                            msg::UI_PAIRING_CERTIFICATE_PINNED
                                                        }
                                                        TokenCertificateDto::Ca => msg::UI_PAIRING_CERTIFICATE_CA,
                                                    },
                                                );
                                                view! {
                                                    <dt>
                                                        {text(&localizer, msg::UI_PAIRING_CERTIFICATE_LABEL)}
                                                    </dt>
                                                    <dd>{said}</dd>
                                                }
                                            })}
                                        <dt>{text(&localizer, msg::UI_PAIRING_LAPSES_LABEL)}</dt>
                                        <dd>
                                            {move || lapses(
                                                &lapses_localizer,
                                                lapses_viewer.as_ref(),
                                                &expires_at,
                                                token.left.get(),
                                            )}
                                        </dd>
                                    </dl>
                                }
                            })
                    }}
                    {move || {
                        (token.ended.get().is_none() || used_up.get())
                            .then(|| {
                                view! {
                                    <div class="print:hidden">
                                        <TextField
                                            id=TOKEN_ID
                                            localizer=Arc::clone(&token_localizer)
                                            label=token_t(msg::UI_PAIRING_TOKEN)
                                            value=token.secret
                                            kind=Kind::Code
                                            access=Access::ReadOnly
                                            token=true
                                        />
                                    </div>
                                    <p class=ACTIONS>
                                        <Button
                                            id=COPY_ID
                                            content=Content::Text(token_t(msg::UI_PAIRING_COPY).into())
                                            node_ref=copy_button
                                            on_press=copy
                                        />
                                        <Button
                                            id=CANCEL_ID
                                            content=Content::Text(
                                                token_t(msg::UI_PAIRING_CANCEL).into(),
                                            )
                                            busy=Signal::derive(move || {
                                                token
                                                    .canceling
                                                    .with(|canceling| {
                                                        token
                                                            .shown
                                                            .with(|shown| {
                                                                pairing::canceling_shown(
                                                                    canceling.as_deref(),
                                                                    shown.as_ref().map(|shown| shown.id.as_str()),
                                                                )
                                                            })
                                                    })
                                            })
                                            on_press=cancel
                                        />
                                    </p>
                                }
                            })
                    }}
                </div>
                {move || {
                    token
                        .following
                        .get()
                        .map(|paired| {
                            view! {
                                <PairedMachine
                                    localizer=Arc::clone(&paired_localizer)
                                    paired=paired
                                    listed=listed
                                    step_up=step_up.clone()
                                    on_escape=paired_escape
                                    escape_held=paired_held
                                />
                            }
                        })
                }}
            </div>
            {move || {
                token
                    .ended
                    .get()
                    .filter(|ended| *ended != Ended::Used)
                    .map(|_| {
                        view! {
                            <p class=ACTIONS>
                                <Button
                                    id=MAKE_NEW_ID
                                    content=Content::Text(new_t(msg::UI_PAIRING_MAKE_NEW).into())
                                    on_press=Callback::new(move |()| token.open.set(false))
                                />
                            </p>
                        }
                    })
            }}
            <p aria-live="polite" aria-atomic="true">
                {move || token.said.get()}
            </p>
            {move || { token.ended.get().is_none().then(|| view! { <p>{close_note.clone()}</p> }) }}
        </ReviewDialog>
    }
}

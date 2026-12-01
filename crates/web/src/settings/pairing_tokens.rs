//! The Machines tab's unused pairing tokens, on a hub (§16, decision 193):
//! each by its token ID, with when it was made and when it lapses, never its
//! text, which the hub doesn't keep (I4). Closing the pairing dialog keeps
//! its token, so this list is where a person ends one no machine should
//! use: Revoke opens a review that starts on Cancel, with no step-up, since
//! revoking only takes authority away (decision 120).
//!
//! The list is read when the tab is built, each time it is asked to
//! (`UnusedTokens::ask`: the Agents section made or canceled a token, or the
//! Machines tab's events stream opened or heard a machine start waiting,
//! which may have used a listed token), and a second after the soonest
//! token lapses. "Pause live updates" holds what it shows (A3).
//! `pairing.rs` and `pairing/unused.rs` decide for it.

use std::sync::Arc;
use std::time::Duration;

use api::{MsgArg, PAIRING_TOKENS_PATH, PairingTokensDto, UnusedPairingTokenDto};
use gloo_timers::callback::Timeout;
use l10n::{Localizer, msg};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::announcer::Politeness;
use crate::backend::Rereads;
use crate::components::button::Content;
use crate::components::{
    Button, Column, Confirmation, Name, ReviewDialog, Sentences, State, Table, Working,
    dialog_refusal_alert, hand_focus_when_gone,
};
use crate::live::reply;
use crate::pairing::unused::{UnusedTokens, gone_on_refusal};
use crate::pairing::{cancel_url, next_lapse};
use crate::repositories::Sentence;
use crate::routes::{instant, refused_sentence, text_with};
use crate::text;
use crate::variants::{Rem, Size, Tone};
use crate::visit::Visit;
use crate::ws::{self, Posted};

/// The list's heading, which names its table and takes focus when a
/// revoked token's row leaves it.
const HEADING_ID: &str = "pairing-tokens-heading";
/// What the review of revoking says first, its description.
const REVOKE_BODY_ID: &str = "pairing-tokens-revoke-body";
/// How long one read of the list may take before it counts as unanswered.
const READ_PATIENCE: Duration = Duration::from_secs(5);
/// How long the list waits before it asks again after a read that went
/// unanswered while none had answered: the "few seconds" it says.
const ASK_AGAIN: Duration = Duration::from_secs(3);

/// The id of the button that revokes the token `token_id`, where focus
/// returns when its review is dismissed.
fn revoke_id(token_id: &str) -> String {
    format!("pairing-tokens-revoke-{token_id}")
}

/// `id` of a message about the token `token_id`.
fn of_token(localizer: &Localizer, id: l10n::MessageId, token_id: &str) -> String {
    text_with(localizer, id, &[("id", MsgArg::Text(token_id.to_owned()))])
}

/// How the list's reads are paced, and the one timer that waits for its
/// soonest token to lapse.
#[derive(Clone, Copy)]
struct Reads {
    list: UnusedTokens,
    rereads: StoredValue<Rereads>,
    /// The lapse wait: each read's replaces, and so cancels, the last one's.
    lapse: StoredValue<Option<Timeout>, LocalStorage>,
}

/// Reads the list into `reads.list`, paced as the machines' reads are
/// (`ws::reread_hub`), and waits for the soonest token to lapse to read it
/// again. A read lasts no longer than the `visit`.
fn read(reads: Reads, visit: &Visit) {
    let list = reads.list;
    let lapse_visit = visit.clone();
    ws::reread_hub(
        format!("{}{PAIRING_TOKENS_PATH}", ws::origin()),
        reads.rereads,
        visit,
        (READ_PATIENCE, ASK_AGAIN),
        move |read: Option<PairingTokensDto>| {
            let Some(read) = read else {
                let waiting = matches!(
                    list.state.try_get_untracked(),
                    Some(State::Loading | State::Unreachable)
                );
                if waiting {
                    let _ = list.state.try_set(State::Unreachable);
                }
                return waiting;
            };
            let wait = next_lapse(&read.tokens);
            let _ = list.tokens.try_set(read.tokens);
            let _ = list.state.try_set(State::Ready);
            read_on_lapse(reads, &lapse_visit, wait);
            false
        },
    );
}

/// Reads the list again once `wait` is over, canceling the wait set
/// before; no wait when no token is listed.
fn read_on_lapse(reads: Reads, visit: &Visit, wait: Option<Duration>) {
    let timer = wait.map(|wait| {
        let visit = visit.clone();
        // At most a day and a second (`next_lapse`), which fits.
        let millis = u32::try_from(wait.as_millis()).unwrap_or(u32::MAX);
        Timeout::new(millis, move || read(reads, &visit))
    });
    // Dropping the last wait cancels it.
    let _ = reads.lapse.try_set_value(timer);
}

/// Reads the list now and each time it is asked to, until Settings is left.
fn follow(list: UnusedTokens) {
    let reads = Reads {
        list,
        rereads: StoredValue::new(Rereads::default()),
        lapse: StoredValue::new_local(None),
    };
    let (visit, departure) = Visit::begin();
    on_cleanup(move || {
        let _ = reads.lapse.try_set_value(None);
        drop(departure);
    });
    // Its first run is the tab's first read.
    Effect::new(move |_| {
        list.asks();
        read(reads, &visit);
    });
}

/// The unused pairing tokens and their Revoke buttons, as `list` holds them.
#[component]
pub(crate) fn PairingTokens(localizer: Arc<Localizer>, list: UnusedTokens) -> impl IntoView {
    follow(list);
    let chosen = RwSignal::new(None::<UnusedPairingTokenDto>);
    let open = RwSignal::new(false);
    let problem = RwSignal::new(None::<Sentence>);
    let busy = RwSignal::new(false);
    let choose = Callback::new(move |token: UnusedPairingTokenDto| {
        problem.set(None);
        chosen.set(Some(token));
        open.set(true);
    });
    let revoke_localizer = Arc::clone(&localizer);
    let revoke = Callback::new(move |()| {
        let Some(token) = chosen.get_untracked() else {
            return;
        };
        if busy.get_untracked() {
            return;
        }
        problem.set(None);
        busy.set(true);
        let localizer = Arc::clone(&revoke_localizer);
        spawn_local(async move {
            let answer = ws::delete(&cancel_url(&ws::origin(), &token.token_id)).await;
            if busy.try_set(false).is_some() {
                // The tab was left while the revoke was on its way.
                return;
            }
            match answer {
                Some(Posted::Done(_)) => {
                    list.revoked(&token.token_id);
                    // Said through the announcer: the review still makes the
                    // page inert, so no live region of the tab's is heard.
                    let words =
                        of_token(&localizer, msg::UI_PAIRING_TOKEN_REVOKED, &token.token_id);
                    reply(Politeness::Polite, &words);
                    open.set(false);
                }
                Some(Posted::Refused(code, args, detail)) => {
                    problem.set(Some(refused_sentence(
                        &localizer,
                        code,
                        &args,
                        detail.as_deref(),
                    )));
                    // A token no longer held was used or lapsed meanwhile:
                    // the row shows as the hub holds it now.
                    if gone_on_refusal(code) {
                        list.revoked(&token.token_id);
                    }
                }
                None => problem.set(Some(Sentence::new(
                    &text(&localizer, msg::UI_PAIRING_UNANSWERED),
                    None,
                ))),
            }
            // The list is read again: a token the hub no longer holds goes.
            list.ask();
        });
    });
    let (header, columns) = columns(&localizer, choose);
    let review_localizer = Arc::clone(&localizer);
    view! {
        <h3 id=HEADING_ID tabindex="-1">
            {text(&localizer, msg::UI_PAIRING_TOKENS_HEADING)}
        </h3>
        <Table
            name=Name::Heading(HEADING_ID.to_owned())
            row_header=header
            columns=columns
            rows=list.shown()
            key=|row: &UnusedPairingTokenDto| row.token_id.clone()
            state=list.shown_state()
            sentences=Sentences {
                loading: text(&localizer, msg::UI_PAIRING_TOKENS_LOADING),
                empty: text(&localizer, msg::UI_PAIRING_TOKENS_NONE),
                unreachable: text(&localizer, msg::UI_PAIRING_TOKENS_UNREACHABLE),
            }
        />
        {move || {
            chosen
                .get()
                .map(|token| revoke_review(&review_localizer, &token, open, problem, revoke, busy))
        }}
    }
}

/// The review of revoking `token`: it starts on Cancel, and asks for no
/// step-up (decision 120).
fn revoke_review(
    localizer: &Arc<Localizer>,
    token: &UnusedPairingTokenDto,
    open: RwSignal<bool>,
    problem: RwSignal<Option<Sentence>>,
    revoke: Callback<()>,
    busy: RwSignal<bool>,
) -> impl IntoView + use<> {
    let id = &token.token_id;
    let problem_localizer = Arc::clone(localizer);
    let body = text(localizer, msg::UI_PAIRING_TOKEN_REVOKE_BODY);
    view! {
        <ReviewDialog
            open=open
            title=of_token(localizer, msg::UI_PAIRING_TOKEN_REVOKE_TITLE, id)
            dismiss_label=text(localizer, msg::UI_REVIEW_CANCEL)
            confirm=Some(Confirmation {
                label: of_token(localizer, msg::UI_PAIRING_TOKEN_REVOKE, id),
                tone: Tone::Error,
                action: revoke,
            })
            returns_to=revoke_id(id)
            described_by=REVOKE_BODY_ID.to_owned()
            working=Working {
                active: busy.into(),
                status: of_token(localizer, msg::UI_PAIRING_TOKEN_REVOKING, id),
            }
            fallback=HEADING_ID.to_owned()
        >
            <p id=REVOKE_BODY_ID>{body}</p>
            {move || {
                problem.get().map(|sentence| dialog_refusal_alert(&problem_localizer, sentence))
            }}
        </ReviewDialog>
    }
}

/// A cell of a time the hub wrote, in the viewer's `zone`, in a `<time>`
/// that gives it to a program as the hub wrote it.
fn time_cell(localizer: &Localizer, zone: Option<&api::IanaZone>, raw: &str) -> AnyView {
    let words = instant(localizer, raw, zone);
    view! { <time datetime=raw.to_owned()>{words}</time> }.into_any()
}

/// The table's row header, the token ID, and its other columns: when the
/// token was made and when it lapses, and its Revoke button.
fn columns(
    localizer: &Arc<Localizer>,
    choose: Callback<UnusedPairingTokenDto>,
) -> (
    Column<UnusedPairingTokenDto>,
    Vec<Column<UnusedPairingTokenDto>>,
) {
    let zone = l10n::viewer_zone();
    let id = Column::new(
        "token-id",
        text(localizer, msg::UI_PAIRING_TOKENS_ID),
        Rem::tenths(50),
        |row: Signal<UnusedPairingTokenDto>| {
            view! { <bdi>{move || row.with(|row| row.token_id.clone())}</bdi> }.into_any()
        },
    );
    let (made_localizer, made_zone) = (Arc::clone(localizer), zone.clone());
    let made = Column::new(
        "made",
        text(localizer, msg::UI_PAIRING_TOKENS_MADE),
        Rem::tenths(90),
        move |row: Signal<UnusedPairingTokenDto>| {
            row.with_untracked(|row| time_cell(&made_localizer, made_zone.as_ref(), &row.made_at))
        },
    );
    let lapses_localizer = Arc::clone(localizer);
    let lapses = Column::new(
        "lapses",
        text(localizer, msg::UI_PAIRING_TOKENS_LAPSES),
        Rem::tenths(90),
        move |row: Signal<UnusedPairingTokenDto>| {
            row.with_untracked(|row| time_cell(&lapses_localizer, zone.as_ref(), &row.expires_at))
        },
    );
    let labels = Arc::clone(localizer);
    let action = Column::new(
        "action",
        text(localizer, msg::UI_PAIRING_TOKENS_ACTION),
        Rem::tenths(70),
        move |row: Signal<UnusedPairingTokenDto>| {
            // Drawn once, so a read of the list never replaces the button
            // focus is on; focus goes to the heading when its row leaves.
            let token_id = row.with_untracked(|row| row.token_id.clone());
            let label = of_token(&labels, msg::UI_PAIRING_TOKEN_REVOKE, &token_id);
            let button = NodeRef::<leptos::html::Button>::new();
            hand_focus_when_gone(button, HEADING_ID.to_owned());
            let press = Callback::new(move |()| choose.run(row.get_untracked()));
            view! {
                <Button
                    id=revoke_id(&token_id)
                    content=Content::Text(label.into())
                    size=Size::Small
                    node_ref=button
                    on_press=press
                />
            }
            .into_any()
        },
    );
    (id, vec![made, lapses, action])
}

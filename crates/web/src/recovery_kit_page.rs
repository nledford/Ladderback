//! The DOM glue of the hub's Recovery Kit (§16, decisions 120, "The
//! recovery key", and 121, "The Recovery Kit"): the kit's page and its
//! sheet, which prints as the kit and nothing else, the confirmation on a
//! page of its own, the banner while the kit waits, and the kit's section
//! in Settings. What each shows is decided in `recovery_kit.rs`, on the
//! host.
//!
//! The seed is held only in the kit page's own signal, filled from the
//! answer to its own request and dropped with the page, as the session
//! ends and as the page is hidden for another document: never in the
//! address, the title, storage, the announcer or an error (I4). It is drawn
//! as 13 [`Fingerprint`]s in an ordered list, one item per group named by
//! its number, so a screen reader reads it a group at a time, a character
//! at a time, and never as one string (decision 121, "Accessibility").

use std::sync::Arc;
use std::time::Duration;

use api::{
    ConfirmRecoveryKitDto, HUB_RECOVERY_KIT_CONFIRMATION_PATH, HUB_RECOVERY_KIT_DOWNLOAD_PATH,
    HUB_RECOVERY_KIT_GROUP_PATH, HUB_RECOVERY_KIT_PATH, KitGroupDto, MsgArg, OpenRecoveryKitDto,
    RecoveryKitDto, RecoveryKitStateDto,
};
use l10n::{Localizer, msg};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos::wasm_bindgen::{JsCast, JsValue};
use leptos_router::hooks::use_location;

use crate::announcer::Politeness;
use crate::components::ACTIONS;
use crate::components::alert::rules::AlertTone;
use crate::components::button::{Appearance, Content, Kind};
use crate::components::link::rules::{Destination, LinkPlacement, Matching};
use crate::components::text_field::Kind as FieldKind;
use crate::components::time_text::age_text;
use crate::components::{
    Alert, Banner, Button, Fingerprint, Link, StepUp, StepUpField, TextField, focus_element,
    point_at_refusal, refusal_alert, say_refusals, show_answer,
};
use crate::live::reply;
use crate::qr::Qr;
use crate::recovery_kit::{
    CONFIRM_PATH, ConfirmPage, DownloadRecorded, GROUPS, KitPage, KitRead, KitRefusal, ReadOrder,
    asks_group, banner_shown, banner_words, confirm_page, confirm_refusal, confirmed,
    download_recorded, download_refusal, field_errors, kit_page, last_view_words, made_on,
    open_refusal, seed_groups, status_words,
};
use crate::recovery_kit_file::{KitFile, file_name, kit_file};
use crate::repositories::Sentence;
use crate::routes::{NotFound, PAGE_HEADING_ID, PageHeading, refused_sentence, text_with};
use crate::settings::agents::hub_known;
use crate::sign_in::EndedSession;
use crate::variants::Tone;
use crate::ws::{self, Got, Posted};
use crate::{snapshots, text};

/// How long the page waits for the hub to say how the kit stands.
const READ_PATIENCE: Duration = Duration::from_secs(5);

/// The `id` of the password field that opens the kit.
const OPEN_PASSWORD_ID: &str = "recovery-kit-password";

/// The `id` of the password field that confirms the kit.
const CONFIRM_PASSWORD_ID: &str = "recovery-kit-confirm-password";

/// The `id` of the confirmation's group field.
const GROUP_ID: &str = "recovery-kit-group";

/// The `id` of the seed's heading, which names its list.
const SEED_HEADING_ID: &str = "recovery-kit-seed";

/// The `id` of the steps' heading, which names their list.
const STEPS_HEADING_ID: &str = "recovery-kit-steps";

/// The `id` of the kit's section's heading in Settings.
const SECTION_HEADING_ID: &str = "recovery-kit-section";

/// The class of the kit's sheet, the one part of the page that prints
/// while it shows (style.css, `@media print`).
const SHEET_CLASS: &str = "kit-sheet";

/// The command that shows the kit on the hub's computer, typed as it is in
/// every language.
const KIT_COMMAND: &str = "ladderback recovery-kit";

/// How the kit stands, as the hub last said it, which `App` provides: read
/// once for each standing on a hub, and again when a page of the kit
/// changes it, in the order [`ReadOrder`] keeps; unread until then, and on
/// a daemon that isn't a hub.
#[derive(Clone, Copy)]
pub(crate) struct KitStanding {
    read: RwSignal<KitRead>,
    order: StoredValue<ReadOrder>,
}

impl KitStanding {
    pub(crate) fn new() -> Self {
        Self {
            read: RwSignal::new(KitRead::Unread),
            order: StoredValue::new(ReadOrder::default()),
        }
    }

    /// A read for a new standing: every read on its way is older, and
    /// doesn't stand.
    pub(crate) fn fresh_read(self) -> u64 {
        self.order
            .try_update_value(|order| {
                order.change();
                order.send()
            })
            .unwrap_or_default()
    }

    /// The page stands where it has no kit: nothing is read, and no read on
    /// its way stands.
    pub(crate) fn forget(self) {
        self.order.try_update_value(ReadOrder::change);
        self.read.set(KitRead::Unread);
    }

    /// Reads how the kit stands for the read `sent`, and keeps the answer
    /// if it stands.
    pub(crate) async fn read_for(self, sent: u64, localizer: &Localizer) {
        let url = format!("{}{HUB_RECOVERY_KIT_PATH}", ws::origin());
        let answer = match ws::poll_got::<RecoveryKitStateDto>(&url, READ_PATIENCE).await {
            Some(Got::Read(state)) => KitRead::Read(state),
            Some(Got::Refused(code, args, detail)) => {
                KitRead::Failed(refused_sentence(localizer, code, &args, detail.as_deref()))
            }
            None => KitRead::Failed(unanswered(localizer)),
        };
        if self.order.try_update_value(|order| order.take(sent)) == Some(true) {
            self.read.try_update(|read| {
                *read = std::mem::replace(read, KitRead::Unread).answered(answer);
            });
        }
    }

    /// Reads how the kit stands again.
    fn reread(self, localizer: &Arc<Localizer>) {
        let sent = self
            .order
            .try_update_value(ReadOrder::send)
            .unwrap_or_default();
        let localizer = Arc::clone(localizer);
        spawn_local(async move { self.read_for(sent, &localizer).await });
    }

    /// The page confirmed the kit: nothing waits any more, whatever a read
    /// on its way says.
    fn confirm(self) {
        self.order.try_update_value(ReadOrder::change);
        self.read.try_update(|read| {
            if let KitRead::Read(state) = read {
                confirmed(state);
            }
        });
    }
}

/// The state `App` provides.
fn standing() -> KitStanding {
    use_context::<KitStanding>().unwrap_or_else(KitStanding::new)
}

/// The sentence for a request the hub didn't answer.
fn unanswered(localizer: &Localizer) -> Sentence {
    Sentence::new(&text(localizer, msg::UI_PAIRING_UNANSWERED), None)
}

/// A link to the kit's page `to`, in a sentence.
fn kit_link(localizer: &Arc<Localizer>, to: &str, words: String) -> impl IntoView + use<> {
    let localizer = Arc::clone(localizer);
    Destination::route(to, Matching::Exact).map(|to| {
        view! {
            <Link to=to localizer=localizer placement=LinkPlacement::InText>
                {words}
            </Link>
        }
    })
}

/// A read of how the kit stands that failed, as `sentence` says, and the
/// button that reads it again.
fn read_failed(
    localizer: &Arc<Localizer>,
    standing: KitStanding,
    sentence: Sentence,
) -> impl IntoView + use<> {
    let again = Arc::clone(localizer);
    view! {
        {refusal_alert(localizer, sentence)}
        <p class=ACTIONS>
            <Button
                content=Content::Text(text(localizer, msg::UI_RECOVERY_KIT_READ_AGAIN).into())
                on_press=Callback::new(move |()| standing.reread(&again))
            />
        </p>
    }
}

/// The banner on the hub's pages, but the kit's own, while the kit waits.
#[component]
pub(crate) fn KitBanner(localizer: Arc<Localizer>) -> impl IntoView {
    let pathname = use_location().pathname;
    let standing = standing();
    let shown = Memo::new(move |_| {
        standing.read.with(|read| {
            read.state()
                .filter(|state| banner_shown(Some(state), &pathname.get()))
                .map(banner_words)
        })
    });
    move || {
        shown.get().map(|(words, link, to)| {
            let link = kit_link(&localizer, to, text(&localizer, link));
            let words = text(&localizer, words);
            let banner = Arc::clone(&localizer);
            view! { <Banner localizer=banner>{words} " " {link}</Banner> }
        })
    }
}

/// The kit's section in Settings' Machines tab: whether it waits, and its
/// last view. It links nowhere: the banner above it does.
#[component]
pub(crate) fn KitSection(localizer: Arc<Localizer>) -> impl IntoView {
    let standing = standing();
    move || {
        let lines = match standing.read.get() {
            KitRead::Unread => return None,
            KitRead::Failed(sentence) => read_failed(&localizer, standing, sentence).into_any(),
            KitRead::Read(state) => {
                let (id, args) =
                    last_view_words(&state, |at| age_text(&localizer, at, ws::now_ms()));
                view! {
                    <p>{text(&localizer, status_words(&state))}</p>
                    <p>{text_with(&localizer, id, &args)}</p>
                }
                .into_any()
            }
        };
        Some(view! {
            <section aria-labelledby=SECTION_HEADING_ID>
                <h3 id=SECTION_HEADING_ID tabindex="-1">
                    {text(&localizer, msg::UI_RECOVERY_KIT_HEADING)}
                </h3>
                {lines}
            </section>
        })
    }
}

/// The kit's page on a hub; on a daemon that isn't one, what any path
/// nothing serves shows; nothing until the page knows which.
#[component]
pub(crate) fn KitRoute(localizer: Arc<Localizer>) -> impl IntoView {
    let hub = hub_known();
    move || match hub() {
        None => ().into_any(),
        Some(false) => view! { <NotFound localizer=Arc::clone(&localizer) /> }.into_any(),
        Some(true) => view! { <KitPageShown localizer=Arc::clone(&localizer) /> }.into_any(),
    }
}

/// The kit's page: what only the command shows, or the admin password that
/// opens the kit, then the kit's sheet. The kit goes as the session ends,
/// so a new sign-in asks for the password again, and as the page is hidden
/// for another document, so no back-forward cache keeps it.
#[component]
fn KitPageShown(localizer: Arc<Localizer>) -> impl IntoView {
    let standing = standing();
    let ended = use_context::<EndedSession>().map(|EndedSession(ended)| ended);
    let kit = RwSignal::new(None::<RecoveryKitDto>);
    let password = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let problem = RwSignal::new(None::<Sentence>);
    let busy = RwSignal::new(false);
    say_refusals(problem);
    if let Some(ended) = ended {
        Effect::new(move |_| {
            if ended.get() {
                kit.set(None);
            }
        });
    }
    let hidden = window_event_listener(leptos::ev::pagehide, move |_| {
        kit.try_set(None);
    });
    on_cleanup(move || hidden.remove());
    let open_localizer = Arc::clone(&localizer);
    let open = move || {
        if busy.get_untracked() {
            return;
        }
        problem.set(None);
        let ask = OpenRecoveryKitDto {
            confirmation: password.get_untracked(),
        };
        password.set(String::new());
        busy.set(true);
        let localizer = Arc::clone(&open_localizer);
        spawn_local(async move {
            let url = format!("{}{HUB_RECOVERY_KIT_PATH}", ws::origin());
            let answer = ws::post(&url, &ask).await;
            if busy.try_set(false).is_some() {
                // The page was left while the kit was on its way.
                return;
            }
            let refusal = match answer {
                Some(Posted::Done(answer)) => {
                    match serde_json::from_str::<RecoveryKitDto>(&answer) {
                        // A session that ended meanwhile shows no kit.
                        Ok(_) if ended.is_some_and(|ended| ended.get_untracked()) => {}
                        Ok(read) if seed_groups(&read.seed).is_some() => {
                            show_answer(error, None).await;
                            kit.set(Some(read));
                            focus_element(PAGE_HEADING_ID);
                            // Settings names this view as the last.
                            standing.reread(&localizer);
                        }
                        _ => problem.set(Some(unanswered(&localizer))),
                    }
                    return;
                }
                Some(Posted::Refused(code, args, detail)) => (code, args, detail),
                None => {
                    show_answer(error, None).await;
                    problem.set(Some(unanswered(&localizer)));
                    return;
                }
            };
            let (code, args, detail) = refusal;
            if let KitRefusal::Password(id) = open_refusal(code) {
                let words = text(&localizer, id);
                show_answer(error, Some(words.clone())).await;
                point_at_refusal(OPEN_PASSWORD_ID, &words);
                return;
            }
            show_answer(error, None).await;
            match open_refusal(code) {
                KitRefusal::Reread => standing.reread(&localizer),
                KitRefusal::Confirmed => standing.confirm(),
                _ => problem.set(Some(refused_sentence(
                    &localizer,
                    code,
                    &args,
                    detail.as_deref(),
                ))),
            }
        });
    };
    // Drawn again only when what the page shows changes, so a new read of
    // the state keeps the form and what is typed in it.
    let page = Memo::new(move |_| {
        standing.read.with(|read| match read {
            KitRead::Unread => None,
            KitRead::Failed(sentence) => Some(Err(sentence.clone())),
            KitRead::Read(state) => Some(Ok((kit_page(state.shown), state.confirms))),
        })
    });
    let confirms =
        Signal::derive(move || page.get().is_some_and(|page| page.is_ok_and(|(_, on)| on)));
    let shows_kit = move || kit.with(Option::is_some);
    let downloading = RwSignal::new(false);
    let download_localizer = Arc::clone(&localizer);
    let download = Callback::new(move |()| {
        problem.set(None);
        downloading.set(true);
        let localizer = Arc::clone(&download_localizer);
        spawn_local(async move {
            let url = format!("{}{HUB_RECOVERY_KIT_DOWNLOAD_PATH}", ws::origin());
            let answer = ws::post(&url, &()).await;
            if downloading.try_set(false).is_some() {
                // The page was left while the hub recorded the Download.
                return;
            }
            let (code, args, detail) = match answer {
                // The hub recorded the Download: only now is the file made.
                Some(Posted::Done(_)) => {
                    let holds_kit = kit.with_untracked(Option::is_some);
                    let ended = ended.is_some_and(|ended| ended.get_untracked());
                    if download_recorded(holds_kit, ended) == DownloadRecorded::Gone {
                        return;
                    }
                    let saved = kit.with_untracked(|read| {
                        read.as_ref()
                            .and_then(|read| file_of(&localizer, read))
                            .is_some_and(|(name, html)| save_file(&name, &html))
                    });
                    if !saved {
                        problem.set(Some(Sentence::new(
                            &text(&localizer, msg::UI_RECOVERY_KIT_DOWNLOAD_NOT_SAVED),
                            None,
                        )));
                    }
                    // Settings names this Download as the last view.
                    standing.reread(&localizer);
                    return;
                }
                Some(Posted::Refused(code, args, detail)) => (code, args, detail),
                None => {
                    problem.set(Some(unanswered(&localizer)));
                    return;
                }
            };
            match download_refusal(code) {
                KitRefusal::Reopen => {
                    kit.set(None);
                    problem.set(Some(refused_sentence(
                        &localizer,
                        code,
                        &args,
                        detail.as_deref(),
                    )));
                    focus_element(PAGE_HEADING_ID);
                }
                KitRefusal::Reread => {
                    kit.set(None);
                    standing.reread(&localizer);
                    focus_element(PAGE_HEADING_ID);
                }
                KitRefusal::Confirmed => {
                    kit.set(None);
                    standing.confirm();
                    focus_element(PAGE_HEADING_ID);
                }
                _ => problem.set(Some(refused_sentence(
                    &localizer,
                    code,
                    &args,
                    detail.as_deref(),
                ))),
            }
        });
    });
    let actions = SheetActions {
        download,
        downloading,
        problem,
    };
    let body_localizer = Arc::clone(&localizer);
    let body = move || {
        let localizer = &body_localizer;
        if let Some(read) = kit.get() {
            return sheet(localizer, &read, confirms, actions).into_any();
        }
        let (shown, confirms) = match page.get() {
            None => return ().into_any(),
            Some(Err(sentence)) => return read_failed(localizer, standing, sentence).into_any(),
            Some(Ok(page)) => page,
        };
        let confirm = confirms.then(|| confirm_link(localizer));
        match shown {
            KitPage::Confirmed => {
                view! { <p>{text(localizer, msg::ERROR_RECOVERY_KIT_CONFIRMED)}</p> }.into_any()
            }
            KitPage::CommandOnly(id) => view! {
                <h2>{text(localizer, id)}</h2>
                <p>{text(localizer, msg::UI_RECOVERY_KIT_COMMAND)}</p>
                <pre>
                    <code>
                        <bdi translate="no">{KIT_COMMAND}</bdi>
                    </code>
                </pre>
                {confirm}
            }
            .into_any(),
            KitPage::Asks => {
                let open = open.clone();
                let problem_localizer = Arc::clone(localizer);
                view! {
                    <p>{text(localizer, msg::UI_RECOVERY_KIT_INTRO)}</p>
                    {move || {
                        problem.get().map(|sentence| refusal_alert(&problem_localizer, sentence))
                    }}
                    <form
                        novalidate
                        on:submit=move |event| {
                            event.prevent_default();
                            open();
                        }
                    >
                        <StepUpField
                            id=OPEN_PASSWORD_ID
                            localizer=Arc::clone(localizer)
                            step_up=StepUp::Password
                            value=password
                            error=error
                            on_page=true
                        />
                        <p class=ACTIONS>
                            <Button
                                content=Content::Text(
                                    text(localizer, msg::UI_RECOVERY_KIT_OPEN).into(),
                                )
                                appearance=Appearance::Filled
                                tone=Tone::Primary
                                kind=Kind::Submit
                                busy=busy
                            />
                        </p>
                    </form>
                }
                .into_any()
            }
        }
    };
    view! {
        <div class=move || shows_kit().then_some(SHEET_CLASS)>
            <PageHeading>{text(&localizer, msg::UI_RECOVERY_KIT_HEADING)}</PageHeading>
            {body}
        </div>
    }
}

/// The note and the link that lead to the kit's confirmation, which the
/// sheet doesn't print.
fn confirm_link(localizer: &Arc<Localizer>) -> impl IntoView + use<> {
    view! {
        <div class="print:hidden">
            <p>
                <span>{text(localizer, msg::UI_RECOVERY_KIT_CONFIRM_NOTE)}</span>
                " "
                <span>{text(localizer, msg::UI_RECOVERY_KIT_CONFIRM_PASSWORD)}</span>
            </p>
            <p>
                {kit_link(localizer, CONFIRM_PATH, text(localizer, msg::UI_RECOVERY_KIT_CONFIRM))}
            </p>
        </div>
    }
}

/// One line of the kit: its term, and its value. A definition takes no
/// name (ARIA), so a reader finds it after its term.
fn fact(term: String, value: AnyView) -> impl IntoView {
    view! {
        <dt class="font-bold">{term}</dt>
        <dd class="ms-0 mb-2">{value}</dd>
    }
}

/// What the kit's sheet offers beside the kit, none of it printed: its
/// Download, busy while the hub records it, and what went wrong.
#[derive(Clone, Copy)]
struct SheetActions {
    download: Callback<()>,
    downloading: RwSignal<bool>,
    problem: RwSignal<Option<Sentence>>,
}

/// The day `kit` was made, in the viewer's offset, as `2026-11-18`.
fn made_on_text(kit: &RecoveryKitDto) -> String {
    kit.made_at
        .parse::<jiff::Timestamp>()
        .ok()
        .and_then(|at| made_on(&kit.made_at, snapshots::viewer_offset(at)))
        .unwrap_or_else(|| kit.made_at.clone())
}

/// The name of the seed's group at `place`, counted from 0, as "Group 1 of
/// 13".
fn group_name(localizer: &Localizer, place: usize) -> String {
    text_with(
        localizer,
        msg::UI_RECOVERY_KIT_GROUP,
        &[
            (
                "number",
                MsgArg::Count(u64::try_from(place).unwrap_or(0) + 1),
            ),
            (
                "groups",
                MsgArg::Count(u64::try_from(GROUPS).unwrap_or(u64::MAX)),
            ),
        ],
    )
}

/// The Download of `kit` in the page's language: its file's name and its
/// HTML; none for a seed the page wouldn't show.
fn file_of(localizer: &Localizer, kit: &RecoveryKitDto) -> Option<(String, String)> {
    let made_on = made_on_text(kit);
    let fingerprints = [
        (msg::UI_RECOVERY_KIT_RECOVERY_KEY, kit.recovery_key.clone()),
        (msg::UI_RECOVERY_KIT_HUB_KEY, kit.hub_key.clone()),
    ]
    .map(|(term, value)| (text(localizer, term), value));
    let facts = [
        (msg::UI_RECOVERY_KIT_ADDRESS, ws::origin()),
        (msg::UI_RECOVERY_KIT_MADE_ON, made_on.clone()),
        (msg::UI_RECOVERY_KIT_NUMBER, kit.recovery_number.to_string()),
    ]
    .map(|(term, value)| (text(localizer, term), value));
    let group_names: Vec<String> = (0..kit.seed.len())
        .map(|place| group_name(localizer, place))
        .collect();
    let steps = [
        msg::UI_RECOVERY_KIT_STEP_RECOVER,
        msg::UI_RECOVERY_KIT_STEP_COMPARE,
        msg::UI_RECOVERY_KIT_STEP_NEW_KIT,
    ]
    .map(|step| text(localizer, step));
    let html = kit_file(&KitFile {
        lang: &localizer.language().to_string(),
        dir: localizer.direction().as_str(),
        title: &text(localizer, msg::UI_RECOVERY_KIT_TITLE),
        heading: &text(localizer, msg::UI_RECOVERY_KIT_HEADING),
        warning: &text(localizer, msg::UI_RECOVERY_KIT_WARNING),
        seed_heading: &text(localizer, msg::UI_RECOVERY_KIT_SEED),
        groups: &kit.seed,
        group_names: &group_names,
        qr_label: &text(localizer, msg::UI_RECOVERY_KIT_QR),
        fingerprints: &fingerprints,
        facts: &facts,
        steps_heading: &text(localizer, msg::UI_RECOVERY_KIT_STEPS),
        steps: &steps,
    })?;
    Some((file_name(&made_on), html))
}

/// Saves `html` as the file `name` from memory, and keeps nothing of it:
/// the object URL is revoked and the anchor removed in the task that
/// clicked it, and the Blob goes with them. Whether the browser was asked
/// to save it.
fn save_file(name: &str, html: &str) -> bool {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return false;
    };
    let options = web_sys::BlobPropertyBag::new();
    options.set_type("text/html;charset=utf-8");
    let parts = js_sys::Array::of1(&JsValue::from_str(html));
    let Ok(blob) = web_sys::Blob::new_with_str_sequence_and_options(&parts, &options) else {
        return false;
    };
    let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) else {
        return false;
    };
    let anchor = document
        .create_element("a")
        .ok()
        .and_then(|element| element.dyn_into::<web_sys::HtmlAnchorElement>().ok());
    let saved = anchor.is_some_and(|anchor| {
        anchor.set_href(&url);
        anchor.set_download(name);
        let added = document
            .body()
            .is_some_and(|body| body.append_child(&anchor).is_ok());
        if added {
            anchor.click();
        }
        anchor.remove();
        added
    });
    let _ = web_sys::Url::revoke_object_url(&url);
    saved
}

/// The kit's sheet: where a copy leaks, the seed a group at a time and as
/// a QR code, the fingerprints, the hub's address, the day it was made,
/// the recovery number and the three steps; then, not printed, its
/// Download and the way to its confirmation when the page `confirms`.
fn sheet(
    localizer: &Arc<Localizer>,
    kit: &RecoveryKitDto,
    confirms: Signal<bool>,
    actions: SheetActions,
) -> impl IntoView + use<> {
    let groups = seed_groups(&kit.seed).unwrap_or_default();
    let last = groups.len().saturating_sub(1);
    let qr = Qr::of_seed(groups).map(|qr| qr.svg(&text(localizer, msg::UI_RECOVERY_KIT_QR)));
    let seed = groups
        .iter()
        .enumerate()
        .map(|(place, group)| {
            let name = group_name(localizer, place);
            view! {
                <li class="inline-flex">
                    <Fingerprint value=group.clone() name=name />
                    {(place < last).then(|| view! { <span aria-hidden="true">"-"</span> })}
                </li>
            }
        })
        .collect_view();
    let made_on = made_on_text(kit);
    let data = |value: String| view! { <bdi translate="no">{value}</bdi> }.into_any();
    let recovery_key = text(localizer, msg::UI_RECOVERY_KIT_RECOVERY_KEY);
    let hub_key = text(localizer, msg::UI_RECOVERY_KIT_HUB_KEY);
    let confirm_localizer = Arc::clone(localizer);
    let problem_localizer = Arc::clone(localizer);
    let SheetActions {
        download,
        downloading,
        problem,
    } = actions;
    view! {
        <p class="font-bold">{text(localizer, msg::UI_RECOVERY_KIT_WARNING)}</p>
        <h2 id=SEED_HEADING_ID>{text(localizer, msg::UI_RECOVERY_KIT_SEED)}</h2>
        <ol
            role="list"
            aria-labelledby=SEED_HEADING_ID
            class="flex flex-wrap list-none ps-0 text-lg"
        >
            {seed}
        </ol>
        {qr.map(|svg| view! { <figure class="my-4" inner_html=svg></figure> })}
        <dl>
            {fact(
                recovery_key.clone(),
                view! { <Fingerprint value=kit.recovery_key.clone() name=recovery_key /> }
                    .into_any(),
            )}
            {fact(
                hub_key.clone(),
                view! { <Fingerprint value=kit.hub_key.clone() name=hub_key /> }.into_any(),
            )} {fact(text(localizer, msg::UI_RECOVERY_KIT_ADDRESS), data(ws::origin()))}
            {fact(text(localizer, msg::UI_RECOVERY_KIT_MADE_ON), data(made_on))}
            {fact(
                text(localizer, msg::UI_RECOVERY_KIT_NUMBER),
                data(kit.recovery_number.to_string()),
            )}
        </dl>
        <h2 id=STEPS_HEADING_ID>{text(localizer, msg::UI_RECOVERY_KIT_STEPS)}</h2>
        <ol aria-labelledby=STEPS_HEADING_ID class="list-decimal ps-6">
            <li>{text(localizer, msg::UI_RECOVERY_KIT_STEP_RECOVER)}</li>
            <li>{text(localizer, msg::UI_RECOVERY_KIT_STEP_COMPARE)}</li>
            <li>{text(localizer, msg::UI_RECOVERY_KIT_STEP_NEW_KIT)}</li>
        </ol>
        <div class="print:hidden">
            {move || { problem.get().map(|sentence| refusal_alert(&problem_localizer, sentence)) }}
            <p class=ACTIONS>
                <Button
                    content=Content::Text(text(localizer, msg::UI_RECOVERY_KIT_DOWNLOAD).into())
                    on_press=download
                    busy=downloading
                />
            </p>
        </div>
        {move || confirms.get().then(|| confirm_link(&confirm_localizer))}
    }
}

/// The kit's confirmation on a hub; on a daemon that isn't one, what any
/// path nothing serves shows; nothing until the page knows which.
#[component]
pub(crate) fn ConfirmRoute(localizer: Arc<Localizer>) -> impl IntoView {
    let hub = hub_known();
    move || match hub() {
        None => ().into_any(),
        Some(false) => view! { <NotFound localizer=Arc::clone(&localizer) /> }.into_any(),
        Some(true) => view! { <ConfirmPageShown localizer=Arc::clone(&localizer) /> }.into_any(),
    }
}

/// The kit's confirmation: the group of the seed the hub asks for, by its
/// number, and the admin password again.
#[component]
fn ConfirmPageShown(localizer: Arc<Localizer>) -> impl IntoView {
    let standing = standing();
    let group = RwSignal::new(None::<KitGroupDto>);
    let typed = RwSignal::new(String::new());
    let group_error = RwSignal::new(None::<String>);
    let password = RwSignal::new(String::new());
    let password_error = RwSignal::new(None::<String>);
    let problem = RwSignal::new(None::<Sentence>);
    let done = RwSignal::new(false);
    let busy = RwSignal::new(false);
    say_refusals(problem);
    let page = Memo::new(move |_| {
        standing.read.with(|read| match read {
            KitRead::Unread => None,
            KitRead::Failed(sentence) => Some(Err(sentence.clone())),
            KitRead::Read(state) => Some(Ok(confirm_page(state))),
        })
    });
    let ask_localizer = Arc::clone(&localizer);
    let ask_group = move || {
        let localizer = Arc::clone(&ask_localizer);
        spawn_local(async move {
            let url = format!("{}{HUB_RECOVERY_KIT_GROUP_PATH}", ws::origin());
            match ws::post(&url, &()).await {
                Some(Posted::Done(answer)) => match serde_json::from_str::<KitGroupDto>(&answer) {
                    Ok(asked) => {
                        group.try_set(Some(asked));
                    }
                    Err(_) => {
                        problem.try_set(Some(unanswered(&localizer)));
                    }
                },
                Some(Posted::Refused(code, args, detail)) => match confirm_refusal(code) {
                    KitRefusal::Reread => standing.reread(&localizer),
                    KitRefusal::Confirmed => standing.confirm(),
                    _ => {
                        problem.try_set(Some(refused_sentence(
                            &localizer,
                            code,
                            &args,
                            detail.as_deref(),
                        )));
                    }
                },
                None => {
                    problem.try_set(Some(unanswered(&localizer)));
                }
            }
        });
    };
    {
        let ask_group = ask_group.clone();
        let asked = StoredValue::new(false);
        Effect::new(move |_| {
            let asks = standing
                .read
                .with(|read| asks_group(read.state(), asked.get_value()));
            if asks {
                asked.set_value(true);
                ask_group();
            }
        });
    }
    let confirm_localizer = Arc::clone(&localizer);
    let confirm = move || {
        if busy.get_untracked() {
            return;
        }
        problem.set(None);
        let ask = ConfirmRecoveryKitDto {
            confirmation: password.get_untracked(),
            group: typed.get_untracked(),
        };
        password.set(String::new());
        busy.set(true);
        let localizer = Arc::clone(&confirm_localizer);
        let ask_group = ask_group.clone();
        spawn_local(async move {
            let url = format!("{}{HUB_RECOVERY_KIT_CONFIRMATION_PATH}", ws::origin());
            let answer = ws::post(&url, &ask).await;
            if busy.try_set(false).is_some() {
                return;
            }
            let refusal = match answer {
                Some(Posted::Done(_)) => {
                    show_answer(group_error, None).await;
                    show_answer(password_error, None).await;
                    let words = text(&localizer, msg::UI_RECOVERY_KIT_CONFIRMED);
                    reply(Politeness::Polite, &words);
                    done.set(true);
                    standing.confirm();
                    focus_element(PAGE_HEADING_ID);
                    return;
                }
                Some(Posted::Refused(code, args, detail)) => (code, args, detail),
                None => {
                    problem.set(Some(unanswered(&localizer)));
                    return;
                }
            };
            let (code, args, detail) = refusal;
            let refusal = confirm_refusal(code);
            let errors = field_errors(refusal);
            let fields = [
                (GROUP_ID, group_error, errors.group),
                (CONFIRM_PASSWORD_ID, password_error, errors.password),
            ];
            // The field left clear first, so the one refused is said last.
            for (_, error, says) in fields {
                if says.is_none() {
                    show_answer(error, None).await;
                }
            }
            for (field, error, says) in fields {
                if let Some(id) = says {
                    let words = text(&localizer, id);
                    show_answer(error, Some(words.clone())).await;
                    point_at_refusal(field, &words);
                    return;
                }
            }
            match refusal {
                KitRefusal::NewGroup => {
                    typed.set(String::new());
                    problem.set(Some(refused_sentence(
                        &localizer,
                        code,
                        &args,
                        detail.as_deref(),
                    )));
                    ask_group();
                }
                KitRefusal::Reread => standing.reread(&localizer),
                KitRefusal::Confirmed => standing.confirm(),
                _ => problem.set(Some(refused_sentence(
                    &localizer,
                    code,
                    &args,
                    detail.as_deref(),
                ))),
            }
        });
    };
    let asked = Memo::new(move |_| group.get().map(|asked| (asked.group, asked.groups)));
    let body_localizer = Arc::clone(&localizer);
    let body = move || {
        let localizer = &body_localizer;
        if done.get() {
            let words = text(localizer, msg::UI_RECOVERY_KIT_CONFIRMED);
            let detail = text(localizer, msg::UI_RECOVERY_KIT_CONFIRMED_DETAIL);
            return view! {
                <Alert localizer=Arc::clone(localizer) tone=AlertTone::Success>
                    <p class="font-bold">{words}</p>
                    <p>{detail}</p>
                </Alert>
            }
            .into_any();
        }
        let problem_localizer = Arc::clone(localizer);
        let problem = move || {
            problem
                .get()
                .map(|sentence| refusal_alert(&problem_localizer, sentence))
        };
        let shown = match page.get() {
            None => return ().into_any(),
            Some(Err(sentence)) => return read_failed(localizer, standing, sentence).into_any(),
            Some(Ok(shown)) => shown,
        };
        match shown {
            ConfirmPage::Confirmed => {
                view! { <p>{text(localizer, msg::ERROR_RECOVERY_KIT_CONFIRMED)}</p> }.into_any()
            }
            ConfirmPage::CommandOnly => {
                view! { <p>{text(localizer, msg::ERROR_KIT_COMMAND_ONLY)}</p> }.into_any()
            }
            ConfirmPage::Form => {
                let Some((number, groups)) = asked.get() else {
                    return view! { {problem} }.into_any();
                };
                let label = text_with(
                    localizer,
                    msg::UI_RECOVERY_KIT_GROUP,
                    &[
                        ("number", MsgArg::Count(u64::from(number))),
                        ("groups", MsgArg::Count(u64::from(groups))),
                    ],
                );
                let hint = text_with(
                    localizer,
                    msg::UI_RECOVERY_KIT_GROUP_HINT,
                    &[("number", MsgArg::Count(u64::from(number)))],
                );
                let confirm = confirm.clone();
                view! {
                    <p>{text(localizer, msg::UI_RECOVERY_KIT_CONFIRM_INTRO)}</p>
                    {problem}
                    <form
                        novalidate
                        on:submit=move |event| {
                            event.prevent_default();
                            confirm();
                        }
                    >
                        <TextField
                            id=GROUP_ID
                            localizer=Arc::clone(localizer)
                            label=label
                            description=hint
                            error=group_error
                            value=typed
                            kind=FieldKind::Code
                        />
                        <StepUpField
                            id=CONFIRM_PASSWORD_ID
                            localizer=Arc::clone(localizer)
                            step_up=StepUp::Password
                            value=password
                            error=password_error
                            on_page=true
                        />
                        <p class=ACTIONS>
                            <Button
                                content=Content::Text(
                                    text(localizer, msg::UI_RECOVERY_KIT_CONFIRM).into(),
                                )
                                appearance=Appearance::Filled
                                tone=Tone::Primary
                                kind=Kind::Submit
                                busy=busy
                            />
                        </p>
                    </form>
                }
                .into_any()
            }
        }
    };
    view! {
        <PageHeading>{text(&localizer, msg::UI_RECOVERY_KIT_CONFIRM)}</PageHeading>
        {body}
    }
}

//! The hub's dashboard, its start page `/` (technical design §4.3, §4.4;
//! #569, #1440; §16, decisions 173 and 175): the start page's notices, then
//! a sentence that counts the machines and links to those that need
//! attention, then a machine card for each, the hub's own first, with its
//! Back up menu, then each approved machine in the order it was approved.
//! Each card links to its machine's page (`machine_page.rs`). While no
//! machine but the hub is approved, a link "Add a machine" leads to the
//! Machines tab of Settings, where pairing starts (decision 193). Its old
//! address, `/dashboard`, leads there. What it shows while paused, counts,
//! says, reads again for, how its times and progress read and what each
//! card tells is `dashboard.rs`'s, decided on the host; this is the DOM
//! glue, which the `@ui` scenarios of `features/ui/hub_dashboard.feature`
//! run.
//!
//! The machines are read when the page opens, again each time the events
//! stream opens, the first time and after a reconnect, when an event of the
//! hub's says a machine was approved, came online or went offline, reported
//! an operation, its plans or its progress, and when the hub's verdict on
//! whether a machine is covered can next change (decision 198). The hub's
//! own machine is read from the hub itself: who it is (`/api/v1/machine`),
//! its operations as the operations page follows them, and its plans'
//! status (`/api/v1/status`), read again as its operations change and when
//! its verdict can next change. A pause holds what the page shows, not the
//! reads.

use std::sync::Arc;
use std::time::Duration;

use api::{
    HUB_DASHBOARD_PATH, HubMachineDto, HubMachinesDto, IanaZone, MachineDto, MachineVersionDto,
    MsgArg, StatusDto,
};
use gloo_timers::callback::Timeout;
use l10n::{Localizer, MessageId, msg};
use lepticons_data::LucideGlyph;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::NavigateOptions;
use leptos_router::components::Redirect;

use crate::announcer::Politeness;
use crate::backend::{OperationsState, Rereads};
use crate::components::button::{Appearance, Content};
use crate::components::card::{CARD_ITEM, CARDS};
use crate::components::link::rules::{Destination, LinkPlacement, Matching};
use crate::components::skeleton::rules::Awaited;
use crate::components::status_badge::rules::BadgeState;
use crate::components::time_text::age_text;
use crate::components::{
    Alert, Button, CardFact, DisclosureMenu, FactValue, Link, MachineCard, PauseUpdates, State,
    TitleLevel, first_load, paced, say_when_shown, sentence_view,
};
use crate::dashboard::back_up::{Standing, Start, lines_of};
use crate::dashboard::news::{Change, News, told};
use crate::dashboard::{
    CardFacts, CardStatus, Fleet, NextRun, Own, OwnDue, OwnStory, Review, Telling, Timer,
    attention_link, attention_words, card_facts, connection_line, instant, last_good_told,
    machines_review, next_run, own_machine, plan_count_words, progress_reading, progress_words,
    reads_again, status_review, summary, version_words,
};
use crate::live::{reply, say};
use crate::operations_page::{StartBackup, badge_of};
use crate::pause;
use crate::repositories::Sentence;
use crate::routes::{NotFound, PageHeading, refused_sentence, text_with};
use crate::session::Told;
use crate::settings::agents::hub_known;
use crate::settings_tabs::Section;
use crate::start_page::notices;
use crate::text;
use crate::visit::Visit;
use crate::wording::Words;
use crate::ws::{self, Phase, Posted};

/// The banner beside the pause button while the page is paused.
const PAUSED_ID: &str = "dashboard-paused";
/// How long one read of the machines may take before it counts as
/// unanswered.
const READ_PATIENCE: Duration = Duration::from_secs(5);
/// How long the page waits before it asks again after a read that went
/// unanswered while none had answered: the "few seconds" it says.
const ASK_AGAIN: Duration = Duration::from_secs(3);
/// How long the hub may take to answer a Back up menu's start before the
/// card says the hub didn't confirm it (#1690, #1954). The hub answers once
/// the operation log holds the backup queued, a write that may wait up to
/// the store's 5-second busy timeout behind another, so it has longer than
/// a read.
const START_PATIENCE: Duration = Duration::from_secs(15);
/// How often the cards read the time again, so that their ages and a
/// planned run falling due read on while nothing else changes.
const TICK: Duration = Duration::from_secs(60);

/// The route `/dashboard`, the dashboard's old address: on a daemon serving
/// as a hub, it leads to the start page, which is the dashboard, in place of
/// itself in the browser's history; on one that isn't, what any path nothing
/// serves shows; nothing until the page knows which (§16, decision 173).
#[component]
pub(crate) fn DashboardRoute(localizer: Arc<Localizer>) -> impl IntoView {
    let hub = hub_known();
    move || match hub() {
        None => ().into_any(),
        Some(true) => {
            let options = NavigateOptions {
                replace: true,
                ..NavigateOptions::default()
            };
            view! { <Redirect path="/" options=options /> }.into_any()
        }
        Some(false) => view! { <NotFound localizer=Arc::clone(&localizer) /> }.into_any(),
    }
}

/// Lands one read's answer in `fleet`, or its lack of one: an answer
/// replaces the machines shown, and no answer keeps them, or says the hub
/// didn't answer while none has. Whether the page still waits for its
/// first answer.
fn land(fleet: Fleet, read: Option<HubMachinesDto>) -> bool {
    if let Some(read) = read {
        let _ = fleet.machines.try_set(read.machines);
        let _ = fleet.state.try_set(State::Ready);
        return false;
    }
    let waiting = matches!(
        fleet.state.try_get_untracked(),
        Some(State::Loading | State::Unreachable)
    );
    if waiting {
        let _ = fleet.state.try_set(State::Unreachable);
    }
    waiting
}

/// Reads the machines into `fleet`, paced by `reads` (`ws::reread_hub`),
/// and again when an answer's verdicts can next change (decision 198).
fn read(fleet: Fleet, reads: Reads, visit: &Visit) {
    let again = visit.clone();
    ws::reread_hub(
        format!("{}{HUB_DASHBOARD_PATH}", ws::origin()),
        reads.rereads,
        visit,
        (READ_PATIENCE, ASK_AGAIN),
        move |answer: Option<HubMachinesDto>| {
            reads.landed(answer.as_ref().map(machines_review), &again, move |visit| {
                read(fleet, reads, visit);
            });
            land(fleet, answer)
        },
    );
}

/// The app's one fleet on a hub, which the dashboard, each machine's page
/// and the header's Machines link (#1894) all show, so the count in the
/// header is the dashboard's. `main.rs` provides it and follows it on a hub
/// while the pages show (`FollowFleet`); a page drawn without it follows a
/// fleet of its own.
pub(crate) fn shared_fleet(localizer: &Arc<Localizer>) -> Fleet {
    use_context::<Fleet>().unwrap_or_else(|| {
        let fleet = Fleet::new();
        follow(fleet, localizer);
        fleet
    })
}

/// Follows `fleet` for as long as it is drawn: on a hub, while the pages
/// show (`main.rs`). It draws nothing. Once it stops (signing out, or the
/// daemon no longer a hub) the fleet forgets what it read, so the next
/// session shows "Loading…" rather than this one's machines as current.
#[component]
pub(crate) fn FollowFleet(fleet: Fleet, localizer: Arc<Localizer>) -> impl IntoView {
    on_cleanup(move || fleet.reset());
    follow(fleet, &localizer);
}

/// How one kind of read is paced (`ws::reread_hub`), whether it owes a
/// review (`Review`), and its one review timer, which reads again when an
/// answer's verdicts can next change (decision 198): replaced, so
/// canceled, as each answer lands, and stopped with the page that made
/// it, as on signing out. A pause holds what the page shows, not its
/// reads.
#[derive(Clone, Copy)]
struct Reads {
    rereads: StoredValue<Rereads>,
    review: StoredValue<Review>,
    timer: StoredValue<Option<Timeout>, LocalStorage>,
}

impl Reads {
    fn new() -> Self {
        let timer = StoredValue::new_local(None);
        on_cleanup(move || {
            let _ = timer.try_set_value(None);
        });
        Self {
            rereads: StoredValue::new(Rereads::default()),
            review: StoredValue::new(Review::default()),
            timer,
        }
    }

    /// Sets the timer as a read landing asks (`Review::landed`): `answer`
    /// the wait its answer asks for, `None` with no answer. When it fires,
    /// it reads again through `again`, as long as the `visit` lasts.
    fn landed(
        self,
        answer: Option<Option<Duration>>,
        visit: &Visit,
        again: impl FnOnce(&Visit) + 'static,
    ) {
        let gave_up = self.rereads.try_with_value(Rereads::gives_up) == Some(true);
        let Some(timer) = self
            .review
            .try_update_value(|review| review.landed(answer, gave_up, ASK_AGAIN))
        else {
            return;
        };
        let millis = match timer {
            Timer::Keep => return,
            Timer::Stop => None,
            Timer::Set(millis) => Some(millis),
        };
        let (review, visit) = (self.review, visit.clone());
        let timeout = millis.map(|millis| {
            Timeout::new(millis, move || {
                let _ = review.try_update_value(Review::fired);
                again(&visit);
            })
        });
        let _ = self.timer.try_set_value(timeout);
    }
}

/// Reads the machines into `fleet` now, when the events stream opens and
/// when an event asks for it, and the hub's own machine, as long as the
/// page shows; the time the cards are read at, every minute.
fn follow(fleet: Fleet, localizer: &Arc<Localizer>) {
    let reads = Reads::new();
    let (visit, departure) = Visit::begin();
    on_cleanup(move || drop(departure));
    fleet.now.set(ws::now_ms());
    read(fleet, reads, &visit);
    let (opening, hearing) = (visit.clone(), visit.clone());
    ws::listen(
        &ws::origin(),
        &visit,
        move || read(fleet, reads, &opening),
        move |event| {
            if reads_again(&event) {
                read(fleet, reads, &hearing);
            }
        },
    );
    follow_own(fleet, localizer, &visit);
    let ticking = visit.clone();
    spawn_local(async move {
        let _ = ticking
            .during(async move {
                loop {
                    gloo_timers::future::sleep(TICK).await;
                    if fleet.now.try_set(ws::now_ms()).is_some() {
                        break;
                    }
                }
            })
            .await;
    });
}

/// Reads the hub's own machine into `fleet` (decision 175): who it is,
/// once, asked again after each read unanswered past its patience, which
/// `fleet` notes (#1692); its operations, as the operations page follows
/// them; and its plans' status, read again each time an operation comes,
/// goes or changes its status, when its verdict can next change (decision
/// 198), and once its card's next run falls past due with no read since
/// (#1689). Its card shows once both who it is and its status are read, so
/// it never shows without its verdict.
fn follow_own(fleet: Fleet, localizer: &Arc<Localizer>, visit: &Visit) {
    let base = ws::origin();
    let identity = RwSignal::<Option<MachineDto>>::new(None);
    let status = RwSignal::<Option<StatusDto>>::new(None);
    let operations = RwSignal::new(OperationsState::default());
    // The history's read refused or unanswered leaves the card without
    // operations; the dashboard's own read says the hub didn't answer.
    let phase = RwSignal::new(Phase::Loading);
    let refused = RwSignal::<Option<Sentence>>::new(None);
    let say = Arc::clone(localizer);
    ws::watch(
        &base,
        operations,
        phase,
        refused,
        move |code, args, detail| refused_sentence(&say, code, args, detail),
        visit,
    );
    let url = format!("{base}/api/v1/machine");
    let asking = visit.clone();
    spawn_local(async move {
        let _ = asking
            .during(async move {
                loop {
                    if let Some(read) = ws::poll::<MachineDto>(&url, READ_PATIENCE).await {
                        let _ = identity.try_set(Some(read));
                        break;
                    }
                    fleet.own_unanswered(false);
                    gloo_timers::future::sleep(ASK_AGAIN).await;
                }
            })
            .await;
    });
    // Each operation and its status: the first, and each change of either,
    // reads the plans' status again. The effect reads `operations` itself,
    // so each change wakes it: a memo tracked and never read is never
    // computed, so it never hears a change.
    let story = StoredValue::new(OwnStory::default());
    let reads = Reads::new();
    let reading = visit.clone();
    Effect::new(move |_| {
        let moved = operations
            .with(|operations| story.try_update_value(|story| story.moves_on(operations)));
        if moved == Some(true) {
            read_status(fleet, (status, identity), reads, &reading);
        }
    });
    // Each read of the status that answers, when it did on the page's
    // clock: a next run that fell due before it needs no read of its own.
    let due = StoredValue::new(OwnDue::default());
    Effect::new(move |_| {
        if status.with(Option::is_some) {
            let _ = due.try_update_value(|due| due.answered(ws::now_ms()));
        }
    });
    // At each minute's tick, the card's next run found past due with no
    // read answered since reads the status again, a few tries for each: a
    // plan's next run can move on with no operation, as when a scheduled
    // run is skipped (#1689). Only the tick wakes it, not the machine's
    // changes, so a read landing never sends another. A read that fails
    // keeps the status the card shows.
    let rereading = visit.clone();
    Effect::new(move |_| {
        let now = fleet.now.get();
        let next = fleet
            .own
            .with_untracked(|own| own.card().map(|machine| next_run(machine, now)));
        let falls =
            next.is_some_and(|next| due.try_update_value(|due| due.falls(&next)) == Some(true));
        if falls {
            read_status(fleet, (status, identity), reads, &rereading);
        }
    });
    // The hub's own build, as the footer shows it, once the session told it
    // (decision 90; #1707).
    let told = use_context::<RwSignal<Option<Told>>>();
    Effect::new(move |_| {
        let Some(identity) = identity.get() else {
            return;
        };
        let build = told
            .and_then(|told| told.get())
            .map(|told| told.build.display());
        let own =
            status.with(|status| {
                let status = status.as_ref()?;
                Some(operations.with(|operations| {
                    own_machine(&identity, status, operations, build.as_deref())
                }))
            });
        if let Some(own) = own {
            fleet.own.set(Own::Read(own.map(Box::new)));
        }
    });
}

/// Reads the hub's own status into `status`, paced as `reads` says, and
/// again when its verdict can next change (decision 198). While none has
/// answered, a read unanswered past its patience is noted in `fleet`, as
/// the hub's own card can't show without it, as which read went
/// unanswered: its status once its `identity` is known.
fn read_status(
    fleet: Fleet,
    (status, identity): (RwSignal<Option<StatusDto>>, RwSignal<Option<MachineDto>>),
    reads: Reads,
    visit: &Visit,
) {
    let again = visit.clone();
    ws::reread_hub(
        format!("{}/api/v1/status", ws::origin()),
        reads.rereads,
        visit,
        (READ_PATIENCE, ASK_AGAIN),
        move |answer: Option<StatusDto>| {
            reads.landed(answer.as_ref().map(status_review), &again, move |visit| {
                read_status(fleet, (status, identity), reads, visit);
            });
            if let Some(answer) = answer {
                let _ = status.try_set(Some(answer));
                return false;
            }
            let waiting = status.try_with_untracked(Option::is_none).unwrap_or(false);
            if waiting {
                fleet.own_unanswered(identity.try_with_untracked(Option::is_some) == Some(true));
            }
            waiting
        },
    );
}

/// The pause button of a page that shows `fleet`, and its banner while
/// paused (A3; §16, decision 65). The resume runs `resumed` once the page
/// shows its live machines again and before the announcer resumes, so what
/// it tells waits for the resume's sentence and follows it.
pub(crate) fn pause_control(
    localizer: &Arc<Localizer>,
    fleet: Fleet,
    resumed: Callback<()>,
) -> impl IntoView + use<> {
    // The fleet outlives the page, the header counting it, so the pause
    // ends with the page that took it (decision 65).
    on_cleanup(move || fleet.release());
    let (pause_label, paused_said) = (
        text(localizer, msg::UI_LIVE_PAUSE),
        text(localizer, msg::UI_LIVE_PAUSED),
    );
    let banner_localizer = Arc::clone(localizer);
    let resume_localizer = Arc::clone(localizer);
    let on_resume = Callback::new(move |()| {
        let words = fleet.resume();
        resumed.run(());
        text_with(&resume_localizer, words.id, &words.args)
    });
    view! {
        <PauseUpdates
            label=pause_label
            paused_said=paused_said
            paused=Signal::derive(move || fleet.paused())
            banner=Signal::derive(move || {
                let words = pause::banner(fleet.pending());
                text_with(&banner_localizer, words.id, &words.args)
            })
            banner_id=PAUSED_ID
            on_pause=Callback::new(move |()| fleet.pause())
            on_resume=on_resume
        />
    }
}

/// Tells the screen reader what changed of the machines `fleet` shows, or
/// of the one machine `only` names, as `news` decides (#1729, #1881;
/// decision 202): once the reads settle, on the page's own clock, which
/// [`ws::now_ms`] reads as `TimeText` does, through one timer; nothing
/// while paused. Returns what the page's resume runs (`pause_control`),
/// which tells at once what changed since the page last told. Called once,
/// where the page is built; it stops with the page.
pub(crate) fn tell_news(
    localizer: &Arc<Localizer>,
    fleet: Fleet,
    only: Option<Memo<String>>,
) -> Callback<()> {
    let news = StoredValue::new(News::default());
    let timer = StoredValue::new_local(None::<Timeout>);
    on_cleanup(move || {
        let _ = timer.try_set_value(None);
    });
    let shown = fleet.shown();
    let now = fleet.shown_now();
    let localizer = Arc::clone(localizer);
    let tell = move |changes: Option<Vec<Change>>, resumed: bool| {
        let at = now.get_untracked();
        let Some(told) = told(&changes.unwrap_or_default(), resumed, |raw| {
            age_text(&localizer, raw, at)
        }) else {
            return;
        };
        let said = told
            .sentences
            .iter()
            .map(|words| text_with(&localizer, words.id, &words.args))
            .collect::<Vec<_>>()
            .join(" ");
        say(told.politeness, &said);
    };
    let (flushed, resumed) = (tell.clone(), tell);
    let flush = move || {
        let paused = fleet.paused();
        flushed(
            news.try_update_value(|news| news.flush(ws::now_ms(), paused)),
            false,
        );
    };
    Effect::new(move |_| {
        let paused = fleet.paused();
        let only = only.map(|only| only.get());
        let due = shown
            .with(|machines| {
                news.try_update_value(|news| {
                    news.heard(machines, only.as_deref(), paused, ws::now_ms())
                })
            })
            .flatten();
        let Some(due) = due else {
            return;
        };
        let wait = u32::try_from(due.saturating_sub(ws::now_ms()).max(0)).unwrap_or(u32::MAX);
        let flush = flush.clone();
        let _ = timer.try_set_value(Some(Timeout::new(wait, flush)));
    });
    Callback::new(move |()| {
        let _ = timer.try_set_value(None);
        let only = only.map(|only| only.get_untracked());
        let changes = shown.with_untracked(|machines| {
            news.try_update_value(|news| news.resume(machines, only.as_deref(), ws::now_ms()))
        });
        resumed(changes, true);
    })
}

/// One machine that needs attention, as the sentence's link names it: its
/// ID, its hostname and why.
type Needing = (String, String, crate::dashboard::Attention);

/// The dashboard itself, a hub's start page: its heading with Pause live
/// updates in its row, the start page's notices, then the sentence and the
/// machines' cards; what the page shows is said only while no machine is
/// approved (#1883).
#[component]
pub(crate) fn Dashboard(localizer: Arc<Localizer>) -> impl IntoView {
    let fleet = shared_fleet(&localizer);
    let viewer = l10n::viewer_zone();
    let loading = text(&localizer, msg::UI_DASHBOARD_LOADING);
    let unreachable = text(&localizer, msg::UI_DASHBOARD_UNREACHABLE);
    let none = text(&localizer, msg::UI_DASHBOARD_NONE);
    let own_unread = fleet.own_unread();
    let shown = fleet.shown();
    let now = fleet.shown_now();
    let own = fleet.own_id();
    // How many machines show, and those that need attention: the
    // sentence's words follow these, and each link follows its own machine.
    let counted = Memo::new(move |_| {
        let now = now.get();
        shown.with(|machines| {
            let needing = machines
                .iter()
                .filter_map(|machine| {
                    card_facts(machine, now).attention.map(|attention| {
                        (
                            machine.machine_id.clone(),
                            machine.hostname.clone(),
                            attention,
                        )
                    })
                })
                .collect::<Vec<Needing>>();
            (machines.len(), needing)
        })
    });
    let none_approved = Memo::new(move |_| {
        let own = own.get();
        shown.with(|machines| {
            machines
                .iter()
                .all(|machine| Some(&machine.machine_id) == own.as_ref())
        })
    });
    let (state, pace) = paced(
        move || fleet.shown_state().get(),
        |state| *state == State::Loading,
    );
    // The two sentences that stand in for what the hub didn't answer show
    // with no change of focus, so each is said once as it appears (4.1.3).
    say_when_shown(
        Signal::derive(move || state.get() == State::Unreachable),
        unreachable.clone(),
    );
    say_own_unread(&localizer, own_unread, move || state.get() == State::Ready);
    let heading = text(&localizer, msg::UI_DASHBOARD_HEADING);
    let intro = text(&localizer, msg::UI_DASHBOARD_INTRO);
    let notices = notices(&localizer);
    let resumed = tell_news(&localizer, fleet, None);
    let pause = pause_control(&localizer, fleet, resumed);
    // The answer first (DESIGN.md's Overview; #1883): the sentence right
    // after the notices. Pause stands in the heading's row, at its end, so
    // nothing live above it moves it; a narrow page wraps it under the
    // heading, still above every live part.
    let ready = Memo::new(move |_| state.get() == State::Ready);
    let summary_localizer = Arc::clone(&localizer);
    let own_localizer = Arc::clone(&localizer);
    view! {
        <div class=HEADING_ROW>
            <PageHeading>{heading}</PageHeading>
            {pause}
        </div>
        {notices}
        {move || {
            ready
                .get()
                .then(|| {
                    let own_localizer = Arc::clone(&own_localizer);
                    view! {
                        {summary_view(&summary_localizer, shown, counted, own_unread, now)}
                        {move || {
                            own_unread
                                .get()
                                .map(|id| view! { <p class=MEASURE>{text(&own_localizer, id)}</p> })
                        }}
                    }
                })
        }}
        {move || match state.get() {
            State::Loading => first_load(loading.clone(), Awaited::cards(2), pace).into_any(),
            State::Unreachable => view! { <p class=MEASURE>{unreachable.clone()}</p> }.into_any(),
            State::Ready => {
                let card_localizer = Arc::clone(&localizer);
                let card_viewer = viewer.clone();
                let (intro, none) = (intro.clone(), none.clone());
                let add_localizer = Arc::clone(&localizer);
                view! {
                    <ul class=CARDS role="list">
                        <For
                            each=move || shown.get()
                            key=|machine: &HubMachineDto| machine.machine_id.clone()
                            children=move |machine: HubMachineDto| {
                                view! {
                                    <li class=CARD_ITEM>
                                        {card(&card_localizer, fleet, machine, card_viewer.clone())}
                                    </li>
                                }
                            }
                        />
                    </ul>
                    // What the page shows, said only while it shows the
                    // hub's own card alone; the guide says it too.
                    {move || {
                        none_approved
                            .get()
                            .then(|| {
                                view! {
                                    <p class=MEASURE>{intro.clone()}</p>
                                    <p class=MEASURE>{none.clone()}</p>
                                    <p>{add_machine_link(&add_localizer)}</p>
                                }
                            })
                    }}
                }
                    .into_any()
            }
        }}
    }
}

/// The heading's row: the heading, then Pause live updates at the row's
/// inline end, wrapping under the heading when the row can't hold both.
const HEADING_ROW: &str = "flex flex-wrap items-center justify-between gap-x-4";

/// The dashboard's measure for its own sentences: 50ch, which this page's
/// sentences fill with at most 80 characters a line however wide the page
/// is, in `ch`, so it grows with the reader's text. The selector is doubled
/// (`[&&]`, specificity 0,2,0) so it wins over Full width's 70ch bound on
/// every paragraph (`page_width.rs`, 0,1,1) as well as in Narrow; whether
/// that site-wide bound should be 70ch is #1563's question, not this page's.
const MEASURE: &str = "[&&]:max-inline-[50ch]";

/// The sentence that says where the machines stand: the label's weight, in
/// the page's measure ([`MEASURE`]'s; Tailwind finds whole class names only).
const SUMMARY: &str = "font-semibold [&&]:max-inline-[50ch]";

/// Says each sentence that stands in for the hub's own machine unread,
/// once, as it appears while `shows` holds (4.1.3): the one `own_unread`
/// names.
pub(crate) fn say_own_unread(
    localizer: &Localizer,
    own_unread: Signal<Option<MessageId>>,
    shows: impl Fn() -> bool + Copy + Send + Sync + 'static,
) {
    for id in [
        msg::UI_DASHBOARD_OWN_UNANSWERED,
        msg::UI_DASHBOARD_OWN_STATUS_UNANSWERED,
    ] {
        say_when_shown(
            Signal::derive(move || shows() && own_unread.get() == Some(id)),
            text(localizer, id),
        );
    }
}

/// The link to the Machines tab of Settings, where pairing a machine starts
/// (decision 193), under the sentence that no machine is approved.
fn add_machine_link(localizer: &Arc<Localizer>) -> impl IntoView + use<> {
    let words = text(localizer, msg::UI_DASHBOARD_ADD_MACHINE);
    let localizer = Arc::clone(localizer);
    let href = format!("/settings#{}", Section::Agents.fragment());
    Destination::route(&href, Matching::Exact).map(|to| {
        view! {
            <Link to=to localizer=localizer placement=LinkPlacement::Alone>
                {words}
            </Link>
        }
    })
}

/// The sentence above the cards (decision 175): how many machines show,
/// and a link to the page of each that needs attention, which says why;
/// the hub's own counted among them while it is unread. The list is kept
/// by the IDs of the machines shown, which change only as machines are
/// approved or removed, each item a link while its machine needs
/// attention; so a change in any machine's attention leaves every other
/// link, and its focus, in place (WCAG 2.4.3).
fn summary_view(
    localizer: &Arc<Localizer>,
    shown: Signal<Vec<HubMachineDto>>,
    counted: Memo<(usize, Vec<Needing>)>,
    own_unread: Signal<Option<MessageId>>,
    now: Signal<i64>,
) -> impl IntoView + use<> {
    let say = Arc::clone(localizer);
    let sentence = move || {
        let unread = own_unread.with(Option::is_some);
        counted.with(|(count, needing)| {
            let words = summary(*count, needing.len(), unread);
            text_with(&say, words.id, &words.args)
        })
    };
    let machine_ids = Memo::new(move |_| {
        shown.with(|machines| {
            machines
                .iter()
                .map(|machine| machine.machine_id.clone())
                .collect::<Vec<_>>()
        })
    });
    let any = Memo::new(move |_| counted.with(|(_, needing)| !needing.is_empty()));
    let localizer = Arc::clone(localizer);
    view! {
        // The answer, at the label's weight: a weight, never a size (The
        // Flat Ledger Rule).
        <p class=SUMMARY>{sentence}</p>
        {move || {
            let localizer = Arc::clone(&localizer);
            any.get()
                .then(move || {
                    view! {
                        <ul>
                            <For
                                each=move || machine_ids.get()
                                key=String::clone
                                children=move |agent_id: String| {
                                    attention_item(&localizer, counted, now, agent_id)
                                }
                            />
                        </ul>
                    }
                })
        }}
    }
}

/// One item of the sentence's list: while the machine `agent_id` needs
/// attention, a link to its page, its words read from that machine's
/// entry in `counted` alone.
fn attention_item(
    localizer: &Arc<Localizer>,
    counted: Memo<(usize, Vec<Needing>)>,
    now: Signal<i64>,
    agent_id: String,
) -> impl IntoView + use<> {
    let page = format!("/machines/{agent_id}");
    let say = Arc::clone(localizer);
    let words = Memo::new(move |_| {
        counted.with(|(_, needing)| {
            needing
                .iter()
                .find(|(id, ..)| *id == agent_id)
                .map(|(_, hostname, attention)| {
                    let now = now.get();
                    let words = attention_link(hostname, attention, |at| age_text(&say, at, now));
                    text_with(&say, words.id, &words.args)
                })
        })
    });
    let needs = Memo::new(move |_| words.with(Option::is_some));
    let localizer = Arc::clone(localizer);
    move || {
        let to = needs
            .get()
            .then(|| Destination::route(&page, Matching::Exact))
            .flatten()?;
        Some(view! {
            <li>
                <Link to=to localizer=Arc::clone(&localizer) placement=LinkPlacement::InText>
                    {move || words.get().unwrap_or_default()}
                </Link>
            </li>
        })
    }
}

/// What a card's status badge shows of `status`.
fn status_badge(localizer: &Localizer, status: &CardStatus) -> (BadgeState, String) {
    match status {
        CardStatus::Running => (BadgeState::Running, text(localizer, msg::UI_STATUS_RUNNING)),
        CardStatus::Last(status) => badge_of(localizer, status),
        CardStatus::Never => (
            BadgeState::Empty,
            text(localizer, msg::UI_DASHBOARD_NEVER_RUN),
        ),
    }
}

/// A card's facts: each time its instant, which the card reads as its age,
/// and one inside words as `shown` writes it; and its machine's `version`
/// (#1707).
fn card_fact_list(
    localizer: &Localizer,
    facts: &CardFacts,
    version: Option<&MachineVersionDto>,
    shown: impl Fn(&str) -> String,
) -> Vec<CardFact> {
    let t = |id| text(localizer, id);
    let fact = |id, value| CardFact { term: t(id), value };
    let time = |raw: &str| FactValue::Time(raw.to_owned());
    let backup = match last_good_told(&facts.last_good, &shown) {
        Telling::Time(at) => FactValue::Time(at),
        Telling::Words(words) => FactValue::Words(text_with(localizer, words.id, &words.args)),
    };
    let next = match &facts.next_run {
        NextRun::NotPlanned => FactValue::Words(t(msg::UI_DASHBOARD_NOT_PLANNED)),
        NextRun::At(raw) => time(raw),
        NextRun::WasDue(raw) => FactValue::Words(text_with(
            localizer,
            msg::UI_MACHINE_CARD_WAS_DUE,
            &[("when", MsgArg::Text(shown(raw)))],
        )),
    };
    let plans = facts.plans.map_or_else(
        || t(msg::UI_MACHINE_CARD_PLANS_UNREPORTED),
        |plans| {
            let words = plan_count_words(plans);
            text_with(localizer, words.id, &words.args)
        },
    );
    let version_said = version_words(version);
    let version_said = text_with(localizer, version_said.id, &version_said.args);
    let last_run = facts
        .last_run
        .as_deref()
        .map(|raw| fact(msg::UI_MACHINE_CARD_LAST_RUN, time(raw)));
    let rest = [
        fact(msg::UI_MACHINE_CARD_NEXT_RUN, next),
        fact(msg::UI_MACHINE_CARD_PLANS, FactValue::Words(plans)),
        fact(
            msg::UI_MACHINE_CARD_VERSION,
            if version.is_some() {
                FactValue::Written(version_said)
            } else {
                FactValue::Words(version_said)
            },
        ),
    ];
    std::iter::once(fact(msg::UI_MACHINE_CARD_LAST_BACKUP, backup))
        .chain(last_run)
        .chain(rest)
        .collect()
}

/// The card of `first`, a machine as the page first showed it, kept as the
/// page shows it since, its hostname a link to its page (decision 189): the
/// hub's own marked "This hub" and holding the Back up menu. Its hostname is the
/// one it was approved under, which a later read doesn't change.
fn card(
    localizer: &Arc<Localizer>,
    fleet: Fleet,
    first: HubMachineDto,
    viewer: Option<IanaZone>,
) -> impl IntoView + use<> {
    let HubMachineDto {
        machine_id: agent_id,
        hostname,
        ..
    } = first;
    let this_hub = fleet.own_id().get_untracked().as_deref() == Some(agent_id.as_str());
    let shown = fleet.shown();
    let now = fleet.shown_now();
    let page = format!("/machines/{agent_id}");
    let agent_id_for_menu = agent_id.clone();
    let heading_id = format!("dashboard-machine-{agent_id}");
    let machine = Signal::derive(move || {
        shown.with(|machines| {
            machines
                .iter()
                .find(|machine| machine.machine_id == agent_id)
                .cloned()
        })
    });
    let facts = Memo::new(move |_| {
        let now = now.get();
        machine.with(|machine| machine.as_ref().map(|machine| card_facts(machine, now)))
    });
    let shown_at = {
        let localizer = Arc::clone(localizer);
        move |at: &str| age_text(&localizer, at, now.get())
    };
    let connection = {
        let localizer = Arc::clone(localizer);
        let shown_at = shown_at.clone();
        Signal::derive(move || {
            let (online, at) = machine.with(|machine| {
                machine
                    .as_ref()
                    .map(|machine| (machine.online, machine.last_seen.clone()))
                    .unwrap_or_default()
            });
            text_with(
                &localizer,
                connection_line(online),
                &[("when", MsgArg::Text(shown_at(&at)))],
            )
        })
    };
    let attention = {
        let localizer = Arc::clone(localizer);
        let shown_at = shown_at.clone();
        Signal::derive(move || {
            facts.with(|facts| {
                let attention = facts.as_ref()?.attention.as_ref()?;
                let words = attention_words(attention, &shown_at);
                Some(text_with(&localizer, words.id, &words.args))
            })
        })
    };
    let status = {
        let localizer = Arc::clone(localizer);
        Signal::derive(move || {
            facts.with(|facts| {
                let status = facts
                    .as_ref()
                    .map_or(CardStatus::Never, |facts| facts.status.clone());
                status_badge(&localizer, &status)
            })
        })
    };
    let fact_list = {
        let localizer = Arc::clone(localizer);
        Signal::derive(move || {
            let version = machine.with(|machine| machine.as_ref()?.version.clone());
            facts.with(|facts| {
                facts
                    .as_ref()
                    .map(|facts| card_fact_list(&localizer, facts, version.as_ref(), &shown_at))
                    .unwrap_or_default()
            })
        })
    };
    let progress = Signal::derive(move || {
        machine.with(|machine| machine.as_ref()?.progress.as_ref().map(progress_reading))
    });
    // The plan a backup backs up, which the bar says in place of its step,
    // so the card says it runs once, in its badge (#1791).
    let doing = {
        let localizer = Arc::clone(localizer);
        Signal::derive(move || {
            machine
                .with(|machine| machine.as_ref().and_then(progress_words))
                .map(|words| text_with(&localizer, words.id, &words.args))
        })
    };
    let progress_label = text_with(
        localizer,
        msg::UI_DASHBOARD_PROGRESS,
        &[("hostname", MsgArg::Text(hostname.clone()))],
    );
    let to = Destination::route(&page, Matching::Exact);
    // Only while the hub has a plan to back up; the card's menu, which ends
    // its actions (decision 189).
    let menu = this_hub.then(|| {
        let plans = Memo::new(move |_| {
            machine.with(|machine| {
                machine
                    .as_ref()
                    .and_then(|machine| machine.plans.as_ref())
                    .map(|plans| plans.plans.iter().map(|plan| plan.plan.clone()).collect())
                    .unwrap_or_default()
            })
        });
        let any = Memo::new(move |_| plans.with(|plans: &Vec<String>| !plans.is_empty()));
        let start = follow_start(machine);
        let localizer = Arc::clone(localizer);
        let hostname = hostname.clone();
        ViewFnOnce::from(move || {
            move || {
                any.get().then(|| {
                    back_up_menu(
                        &localizer,
                        &hostname,
                        &agent_id_for_menu,
                        plans,
                        (start, fleet),
                    )
                })
            }
        })
    });
    view! {
        <MachineCard
            localizer=Arc::clone(localizer)
            hostname=hostname
            heading_id=heading_id
            level=TitleLevel::Two
            this_hub=this_hub
            to=to
            connection=connection
            attention=attention
            status=status
            facts=fact_list
            now=now
            progress_label=progress_label
            progress=progress
            doing=doing
            zone=viewer
            menu=menu
        />
    }
}

/// The latest start from the hub's own Back up menu (#1953, #1954), as the
/// card of `machine` says it: the alert it comes to show said assertively,
/// once as it comes (4.1.3), since the alert is no live region; and gone
/// once the card shows that plan's run, as `Start::goes` decides.
fn follow_start(machine: Signal<Option<HubMachineDto>>) -> RwSignal<Option<Start>> {
    let start = RwSignal::<Option<Start>>::new(None);
    Effect::new(move |_| {
        let goes = machine.with(|machine| {
            machine.as_ref().is_some_and(|machine| {
                start.with(|start| start.as_ref().is_some_and(|start| start.goes(machine)))
            })
        });
        if goes {
            start.set(None);
        }
    });
    start
}

/// The line beside the Back up button: the line a start shows, in the room
/// of the longest line any plan's start can show, each held in the same
/// place, unseen and unheard, so the line moves nothing as it comes,
/// changes and goes (#1953). Beside the button where the row has room for
/// 10rem of it, else on a line of its own above the button.
const START_LINE: &str = "grid flex-[1_1_10rem] min-inline-0 m-0 text-start \
     [&>*]:[grid-area:1/1]";

/// The alert a start shows in the card (#1954): on a line of its own across
/// the actions' row, above the line and the button.
const START_ALERT: &str = "basis-full min-inline-0";

/// The hub's own Back up menu (decision 175), named by its `hostname`: a
/// disclosure menu whose rows start a backup of each of its `plans`, as the
/// operations page's buttons do, through the same request, with what the
/// card says of the latest start (`start`, on the hub's own card) before
/// it in the card's actions (#1953, #1954): an alert across the row while
/// the hub didn't confirm the start within `START_PATIENCE` or refused it,
/// which describes the button and is said assertively; then, beside the
/// button, the line that says the plan's backup is starting, then started,
/// which is said politely once the hub answered. The button is busy while
/// a start is on its way. A row's press closes the menu and returns focus to
/// its button, as the disclosure menu does for any row's button.
fn back_up_menu(
    localizer: &Arc<Localizer>,
    hostname: &str,
    agent_id: &str,
    plans: Memo<Vec<String>>,
    (start, fleet): (RwSignal<Option<Start>>, Fleet),
) -> impl IntoView + use<> {
    let label = text_with(
        localizer,
        msg::UI_MACHINE_CARD_BACK_UP,
        &[("hostname", MsgArg::Text(hostname.to_owned()))],
    );
    let panel_id = format!("backup-menu-{agent_id}");
    let alert_id = format!("backup-alert-{agent_id}");
    let presses = StoredValue::new(0_u64);
    let busy =
        Memo::new(move |_| start.with(|start| start.as_ref().is_some_and(Start::on_its_way)));
    let alert = Memo::new(move |_| {
        start.with(|start| {
            start
                .as_ref()
                .and_then(|start| start.alert(START_PATIENCE.as_secs()))
        })
    });
    let alert_said = {
        let localizer = Arc::clone(localizer);
        Memo::new(move |_| {
            alert.with(|alert| {
                alert.as_ref().map(|alert| {
                    let words = text_with(&localizer, alert.words.id, &alert.words.args);
                    match &alert.refusal {
                        Some(refusal) => format!("{words} {}", refusal.plain()),
                        None => words,
                    }
                })
            })
        })
    };
    Effect::new(move |_| {
        if let Some(said) = alert_said.get() {
            reply(Politeness::Assertive, &said);
        }
    });
    let described_by = {
        let alert_id = alert_id.clone();
        Signal::derive(move || alert.with(Option::is_some).then(|| alert_id.clone()))
    };
    let alert_view = {
        let localizer = Arc::clone(localizer);
        move || {
            alert.get().map(|alert| {
                let words = text_with(&localizer, alert.words.id, &alert.words.args);
                let refusal = alert.refusal.map(|refusal| {
                    view! {
                        " "
                        {sentence_view(refusal)}
                    }
                });
                view! {
                    <div id=alert_id.clone() class=START_ALERT>
                        <Alert localizer=Arc::clone(&localizer) tone=alert.tone>
                            {words}
                            {refusal}
                        </Alert>
                    </div>
                }
            })
        }
    };
    let line_view = {
        let room_localizer = Arc::clone(localizer);
        let localizer = Arc::clone(localizer);
        let room = move || {
            plans
                .get()
                .iter()
                .flat_map(|plan| lines_of(plan))
                .map(|words| {
                    let words = text_with(&room_localizer, words.id, &words.args);
                    view! {
                        <span class="invisible" aria-hidden="true">
                            {words}
                        </span>
                    }
                })
                .collect::<Vec<_>>()
        };
        let shown = move || {
            start
                .with(|start| start.as_ref().and_then(Start::line))
                .map(|words| text_with(&localizer, words.id, &words.args))
        };
        view! { <p class=START_LINE>{room} <span>{shown}</span></p> }
    };
    let localizer = Arc::clone(localizer);
    let rows = move || {
        plans
            .get()
            .into_iter()
            .map(|plan| {
                let words = text_with(
                    &localizer,
                    msg::UI_START_PLAN,
                    &[("plan", MsgArg::Text(plan.clone()))],
                );
                let started = text_with(
                    &localizer,
                    msg::UI_BACKUP_STARTED,
                    &[("plan", MsgArg::Text(plan.clone()))],
                );
                let localizer = Arc::clone(&localizer);
                let on_press = Callback::new(move |()| {
                    let request = StartBackup { plan: plan.clone() };
                    let url = format!("{}/api/v1/operations", ws::origin());
                    let started = started.clone();
                    let localizer = Arc::clone(&localizer);
                    let press = presses
                        .try_update_value(|presses| {
                            *presses = presses.saturating_add(1);
                            *presses
                        })
                        .unwrap_or_default();
                    // The run it tells apart is the live machine's, not the
                    // one a pause holds the card at.
                    let pressed = fleet
                        .own
                        .with_untracked(|own| Start::pressed(press, &plan, own.card()));
                    start.set(Some(pressed));
                    spawn_local(async move {
                        let standing = match ws::post_within(&url, &request, START_PATIENCE).await {
                            Some(Posted::Done(_)) => {
                                reply(Politeness::Polite, &started);
                                Standing::Started
                            }
                            Some(Posted::Refused(code, args, detail)) => Standing::Refused(
                                refused_sentence(&localizer, code, &args, detail.as_deref()),
                            ),
                            None => Standing::Unconfirmed,
                        };
                        let _ = start.try_update(|start| Start::answered(start, press, standing));
                    });
                });
                view! {
                    <li class="px-2">
                        <Button
                            content=Content::IconAndText {
                                glyph: LucideGlyph::Play.into(),
                                label: words.into(),
                            }
                            appearance=Appearance::Ghost
                            on_press=on_press
                        />
                    </li>
                }
            })
            .collect::<Vec<_>>()
    };
    view! {
        {alert_view}
        {line_view}
        <DisclosureMenu
            label=label
            panel_id=panel_id
            current=false
            busy=busy
            described_by=described_by
        >
            <ul>{rows}</ul>
        </DisclosureMenu>
    }
}

/// The instant `at` as the dashboard writes it, in the viewer's zone and the
/// machine's `zone` beside it when they differ; as it came when it can't be
/// read, never a blank.
pub(crate) fn shown_instant(
    localizer: &Localizer,
    at: &str,
    viewer: Option<&IanaZone>,
    zone: Option<&str>,
) -> String {
    instant(at, viewer, zone).map_or_else(
        || at.to_owned(),
        |Words { id, args }| text_with(localizer, id, &args),
    )
}

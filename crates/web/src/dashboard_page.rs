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

use api::HubMachineDto;
use l10n::{Localizer, msg};
use leptos::prelude::*;
use leptos_router::NavigateOptions;
use leptos_router::components::Redirect;

use crate::components::card::{CARD_ITEM, CARDS};
use crate::components::skeleton::rules::Awaited;
use crate::components::{State, first_load, paced, say_when_shown};
use crate::dashboard::{card_facts, needs_attention, once_per_repository, unnamed};
use crate::routes::{NotFound, PageHeading};
use crate::settings::agents::hub_known;
use crate::start_page::notices;
use crate::text;

mod announce;
mod back_up_menu;
mod card;
mod empty_state;
mod pause_control;
mod reads;
mod summary;

pub(crate) use announce::tell_news;
use card::card;
pub(crate) use card::shown_instant;
use empty_state::add_machine_link;
pub(crate) use pause_control::pause_control;
pub(crate) use reads::FollowFleet;
pub(crate) use reads::shared_fleet;
pub(crate) use summary::say_own_unread;
use summary::{Needing, summary_view};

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
            // A condition several machines report on one repository is
            // linked once (decision 231, point 2); each machine still
            // counts.
            let listed: Vec<&[api::RepositoryAttentionDto]> = machines
                .iter()
                .map(|machine| machine.repository_attention.as_slice())
                .collect();
            let needing = machines
                .iter()
                .zip(once_per_repository(&listed))
                .filter(|(machine, _)| needs_attention(machine))
                .map(|(machine, repositories)| Needing {
                    machine_id: machine.machine_id.clone(),
                    hostname: machine.hostname.clone(),
                    attention: card_facts(machine, now).attention,
                    unnamed: unnamed(machine, &repositories),
                    repositories,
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
    let notices = notices(&localizer, Some(fleet.untold));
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

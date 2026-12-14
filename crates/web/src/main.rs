//! Ladderback's web UI (technical design §4.4), a Leptos client-side app
//! built with trunk and embedded in the `ladderback` binary.
//!
//! The page skeleton every page shares: a skip link, landmarks and a single
//! `<h1>` per route (§4.5). Every visible text comes out of the `l10n`
//! catalog, in the language [`page`] negotiates (§8.4); none is written here.

#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use std::sync::Arc;
use std::time::Duration;

use l10n::{Localizer, MessageId, msg};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos::wasm_bindgen::JsCast;
use leptos_router::components::{Route, Router, Routes};
use leptos_router::hooks::use_location;
use leptos_router::path;

// What a screen reader is told about the page's own changes, and when.
mod announcer;
// The shared component set, exercised by the gallery in a `gallery` build; a
// build without the gallery has no user for it yet, nor for the re-exports
// of its root.
#[cfg_attr(
    not(feature = "gallery"),
    expect(
        dead_code,
        unused_imports,
        reason = "only the gallery uses the shared components yet"
    )
)]
mod components;
// The start page's notice of a data folder copied from another computer.
mod copied_data_folder;
// What the Log page lists and copies, decided on the host;
// `daemon_log_page.rs` is its glue.
mod daemon_log;
// The Log page's DOM glue; `daemon_log.rs` decides for it.
mod daemon_log_page;
// What downloading an entry of a snapshot sends and says, decided on the
// host; `snapshot_page.rs` is its glue.
mod download;
// The focus-wrap decision is host-testable; components.rs (the DOM glue
// around it) runs in a browser via the gallery's @ui scenarios.
mod focus;
// The wasm32-only test modules (`just test-wasm` runs them under Node) are
// declared with `cfg(test)` and `cfg(target_arch)` as two attributes, not as
// `cfg(all(test, ...))`: cargo-mutants skips a module under a plain
// `cfg(test)` and does not look inside `all(...)`, so it would mutate tests
// no host can run, and every one of those mutants would "survive".
#[cfg(test)]
#[cfg(target_arch = "wasm32")]
mod formatting;
// What the Full Disk Access warning, a banner on every page with the steps
// on the start page, shows and says, decided on the host;
// `full_disk_access_warning.rs` is its glue.
mod full_disk_access;
// The Full Disk Access warning's DOM glue: the banner and the steps.
mod full_disk_access_warning;
#[cfg(feature = "gallery")]
mod gallery;
// What Settings' Language section offers, shows chosen and keeps, decided on
// the host; `settings/language.rs` is its glue.
mod language_choice;
// The live regions' glue around the announcer.
mod live;
// What the admin password's, the API tokens' and the dry-run allowlist's
// sections of Settings decide, host-tested; `settings.rs` is their glue.
mod admin_password;
mod api_tokens;
mod dry_run_allowlist;
// The live pages' decisions (host-tested) and their DOM glue; see
// `backend.rs` for why the fetch-and-socket glue is only covered by the
// browser journeys.
mod backend;
mod maintenance;
// An operation's page, `/operations/{id}`, with its run's log (decision 204).
mod operation_page;
// What a row of the Operations page says, decided on the host.
mod operations;
// The Operations page: its DOM glue, and the decisions not yet moved out of
// it (#739), host-tested there; `operations.rs`, `backend.rs` and `pause.rs`
// decide the rest.
mod operations_page;
mod page;
// What Settings' Page width section offers, keeps and lays the page out
// with, decided on the host; `settings/page_width.rs` is its glue.
mod page_width;
mod repositories;
// The Repositories page: its DOM glue, and its form's state, host-tested
// there; `repositories.rs` decides the rest.
mod repositories_page;
// What a paused live page shows, counts and says, decided on the host.
mod pause;
// What the Machines tab's lists show while paused, count and say, decided on
// the host; `settings/machines.rs` is their glue.
mod machines_list;
// What the hub's dashboard shows while paused, counts, says, reads again
// for and how its times read, decided on the host; `dashboard_page.rs` is
// its glue.
mod dashboard;
// The hub's dashboard, its start page, and its old address `/dashboard`:
// the DOM glue of `dashboard.rs`.
mod dashboard_page;
// A machine's page on a hub, `/machines/<machine-id>` (decision 175): the
// DOM glue of `dashboard.rs`, as the dashboard's.
mod machine_page;
// What the hub's pairing dialog decides, on the host; `settings/agents.rs`
// is its glue.
mod pairing;
// What a panic writes to the console: its place, never its message (#1411).
mod panic_report;
// What the Plans page shows, sends and says, decided on the host;
// `plans_page.rs` is its glue.
mod plans;
// The Plans page's DOM glue; `plans.rs` decides for it.
mod plans_page;
// What the "Pending changes" page shows, sends and says, decided on the
// host; `proposals_page.rs` is its glue.
mod proposals;
// The "Pending changes" page's DOM glue; `proposals.rs` decides for it.
mod proposals_page;
// The hub's recovery hold as the Machines tab says it, decided on the
// host; `settings/machines.rs` is its glue.
mod recovery_hold;
// What the restart section of Settings offers, says and waits for, decided
// on the host; `settings.rs` is its glue.
mod restart;
// The Recovery Kit's pages, the banner while it waits and its section of
// Settings, decided on the host; `recovery_kit_page.rs` is their glue.
mod recovery_kit;
// The Recovery Kit's DOM glue; `recovery_kit.rs` decides for it.
mod recovery_kit_page;
// The Recovery Kit's QR code of the seed, as SVG.
mod qr;
// The Recovery Kit's Download, one HTML file, built on the host.
mod recovery_kit_file;
// What restoring an entry of a snapshot sends, waits for and says, decided
// on the host; `snapshot_page.rs` is its glue.
mod restore;
mod routes;
// The Settings page's DOM glue; `api_tokens.rs` decides for it.
mod settings;
// Settings' tabs, the address that opens each and what each panel holds,
// decided on the host; `settings.rs` is its glue.
mod settings_tabs;
// What the page's standing with sign-in is, decided on the host.
mod session;
// The sign-in page and dialog's DOM glue; `session.rs` decides for them.
mod sign_in;
// The choices of Settings' Signing in section, decided on the host;
// `settings/sign_in.rs` is its glue.
mod sign_in_settings;
// The Snapshots page's DOM glue; the decisions it sends and shows are
// `maintenance.rs`, `stats.rs` and `wording.rs`.
mod snapshots;
// What a repository's stats section shows and says, decided on the host;
// `snapshots.rs` is its glue.
mod stats;
// Declared as `formatting` is, for the same reason.
#[cfg(test)]
#[cfg(target_arch = "wasm32")]
mod time_zones;
// A snapshot's page's DOM glue; `components/tree/rules.rs` decides for its
// tree.
mod snapshot_page;
// The start page's DOM glue, and the route `/`, which is the dashboard on a
// hub; `routes::next_run_cell` words a plan's next run.
mod start_page;
// What the start page's warning of plans whose failed backups no rule
// would tell says, decided on the host.
mod untold_failures;
// Its DOM glue.
mod untold_failures_notice;
// The live pages' fetch and WebSocket glue; see `backend.rs` for why this
// one is only covered by the browser journeys.
mod ws;
// A reader's visit to a live page, which the page's background work lasts
// for: host-tested, as `ws.rs`'s glue is not.
mod visit;
// What the Snapshots page says, decided on the host.
mod wording;

// The shared vocabulary of tones, sizes and placements every shared
// component takes, mapped to `style.css`'s hooks on the host. Only the
// gallery draws with it yet, and the host tests check it, so only a build of
// neither leaves it unused.
#[cfg_attr(
    all(not(feature = "gallery"), not(test)),
    expect(dead_code, reason = "only the gallery draws with the vocabulary yet")
)]
mod variants;

use components::banner::rules::BannerTone;
use components::button::{Appearance, Content};
use components::link::rules::{Destination, LinkPlacement, LinkTone, Matching};
use components::{Banner, Button, Footer, Link, NavigationBar, NavigationPage};
use daemon_log_page::DaemonLog;
use full_disk_access_warning::{FullDiskAccessBanner, FullDiskAccessFound};
use operation_page::OperationPage;
use operations_page::Operations;
use page_width::PageWidth;
use plans_page::Plans;
use proposals_page::Proposals;
use recovery_kit_page::{ConfirmRoute, KitBanner, KitRoute, KitStanding};
use repositories_page::Repositories;
use routes::{NotFound, NotFoundShown};
use session::{SignInOffNotice, Standing, Title};
use settings::Settings;
use sign_in::{
    IdleWarning, SessionEnded, SignInPage, SignOut, SignOutFailure, admin_password_link,
};
use snapshot_page::Snapshot;
use snapshots::Snapshots;
use start_page::StartRoute;

/// The text of message `id` in the page's language.
fn text(localizer: &Localizer, id: MessageId) -> String {
    localizer.message(id, &[]).into_text()
}

/// The page of `/_gallery`: the component gallery in a build that has it, and
/// a path nothing serves in one that doesn't.
fn gallery_page(localizer: Arc<Localizer>) -> AnyView {
    #[cfg(feature = "gallery")]
    {
        view! { <gallery::Gallery localizer=localizer /> }.into_any()
    }
    #[cfg(not(feature = "gallery"))]
    {
        view! { <NotFound localizer=localizer /> }.into_any()
    }
}

/// The page of `/dashboard`: the dashboard's old address (it leads to the
/// start page on a daemon serving as a hub).
fn dashboard_page(localizer: Arc<Localizer>) -> AnyView {
    view! { <dashboard_page::DashboardRoute localizer=localizer /> }.into_any()
}

/// The page of `/machines/:id`: a machine's page on a hub (decision 175).
fn machine_page(localizer: Arc<Localizer>) -> AnyView {
    view! { <machine_page::MachineRoute localizer=localizer /> }.into_any()
}

/// Watches the router: each path the page shows is titled (`page::retitle`),
/// again once the page knows whether the daemon is a hub, whose start page
/// is titled as its dashboard (§16, decision 173). `page::declare` titled
/// the page load before either was known. Focus is the page heading's
/// (`routes::PageHeading`).
#[component]
fn Arrival(localizer: Arc<Localizer>) -> impl IntoView {
    let pathname = use_location().pathname;
    let hub = settings::agents::hub_known();
    Effect::new(move |_| {
        let path = pathname.get();
        page::retitle(&localizer, &path, hub());
    });
}

/// The pages of the app, each at its path, shown with sign-in off or once
/// the page has a session.
#[component]
fn Pages(localizer: Arc<Localizer>) -> impl IntoView {
    let not_found = Arc::clone(&localizer);
    let start = Arc::clone(&localizer);
    let gallery = Arc::clone(&localizer);
    let operations = Arc::clone(&localizer);
    let operation = Arc::clone(&localizer);
    let machine = Arc::clone(&localizer);
    let plans = Arc::clone(&localizer);
    let proposals = Arc::clone(&localizer);
    let snapshots = Arc::clone(&localizer);
    let snapshot = Arc::clone(&localizer);
    let repositories = Arc::clone(&localizer);
    let log = Arc::clone(&localizer);
    let settings = Arc::clone(&localizer);
    let dashboard = Arc::clone(&localizer);
    let kit = Arc::clone(&localizer);
    let kit_confirm = Arc::clone(&localizer);
    view! {
        <Arrival localizer=localizer />
        <Routes fallback=move || view! { <NotFound localizer=Arc::clone(&not_found) /> }>
            <Route
                path=path!("/")
                view=move || view! { <StartRoute localizer=Arc::clone(&start) /> }
            />
            <Route path=path!("/_gallery") view=move || gallery_page(Arc::clone(&gallery)) />
            <Route
                path=path!("/operations")
                view=move || view! { <Operations localizer=Arc::clone(&operations) /> }
            />
            <Route
                path=path!("/operations/:id")
                view=move || view! { <OperationPage localizer=Arc::clone(&operation) /> }
            />
            <Route
                path=path!("/plans")
                view=move || view! { <Plans localizer=Arc::clone(&plans) /> }
            />
            <Route
                path=path!("/proposals")
                view=move || view! { <Proposals localizer=Arc::clone(&proposals) /> }
            />
            <Route
                path=path!("/snapshots")
                view=move || view! { <Snapshots localizer=Arc::clone(&snapshots) /> }
            />
            <Route
                path=path!("/snapshots/:alias/:snapshot")
                view=move || view! { <Snapshot localizer=Arc::clone(&snapshot) /> }
            />
            <Route
                path=path!("/repositories")
                view=move || view! { <Repositories localizer=Arc::clone(&repositories) /> }
            />
            <Route
                path=path!("/log")
                view=move || view! { <DaemonLog localizer=Arc::clone(&log) /> }
            />
            <Route
                path=path!("/settings")
                view=move || view! { <Settings localizer=Arc::clone(&settings) /> }
            />
            <Route path=path!("/dashboard") view=move || dashboard_page(Arc::clone(&dashboard)) />
            <Route path=path!("/machines/:id") view=move || machine_page(Arc::clone(&machine)) />
            <Route
                path=path!("/recovery-kit")
                view=move || view! { <KitRoute localizer=Arc::clone(&kit) /> }
            />
            <Route
                path=path!("/recovery-kit/confirm")
                view=move || view! { <ConfirmRoute localizer=Arc::clone(&kit_confirm) /> }
            />
        </Routes>
    }
}

/// The navigation's pages used most, in its order: each one's path and the
/// message that names it. A page's link is current on its path and on every
/// page below it (`Matching::Section`), as a snapshot's page is below
/// Snapshots.
const PAGES: [(&str, MessageId); 5] = [
    ("/operations", msg::UI_NAV_OPERATIONS),
    ("/plans", msg::UI_NAV_PLANS),
    ("/snapshots", msg::UI_NAV_SNAPSHOTS),
    ("/repositories", msg::UI_NAV_REPOSITORIES),
    ("/proposals", msg::UI_NAV_PROPOSALS),
];

/// The pages of the Settings menu, after the pages used most (decision
/// 152), in the same form.
const SETTINGS_PAGES: [(&str, MessageId); 2] = [
    ("/settings", msg::UI_NAV_SETTINGS),
    ("/log", msg::UI_NAV_LOG),
];

/// The `id` of the navigation bar's panel below 58rem, which its hamburger
/// controls; the hamburger's and the Settings menu's are made from it.
const MENU_ID: &str = "menu";

/// The navigation bar's pages, each one's link current on its path and on
/// every page below it (`Matching::Section`), in the page's language.
fn navigation_pages(
    localizer: &Localizer,
    pages: &[(&'static str, MessageId)],
) -> Vec<NavigationPage> {
    pages
        .iter()
        .filter_map(|&(path, name)| {
            Destination::route(path, Matching::Section).map(|to| NavigationPage {
                words: text(localizer, name),
                to,
                also: Vec::new(),
                counted: None,
            })
        })
        .collect()
}

/// A hub's first page of the navigation, Machines (decision 197): the
/// dashboard at the start page, current there and on each machine's page
/// below `/machines`.
/// Its words are `counted` while machines need attention (#1894).
fn machines_page(localizer: &Localizer, counted: Signal<String>) -> Option<NavigationPage> {
    Some(NavigationPage {
        words: text(localizer, msg::UI_NAV_MACHINES),
        to: Destination::route("/", Matching::Exact)?,
        also: vec![Destination::route("/machines", Matching::Section)?],
        counted: Some(counted),
    })
}

/// The navigation bar's pages: on a hub, Machines first, since the machines
/// it serves are its first job (decision 197), then the pages used most, as
/// on any daemon. Until the page knows whether the daemon is a hub (`hub`
/// `None`), they are a daemon's that isn't one.
fn header_pages(
    localizer: &Localizer,
    hub: Option<bool>,
    machines_words: Signal<String>,
) -> Vec<NavigationPage> {
    let machines = (hub == Some(true))
        .then(|| machines_page(localizer, machines_words))
        .flatten();
    machines
        .into_iter()
        .chain(navigation_pages(localizer, &PAGES))
        .collect()
}

/// The Settings menu's last row, under the pages': while the page has a
/// session, Sign out, which is not a page and so stands apart from their
/// list, under the bar's hairline. With no session there is nothing, and
/// the bar draws no hairline. The running version is the footer's
/// (decision 142).
#[component]
fn Account(
    localizer: Arc<Localizer>,
    standing: RwSignal<Standing>,
    sign_out_failed: RwSignal<bool>,
) -> impl IntoView {
    move || {
        standing.get().offers_sign_out().then(|| {
            view! { <SignOut localizer=Arc::clone(&localizer) standing=standing failed=sign_out_failed /> }
        })
    }
}

/// The product's mark, beside its name in the header: the master icon's
/// shapes (`assets/brand/icon.svg`), filled from the theme's tokens by
/// `style.css`, so it follows the light and dark colors. It is decoration:
/// the link it sits in is named by the product's name alone.
#[component]
fn BrandMark() -> impl IntoView {
    view! {
        <svg
            class="brand-mark"
            xmlns="http://www.w3.org/2000/svg"
            width="1em"
            height="1em"
            viewBox="0 0 512 512"
            aria-hidden="true"
            focusable="false"
        >
            <rect class="brand-mark-tile" width="512" height="512" rx="112" />
            <g class="brand-mark-slats">
                <rect x="156.8" y="96" width="44" height="320" rx="22" />
                <rect x="311.2" y="96" width="44" height="320" rx="22" />
                <rect x="178.8" y="140.8" width="154.4" height="40" rx="20" />
                <rect x="178.8" y="236.8" width="154.4" height="40" rx="20" />
                <rect x="178.8" y="332.8" width="154.4" height="40" rx="20" />
            </g>
        </svg>
    }
}

/// Asks the daemon where the page stands with sign-in (security §10.1), then
/// shows the pages, or the sign-in page in their place. A request refused
/// later for want of a session opens the dialog that asks to sign in again,
/// over the page as it is. With sign-in off on the network, every page says
/// that anyone who can reach Ladderback can use it.
#[component]
fn App(localizer: Arc<Localizer>) -> impl IntoView {
    let standing = RwSignal::new(Standing::Asking);
    // Only a change of standing redraws the page: a page shown stays as it is.
    let shown = Memo::new(move |_| standing.get());
    let notice = RwSignal::new(SignInOffNotice::None);
    let warning = RwSignal::new(false);
    let ended = RwSignal::new(false);
    provide_context(sign_in::EndedSession(ended));
    // Only a change shows or takes away the dialog that asks to sign in
    // again: a request refused while it is open leaves it as it is.
    let asking = Memo::new(move |_| ended.get());
    // What the daemon runs, and the update it found, once it has told the
    // page (decision 90, decision 107); the Log page heads a bug report with
    // the build.
    let told = RwSignal::new(None::<session::Told>);
    provide_context(told);
    provide_context(standing);
    // The width chosen in this browser, in effect from the first render;
    // Settings' Page width section changes it.
    let width = RwSignal::new(PageWidth::from_kept(page::stored_page_width().as_deref()));
    provide_context(width);
    provide_context(notice);
    provide_context(sign_in::PasswordChanged(RwSignal::new(false)));
    // Offered until a signed-out answer says otherwise, as a daemon from
    // before the choice reads it.
    let keep_offered = RwSignal::new(true);
    provide_context(sign_in::KeepOffered(keep_offered));
    // What the agent's Full Disk Access probe found, which the banner reads
    // on each page and the start page's steps check again (decision 115).
    provide_context(FullDiskAccessFound(RwSignal::new(None)));
    let reload_notice = RwSignal::new(false);
    let reload_message = text(&localizer, msg::UI_UPDATED_NOTICE);
    let reload_label = text(&localizer, msg::UI_UPDATED_RELOAD);
    ws::watch_session(warning, ended, told, keep_offered);
    ws::watch_artifact(reload_notice, reload_message.clone());
    // The hub's key, on a daemon serving as a hub, with the standing it was
    // read in: Settings shows its Machines tab once it is read (decision
    // 121).
    let hub = RwSignal::new(None::<(Standing, Option<api::HubDto>)>);
    provide_context(settings::agents::HubKey(hub));
    // How the hub's Recovery Kit stands, read with its key: the banner,
    // Settings and the kit's pages show it (decision 121). It holds none of
    // the seed (I4).
    let kit = KitStanding::new();
    provide_context(kit);
    let kit_reader = Arc::clone(&localizer);
    let on_a_hub = settings::agents::hub_known();
    // The hub's machines, which its dashboard, each machine's page and the
    // header's Machines link show, followed on a hub while the pages show
    // (#1894).
    let fleet = dashboard::Fleet::new();
    provide_context(fleet);
    let navigation = Arc::clone(&localizer);
    let follower = Arc::clone(&localizer);
    // Whether a page not found shows, which the header reads (#1893).
    let not_found = NotFoundShown::default();
    provide_context(not_found);
    spawn_local(async move {
        // A live session's CSRF token and lease are the page's once read.
        let read = ws::initial_session().await;
        // The notice first, so the pages it shows on are drawn with it.
        notice.set(SignInOffNotice::of(read.as_ref()));
        standing.set(Standing::of(read.as_ref()));
    });
    // Check the served UI without extending the session or discarding state.
    spawn_local(async move {
        loop {
            gloo_timers::future::sleep(Duration::from_secs(30)).await;
            spawn_local(ws::refresh_told());
            spawn_local(ws::check_artifact());
        }
    });
    // The page reads the hub's key once for each standing it is in, with
    // sign-in off or in a session, as the hub answers no one else; in any
    // other it has none. A read answered once the standing has changed
    // again is dropped, so an old answer never stands for the new one.
    {
        let reads = StoredValue::new(0_u64);
        Effect::new(move |_| {
            let now = shown.get();
            let read = reads.get_value().wrapping_add(1);
            reads.set_value(read);
            match now {
                Standing::Asking => {}
                Standing::Off | Standing::SignedIn => {
                    let sent = kit.fresh_read();
                    let localizer = Arc::clone(&kit_reader);
                    spawn_local(async move {
                        let key = settings::agents::read_hub().await;
                        if reads.try_get_value() == Some(read) {
                            let serves = key.is_some();
                            hub.try_set(Some((now, key)));
                            if serves {
                                kit.read_for(sent, &localizer).await;
                            } else {
                                kit.forget();
                            }
                        }
                    });
                }
                Standing::SignedOut | Standing::Unread => {
                    hub.set(Some((now, None)));
                    kit.forget();
                }
            }
        });
    }
    // The sign-in page has a title of its own; once signed in, the page asked
    // for has the title its address names, which `Arrival` gives again once
    // the page knows whether the daemon is a hub.
    let titles = Arc::clone(&localizer);
    Effect::new(move |previous: Option<Standing>| {
        let now = shown.get();
        if let Some(title) = Title::on(previous, now) {
            page::retitle_as(&titles, title);
        }
        now
    });
    let account = Arc::clone(&localizer);
    // Sign out is in the header and says in the page when it fails, so the
    // header keeps its height (`sign_in::SignOutFailure`). The failure is
    // the session's: once the page has none, from Sign out everywhere or a
    // new password, it is not said again on the next sign-in.
    let sign_out_failed = RwSignal::new(false);
    Effect::new(move |_| {
        let standing = shown.get();
        sign_out_failed.update(|failed| *failed = standing.keeps_sign_out_failure(*failed));
    });
    let failure = Arc::clone(&localizer);
    // The update the daemon's release check found, an information banner on
    // a line of its own under the pages' links and Sign out, whose whole
    // sentence links to the release's notes without telling GitHub the page
    // it came from. It asks the reader to act, so it stays in the header
    // while the running version is in the footer (decision 142). Not a live
    // region: only the announcer talks to screen readers (A3), and the
    // header is read in order.
    let updates = Arc::clone(&localizer);
    let update = move || {
        told.get().and_then(|told| told.update).map(|update| {
            let sentence = routes::text_with(
                &updates,
                msg::UI_UPDATE_AVAILABLE,
                &[("version", api::MsgArg::Text(update.version))],
            );
            let link_localizer = Arc::clone(&updates);
            view! {
                <div class="site-update">
                    <Banner localizer=Arc::clone(&updates)>
                        <Link
                            to=Destination::Outside(update.notes)
                            localizer=link_localizer
                            placement=LinkPlacement::InText
                        >
                            {sentence}
                        </Link>
                    </Banner>
                </div>
            }
        })
    };
    let pages = Arc::clone(&localizer);
    let dialog = Arc::clone(&localizer);
    let idle = Arc::clone(&localizer);
    let main = NodeRef::<leptos::html::Main>::new();
    let on_the_network = text(&localizer, msg::UI_SIGN_IN_OFF_NETWORK);
    let full_disk_access = Arc::clone(&localizer);
    let kit_banner = Arc::clone(&localizer);
    let network_banner = Arc::clone(&localizer);
    let footer = Arc::clone(&localizer);
    let reload_words = Arc::clone(&localizer);
    // The build the daemon runs, as people read it, wherever the header shows
    // the pages; the web UI is built into the daemon, so its build is the
    // page's too. Until the daemon has said which it is, and on the sign-in
    // page, there is none (decision 107).
    let version = Signal::derive(move || {
        if shown.get().shows_pages() {
            told.get().map(|told| told.build.display())
        } else {
            None
        }
    });
    view! {
        // The skip link moves focus into `<main>` itself and stops the click
        // there. The router takes any click on a same-origin link it was not
        // told to leave alone, and only scrolls to the target, so focus would
        // stay where it was. A handler that has already stopped the click is
        // left alone by the router, and the address stays as it was.
        <a
            class="skip-link"
            href="#main"
            on:click=move |event| {
                event.prevent_default();
                if let Some(main) = main.get() {
                    let _ = main.focus();
                }
            }
        >
            {text(&localizer, msg::UI_SKIP_LINK)}
        </a>
        <Router>
            // A column at least as tall as the window, so the footer, whose
            // top margin takes the room a short page leaves, stands at its
            // foot (`Footer`).
            <div class="flex flex-col min-block-dvh">
                // The band spans the window, and the header's content stands
                // in the page's frame, as wide as Settings' Page width lays
                // `<main>` and as far from its inline edges, so the product's
                // name starts where each page's heading does (decision 141).
                <div class="py-3 bg-surface">
                    <header class=move || { format!("site-header {}", width.get().frame_class()) }>
                        // The brand leads back to the start page, marked as
                        // the current page there and only there on a daemon
                        // that isn't a hub; on a hub the link Machines is the
                        // dashboard's, and the brand is never current
                        // (decision 197). It is drawn in the color of the
                        // text around it, so it still looks like the brand.
                        // The pages' links and the Settings menu stand on its
                        // line wherever they fit, and below 58rem in the
                        // bar's panel behind its hamburger (decisions 143,
                        // 152 and 160). A page not found marks none of them.
                        // On a hub the link Machines says how many machines
                        // need attention, in words: live on the dashboard and
                        // a machine's page, read as any other opens (decision
                        // 200). The pages are a memo, so a daemon that isn't a
                        // hub keeps its links as they are when the read of the
                        // hub's key answers: only a change of pages rebuilds
                        // them, which would drop focus from a link to the
                        // page's body (2.4.3).
                        <NavigationBar
                            localizer=Arc::clone(&localizer)
                            panel_id=MENU_ID.to_owned()
                            label=text(&localizer, msg::UI_NAV_LABEL)
                            menu_label=text(&localizer, msg::UI_MENU_BUTTON)
                            shows_pages=Signal::derive(move || shown.get().shows_pages())
                            pages={
                                let attention = fleet
                                    .header_attention(use_location().pathname.into());
                                let counting = Arc::clone(&navigation);
                                let machines_words = Signal::derive(move || {
                                    let words = dashboard::machines_link(attention.get());
                                    routes::text_with(&counting, words.id, &words.args)
                                });
                                let navigation = Arc::clone(&navigation);
                                Memo::new(move |_| header_pages(
                                    &navigation,
                                    on_a_hub(),
                                    machines_words,
                                ))
                            }
                            group_label=text(&localizer, msg::UI_SETTINGS_MENU_BUTTON)
                            group_pages=navigation_pages(&localizer, &SETTINGS_PAGES)
                            is_page=Signal::derive(move || not_found.on_a_page())
                            group_end=move || {
                                view! {
                                    <Account
                                        localizer=Arc::clone(&account)
                                        standing=standing
                                        sign_out_failed=sign_out_failed
                                    />
                                }
                            }
                        >
                            <p class="brand">
                                {Destination::route("/", Matching::Exact)
                                    .map(|to| {
                                        let location = use_location();
                                        let start = to.clone();
                                        let current = Signal::derive(move || {
                                            on_a_hub() != Some(true)
                                                && start
                                                    .current(&location.pathname.get(), &location.search.get())
                                                    .is_some()
                                        });
                                        view! {
                                            <Link
                                                to=to
                                                localizer=Arc::clone(&localizer)
                                                tone=LinkTone::Inherit
                                                placement=LinkPlacement::Alone
                                                current=current
                                            >
                                                <BrandMark />
                                                {text(&localizer, msg::UI_BRAND)}
                                            </Link>
                                        }
                                    })}
                            </p>
                        </NavigationBar>
                        {move || shown.get().shows_pages().then(update.clone())}
                        // The hub's machines are followed on a hub while the
                        // pages show; a memo, so they are followed afresh,
                        // and reset when following stops, only when that
                        // changes.
                        {
                            let following = Memo::new(move |_| {
                                on_a_hub() == Some(true) && shown.get().shows_pages()
                            });
                            let follower = Arc::clone(&follower);
                            move || {
                                following
                                    .get()
                                    .then(|| {
                                        view! {
                                            <dashboard_page::FollowFleet
                                                fleet=fleet
                                                localizer=Arc::clone(&follower)
                                            />
                                        }
                                    })
                            }
                        }
                    </header>
                </div>
                <main id="main" tabindex="-1" node_ref=main class=move || width.get().main_class()>
                    {move || {
                        reload_notice
                            .get()
                            .then(|| {
                                let message = reload_message.clone();
                                let label = reload_label.clone();
                                view! {
                                    <Banner
                                        localizer=Arc::clone(&reload_words)
                                        tone=BannerTone::Primary
                                    >
                                        <div class="flex flex-wrap items-center gap-3">
                                            <p class="m-0 flex-1 basis-auto">{message}</p>
                                            <Button
                                                content=Content::Text(label.into())
                                                appearance=Appearance::Outlined
                                                on_press=Callback::new(|_| {
                                                    if let Some(window) = web_sys::window() {
                                                        let _ = window.location().reload();
                                                    }
                                                })
                                            />
                                        </div>
                                    </Banner>
                                }
                            })
                    }}
                    {move || {
                        (notice.get() == SignInOffNotice::EveryPage)
                            .then(|| {
                                let words = on_the_network.clone();
                                let link = admin_password_link(&network_banner);
                                view! {
                                    <Banner
                                        localizer=Arc::clone(&network_banner)
                                        id=routes::SIGN_IN_OFF_NETWORK_ID
                                        tone=BannerTone::Warning
                                    >
                                        {words}
                                        " "
                                        {link}
                                    </Banner>
                                }
                            })
                    }}
                    // On every page while the agent found the grant missing,
                    // after the network's notice: neither can be dismissed.
                    <FullDiskAccessBanner localizer=full_disk_access shown=shown />
                    // While the hub's Recovery Kit waits, on every page but its own.
                    <KitBanner localizer=kit_banner />
                    {move || {
                        (shown.get() == Standing::SignedIn)
                            .then(|| {
                                view! {
                                    <SignOutFailure
                                        localizer=Arc::clone(&failure)
                                        failed=sign_out_failed
                                    />
                                }
                            })
                    }}
                    {move || match shown.get() {
                        Standing::Asking => ().into_any(),
                        Standing::SignedOut => {
                            view! { <SignInPage localizer=Arc::clone(&pages) standing=standing /> }
                                .into_any()
                        }
                        Standing::Off | Standing::SignedIn | Standing::Unread => {
                            view! { <Pages localizer=Arc::clone(&pages) /> }.into_any()
                        }
                    }}
                </main>
                <Footer localizer=footer version=version width=width />
            </div>
            {move || {
                asking
                    .get()
                    .then(|| view! { <SessionEnded localizer=Arc::clone(&dialog) ended=ended /> })
            }}
            <IdleWarning localizer=idle warning=warning />
        </Router>
    }
}

fn main() {
    panic_report::install();
    let localizer = Arc::new(page::localizer());
    page::declare(&localizer);
    // The app mounts into `#app`, beside the live regions of `index.html`, so
    // that Leptos never renders over them.
    let Some(app) = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.get_element_by_id("app"))
        .and_then(|app| app.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        leptos::logging::error!("index.html has no #app to mount the app into");
        return;
    };
    leptos::mount::mount_to(app, move || view! { <App localizer=localizer /> }).forget();
}

#[cfg(test)]
mod tests {
    use l10n::catalog::{Catalog, Source};

    use super::*;

    /// A catalog of the test's own, in words no other catalog has, so each
    /// link's name can only have come from the localizer it was given.
    const DE: Catalog = Catalog {
        tag: "de",
        sources: &[Source {
            name: "de.ftl",
            text: "\
ui-nav-operations = Vorgänge
ui-nav-plans = Pläne
ui-nav-snapshots = Sicherungen
ui-nav-repositories = Speicherorte
ui-nav-proposals = Ausstehende Änderungen
ui-nav-settings = Einstellungen
ui-nav-log = Protokoll
ui-nav-machines = Maschinen
",
        }],
    };

    fn german() -> Localizer {
        Localizer::from_catalogs(&["de".parse().unwrap()], &[DE])
    }

    /// Each page as the bar shows it: its words and the path it links to,
    /// with how it tells it is current.
    fn shown(pages: &[(&'static str, MessageId)]) -> Vec<(String, Destination)> {
        navigation_pages(&german(), pages)
            .into_iter()
            .map(|page| (page.words, page.to))
            .collect()
    }

    fn section(path: &str) -> Destination {
        Destination::route(path, Matching::Section).unwrap()
    }

    #[test]
    fn the_bar_links_each_page_used_most_in_order_in_the_page_language() {
        assert_eq!(
            shown(&PAGES),
            [
                ("Vorgänge".to_owned(), section("/operations")),
                ("Pläne".to_owned(), section("/plans")),
                ("Sicherungen".to_owned(), section("/snapshots")),
                ("Speicherorte".to_owned(), section("/repositories")),
                ("Ausstehende Änderungen".to_owned(), section("/proposals")),
            ]
        );
    }

    #[test]
    fn the_settings_menu_links_settings_then_the_log_in_the_page_language() {
        assert_eq!(
            shown(&SETTINGS_PAGES),
            [
                ("Einstellungen".to_owned(), section("/settings")),
                ("Protokoll".to_owned(), section("/log")),
            ]
        );
    }

    /// On a hub the bar's first page is Machines, in the page's language:
    /// the dashboard at the start page, current there alone and on each
    /// machine's page below `/machines`, before the pages used most. A
    /// daemon that isn't a hub, and a page that doesn't know yet, show the
    /// pages used most alone (decision 197).
    #[test]
    fn a_hubs_bar_starts_with_machines_and_any_other_daemons_with_the_pages_used_most() {
        let most_used = navigation_pages(&german(), &PAGES);
        let counted = Signal::stored("Maschinen (1)".to_owned());
        let machines = NavigationPage {
            words: "Maschinen".to_owned(),
            to: Destination::route("/", Matching::Exact).unwrap(),
            also: vec![section("/machines")],
            counted: Some(counted),
        };
        assert_eq!(
            header_pages(&german(), Some(true), counted),
            [vec![machines], most_used.clone()].concat()
        );
        assert_eq!(header_pages(&german(), Some(false), counted), most_used);
        assert_eq!(header_pages(&german(), None, counted), most_used);
    }
}

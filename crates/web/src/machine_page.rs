//! A machine's page on a hub, `/machines/<machine-id>` (technical design
//! §4.4; §16, decision 175): its heading, the machine's hostname, "This
//! hub" under it on the hub's own page, then whether it is online now or
//! when it last connected, a warning when the hub let go of its oldest
//! reports, the shared progress bar of the operation it runs, a table of
//! its latest operations and one of its plans, with a warning when it left
//! some out. The hub's own page shows its own plans and operations, read as
//! the dashboard reads them for its card. The page reads, follows and
//! pauses as the dashboard does (`dashboard_page.rs`); a run's Log opens
//! its log in a section below the operations' table
//! (`machine_page/run_log.rs`), one run at a time, so the table never
//! widens with it; what it shows is
//! `dashboard.rs`'s, and what an operation says beside how it came out is
//! `operations/details.rs`'s, both decided on the host. It is a page not
//! found for a machine the hub hasn't approved, and on a daemon that isn't
//! a hub. The `@ui` scenarios of `features/ui/machine_page.feature` run it.

use std::sync::Arc;

use api::{HubMachineDto, IanaZone, MachineOperationDto, MachinePlanDto, MsgArg};
use l10n::{Localizer, msg};
use leptos::prelude::*;
use leptos_router::hooks::use_params_map;

use crate::components::alert::rules::AlertTone;
use crate::components::button::Content;
use crate::components::skeleton::rules::Awaited;
use crate::components::{
    ACTIONS, AWAITED, Alert, Button, Column, Name, Progress, Sentences, State, StatusBadge, Table,
    first_load, focus_element, paced, say_when_shown, sentence_view,
};
use crate::dashboard::{
    connection_line, no_plans, not_found, outcome_badge, progress_reading, refused_claim_words,
};
use crate::dashboard_page::{
    pause_control, say_own_unread, shared_fleet, shown_instant, tell_news,
};
use crate::operations::details::{Failure, OperationDetails, details};
use crate::operations::hub_log::{
    LOG_SECTION_ID, OPERATIONS_HEADING_ID, OpenLog, back_to, button_id, expanded, has_log, press,
};
use crate::operations_page::badge_of;
use crate::routes::{NotFound, PAGE_HEADING_ID, PageHeading, machine_title, text_with, time_view};
use crate::settings::agents::hub_known;
use crate::text;
use crate::variants::Rem;

mod run_log;

use run_log::HubRunLog;

/// The route `/machines/:id`: on a daemon serving as a hub, the page of the
/// machine the address names; on one that isn't, what any path nothing
/// serves shows; nothing until the page knows which.
#[component]
pub(crate) fn MachineRoute(localizer: Arc<Localizer>) -> impl IntoView {
    let hub = hub_known();
    move || match hub() {
        None => ().into_any(),
        Some(true) => view! { <MachinePage localizer=Arc::clone(&localizer) /> }.into_any(),
        Some(false) => view! { <NotFound localizer=Arc::clone(&localizer) /> }.into_any(),
    }
}

/// Sets the page's title, for the browser's tab and history.
fn set_title(title: &str) {
    if let Some(document) = web_sys::window().and_then(|window| window.document()) {
        document.set_title(title);
    }
}

/// The page of the machine the address names: its heading, its hostname
/// once read, then its section; a page not found once the machines and the
/// hub's own are read and it is neither, and while the hub's own goes
/// unread, a sentence saying so in its place (#1692).
#[component]
fn MachinePage(localizer: Arc<Localizer>) -> impl IntoView {
    let params = use_params_map();
    let id = Memo::new(move |_| params.with(|params| params.get("id").unwrap_or_default()));
    let fleet = shared_fleet(&localizer);
    // What changes of this machine the page tells, as the dashboard tells
    // them of all (#1729, #1881).
    let resumed = tell_news(&localizer, fleet, Some(id));
    let viewer = l10n::viewer_zone();
    let shown = fleet.shown();
    let (state, pace) = paced(
        move || fleet.shown_state().get(),
        |state| *state == State::Loading,
    );
    // The machine the address names, its ID and the hostname it was
    // approved under, which a later read doesn't change: its section is
    // built once, and follows `shown` in place.
    let found = Memo::new(move |_| {
        let id = id.get();
        shown.with(|machines| {
            machines
                .iter()
                .find(|machine| machine.machine_id == id)
                .map(|machine| (machine.machine_id.clone(), machine.hostname.clone()))
        })
    });
    let own_unread = fleet.own_unread();
    let missing = Memo::new(move |_| {
        not_found(
            state.get(),
            found.with(Option::is_some),
            own_unread.with(Option::is_some),
        )
    });
    let own = fleet.own_id();
    let is_own = Memo::new(move |_| {
        found.with(|found| {
            found
                .as_ref()
                .is_some_and(|(id, _)| own.with(|own| own.as_ref() == Some(id)))
        })
    });
    // Titled by the machine's hostname once read (WCAG 2.4.2), and as a page
    // not found once it is plain the hub hasn't approved it.
    let title_localizer = Arc::clone(&localizer);
    Effect::new(move |_| {
        if missing.get() {
            set_title(&text(&title_localizer, msg::UI_NOT_FOUND_TITLE));
        } else if let Some((_, hostname)) = found.get() {
            set_title(&machine_title(&title_localizer, Some(&hostname)));
        }
    });
    let waiting_heading = text(&localizer, msg::UI_MACHINE_PAGE_HEADING);
    let this_hub = text(&localizer, msg::UI_MACHINE_PAGE_THIS_HUB);
    let loading = text(&localizer, msg::UI_DASHBOARD_LOADING);
    let unreachable = text(&localizer, msg::UI_DASHBOARD_UNREACHABLE);
    // The two sentences that stand in for what the hub didn't answer show
    // with no change of focus, so each is said once as it appears (4.1.3),
    // as the dashboard says them.
    say_when_shown(
        Signal::derive(move || state.get() == State::Unreachable),
        unreachable.clone(),
    );
    say_own_unread(&localizer, own_unread, move || {
        state.get() == State::Ready && found.with(Option::is_none)
    });
    // Another machine's page is another page, though the router keeps this
    // one mounted when only the ID in the address changes, as going back or
    // forward between two machines' pages does: its heading is built again
    // for each ID, so it takes focus as it mounts, as any page's does after a
    // route change (§4.5, "Route changes"; #1701). The rest stays built, so
    // a pause holds across the change. The ID is read, not only tracked: a
    // memo tracked before it is first read counts that read as a change,
    // which would build the heading again on the page load and move focus.
    move || {
        if missing.get() {
            id.with(|_| ());
            return view! { <NotFound localizer=Arc::clone(&localizer) /> }.into_any();
        }
        let heading = {
            let waiting = waiting_heading.clone();
            move || {
                id.with(|_| ());
                let waiting = waiting.clone();
                let hostname = move || {
                    found
                        .get()
                        .map_or_else(|| waiting.clone(), |(_, hostname)| hostname)
                };
                view! {
                    <PageHeading>
                        <bdi>{hostname}</bdi>
                    </PageHeading>
                }
            }
        };
        let this_hub = this_hub.clone();
        let (loading, unreachable) = (loading.clone(), unreachable.clone());
        let own_localizer = Arc::clone(&localizer);
        let pause = pause_control(&localizer, fleet, resumed);
        let localizer = Arc::clone(&localizer);
        let viewer = viewer.clone();
        let section = move || match (state.get(), found.get()) {
            (State::Loading, _) => first_load(loading.clone(), Awaited::table(2), pace).into_any(),
            (State::Unreachable, _) => view! { <p>{unreachable.clone()}</p> }.into_any(),
            (State::Ready, Some((agent_id, hostname))) => {
                machine_section(&localizer, shown, agent_id, hostname, viewer.clone()).into_any()
            }
            // Not missing, so the hub's own goes unread, and it may be this.
            (State::Ready, None) => {
                let words = own_unread.get().map(|id| text(&own_localizer, id));
                view! { <p>{words}</p> }.into_any()
            }
        };
        view! {
            {heading}
            {move || is_own.get().then(|| view! { <p>{this_hub.clone()}</p> })}
            {pause}
            <div class=AWAITED>{section}</div>
        }
        .into_any()
    }
}

/// The section of the machine `agent_id`, named `hostname`, kept as `shown`
/// has it: when it last connected, the reports the hub let go of, the
/// progress of the operation it runs, its latest operations and its plans.
/// Its hostname is the one it was approved under, which a later read
/// doesn't change.
fn machine_section(
    localizer: &Arc<Localizer>,
    shown: Signal<Vec<HubMachineDto>>,
    agent_id: String,
    hostname: String,
    viewer: Option<IanaZone>,
) -> impl IntoView + use<> {
    let log_machine = agent_id.clone();
    let machine = Signal::derive(move || {
        shown.with(|machines| {
            machines
                .iter()
                .find(|machine| machine.machine_id == agent_id)
                .cloned()
        })
    });
    // The progress bar hands focus to the page's heading when it goes.
    let then_focus = PAGE_HEADING_ID.to_owned();
    let zone = Signal::derive(move || machine.with(|machine| machine.as_ref()?.zone.clone()));
    let last_connected = {
        let localizer = Arc::clone(localizer);
        let viewer = viewer.clone();
        move || {
            let (online, at) = machine.with(|machine| {
                machine
                    .as_ref()
                    .map(|machine| (machine.online, machine.last_seen.clone()))
                    .unwrap_or_default()
            });
            let when = shown_instant(&localizer, &at, viewer.as_ref(), zone.get().as_deref());
            text_with(
                &localizer,
                connection_line(online),
                &[("when", MsgArg::Text(when))],
            )
        }
    };
    let dropped = {
        let localizer = Arc::clone(localizer);
        move || {
            let count = machine.with(|machine| machine.as_ref().map_or(0, |m| m.reports_dropped));
            (count > 0).then(|| {
                let words = text_with(
                    &localizer,
                    msg::UI_DASHBOARD_DROPPED,
                    &[("count", MsgArg::Count(count))],
                );
                view! {
                    <Alert localizer=Arc::clone(&localizer) tone=AlertTone::Warning>
                        {words}
                    </Alert>
                }
            })
        }
    };
    // #2031: the hub refuses the machine's connections, so no report of it
    // comes; first, as it stands above every other fact of it.
    let connection = {
        let localizer = Arc::clone(localizer);
        let hostname = hostname.clone();
        move || {
            machine.with(|machine| {
                machine
                    .as_ref()
                    .and_then(|machine| machine.refused_connection.as_ref())
                    .map(|refused| {
                        let words = crate::dashboard::refused_connection_words(&hostname, refused);
                        let words = text_with(&localizer, words.id, &words.args);
                        view! {
                            <Alert localizer=Arc::clone(&localizer) tone=AlertTone::Error>
                                {words}
                            </Alert>
                        }
                    })
            })
        }
    };
    // Decision 210: one warning for each claim the hub refused, after the
    // reports it let go of, read again as the hub decides its claims.
    let refused = {
        let localizer = Arc::clone(localizer);
        let hostname = hostname.clone();
        let viewer = viewer.clone();
        move || {
            machine.with(|machine| {
                machine.as_ref().map_or_else(Vec::new, |machine| {
                    machine
                        .refused_claims
                        .iter()
                        .map(|claim| {
                            let words = refused_claim_words(claim, &hostname, viewer.as_ref());
                            let words = text_with(&localizer, words.id, &words.args);
                            view! {
                                <Alert localizer=Arc::clone(&localizer) tone=AlertTone::Warning>
                                    {words}
                                </Alert>
                            }
                        })
                        .collect::<Vec<_>>()
                })
            })
        }
    };
    let caption = text_with(
        localizer,
        msg::UI_DASHBOARD_OPERATIONS,
        &[("hostname", MsgArg::Text(hostname.clone()))],
    );
    let operations = Signal::derive(move || {
        machine.with(|machine| {
            machine
                .as_ref()
                .map(|machine| machine.operations.clone())
                .unwrap_or_default()
        })
    });
    // The run whose log shows below the table, keyed by its operation's
    // ID: it stays as the table is read again, and after the run leaves it.
    let open = RwSignal::new(None::<OpenLog>);
    let (row_header, columns) = operation_columns(localizer, viewer.clone(), zone, open);
    let log_section = {
        let localizer = Arc::clone(localizer);
        let viewer = viewer.clone();
        move || {
            open.get().map(|shown| {
                let operation = shown.operation.clone();
                // Focus goes back first, while the section still holds it.
                let back = Callback::new(move |()| {
                    let target = operations.with_untracked(|rows| back_to(&operation, rows));
                    focus_element(&target);
                    open.set(None);
                });
                view! {
                    <HubRunLog
                        localizer=Arc::clone(&localizer)
                        machine=log_machine.clone()
                        open=shown
                        viewer=viewer.clone()
                        zone=zone.get_untracked()
                        back=back
                    />
                }
            })
        }
    };
    let t = |id| text(localizer, id);
    let sentences = Sentences {
        loading: t(msg::UI_DASHBOARD_LOADING),
        empty: t(msg::UI_DASHBOARD_NO_OPERATIONS),
        unreachable: t(msg::UI_DASHBOARD_UNREACHABLE),
    };
    let progress = {
        let localizer = Arc::clone(localizer);
        let label = text_with(
            &localizer,
            msg::UI_DASHBOARD_PROGRESS,
            &[("hostname", MsgArg::Text(hostname.clone()))],
        );
        let viewer = viewer.clone();
        let reading = Memo::new(move |_| {
            machine.with(|machine| machine.as_ref()?.progress.as_ref().map(progress_reading))
        });
        let running = Memo::new(move |_| reading.with(Option::is_some));
        // Progress is never announced (decision 83): the bar tells its value
        // when the reader comes to it.
        move || {
            running.get().then(|| {
                view! {
                    <Progress
                        localizer=Arc::clone(&localizer)
                        label=label.clone()
                        then_focus=then_focus.clone()
                        reading=Signal::derive(move || reading.get().unwrap_or_default())
                        zone=viewer.clone()
                    />
                }
            })
        }
    };
    let plans_section = plans_view(localizer, &hostname, machine, viewer, zone);
    view! {
        <p>{last_connected}</p>
        {dropped}
        {connection}
        {refused}
        {progress}
        <h2 id=OPERATIONS_HEADING_ID tabindex="-1">
            {caption}
        </h2>
        <Table
            name=Name::Heading(OPERATIONS_HEADING_ID.to_owned())
            row_header=row_header
            columns=columns
            rows=operations
            key=|row: &MachineOperationDto| row.operation.clone()
            state=State::Ready
            sentences=sentences
        />
        <div id=LOG_SECTION_ID>{log_section}</div>
        {plans_section}
    }
}

/// A machine's plans as it last reported them: a warning when it left some
/// out, then their table, which says none was reported before the first.
fn plans_view(
    localizer: &Arc<Localizer>,
    hostname: &str,
    machine: Signal<Option<HubMachineDto>>,
    viewer: Option<IanaZone>,
    zone: Signal<Option<String>>,
) -> impl IntoView + use<> {
    let left_out = {
        let localizer = Arc::clone(localizer);
        move || {
            let count = machine.with(|machine| {
                machine
                    .as_ref()
                    .and_then(|machine| machine.plans.as_ref())
                    .map_or(0, |plans| plans.left_out)
            });
            (count > 0).then(|| {
                let words = text_with(
                    &localizer,
                    msg::UI_DASHBOARD_PLANS_LEFT_OUT,
                    &[("count", MsgArg::Count(count))],
                );
                view! {
                    <Alert localizer=Arc::clone(&localizer) tone=AlertTone::Warning>
                        {words}
                    </Alert>
                }
            })
        }
    };
    let caption = text_with(
        localizer,
        msg::UI_DASHBOARD_PLANS,
        &[("hostname", MsgArg::Text(hostname.to_owned()))],
    );
    let plans = Signal::derive(move || {
        machine.with(|machine| {
            machine
                .as_ref()
                .and_then(|machine| machine.plans.as_ref())
                .map(|plans| plans.plans.clone())
                .unwrap_or_default()
        })
    });
    // Which sentence the empty table says changes only when the machine's
    // first report of its plans arrives; the table is drawn again then.
    let empty = Memo::new(move |_| {
        machine
            .with(|machine| no_plans(machine.as_ref().and_then(|machine| machine.plans.as_ref())))
    });
    let localizer = Arc::clone(localizer);
    let table = move || {
        let (row_header, columns) = plan_columns(&localizer, viewer.clone(), zone);
        let t = |id| text(&localizer, id);
        let sentences = Sentences {
            loading: t(msg::UI_DASHBOARD_LOADING),
            empty: t(empty.get()),
            unreachable: t(msg::UI_DASHBOARD_UNREACHABLE),
        };
        view! {
            <Table
                name=Name::Caption(caption.clone())
                row_header=row_header
                columns=columns
                rows=plans
                key=|row: &MachinePlanDto| row.plan.clone()
                state=State::Ready
                sentences=sentences
            />
        }
    };
    view! {
        {left_out}
        {table}
    }
}

/// The columns of a machine's operations: when each started, its row's
/// header, when it ended, how it came out and the error code it failed
/// with, and a Log button on a run that failed or warned, which shows its
/// log below the table in place of the one `open` shows.
fn operation_columns(
    localizer: &Arc<Localizer>,
    viewer: Option<IanaZone>,
    zone: Signal<Option<String>>,
    open: RwSignal<Option<OpenLog>>,
) -> (
    Column<MachineOperationDto>,
    Vec<Column<MachineOperationDto>>,
) {
    let time_column = |id: &'static str, header, at: fn(&MachineOperationDto) -> Option<String>| {
        let localizer = Arc::clone(localizer);
        let viewer = viewer.clone();
        Column::new(
            id,
            text(&localizer, header),
            // A whole time, "12/28/26, 10:59:59 PM", on one line: 10 rem in
            // bold with its text 5% wider in DejaVu Sans, Linux's default,
            // beside the cell's 1 rem of padding. A time in the machine's
            // own zone beside it wraps below. The four columns add up to the
            // page's 58 rem, so at 1280 px the frame has nothing to scroll
            // (#2040).
            Rem::tenths(120),
            move |row: Signal<MachineOperationDto>| {
                let localizer = Arc::clone(&localizer);
                let viewer = viewer.clone();
                (move || match row.with(at) {
                    Some(raw) => {
                        let shown =
                            shown_instant(&localizer, &raw, viewer.as_ref(), zone.get().as_deref());
                        time_view(shown, Some(raw))
                    }
                    None => text(&localizer, msg::UI_DASHBOARD_UNKNOWN).into_any(),
                })
                .into_any()
            },
        )
    };
    let started = time_column("started", msg::UI_DASHBOARD_STARTED, |row| {
        row.started_at.clone()
    });
    let ended = time_column("ended", msg::UI_DASHBOARD_ENDED, |row| row.ended_at.clone());
    let outcome = {
        let localizer = Arc::clone(localizer);
        Column::new(
            "outcome",
            text(&localizer, msg::UI_DASHBOARD_OUTCOME),
            // A badge's icon and "Succeeded" on one line, as the Operations
            // page's Status column holds it: 9 rem with its text 5% wider in
            // DejaVu Sans, its padding and the cell's.
            Rem::tenths(90),
            move |row: Signal<MachineOperationDto>| {
                let localizer = Arc::clone(&localizer);
                let badge = Signal::derive(move || row.with(|row| outcome_badge(row.outcome)));
                view! {
                    <StatusBadge
                        state=Signal::derive(move || badge.get().0)
                        label=Signal::derive(move || text(&localizer, badge.get().1))
                    />
                }
                .into_any()
            },
        )
    };
    let details = {
        let localizer = Arc::clone(localizer);
        Column::new(
            "details",
            text(&localizer, msg::UI_DASHBOARD_DETAILS),
            // The rest of the page's 58 rem: a failure's sentence wraps
            // within it, so it reads whole without scrolling (#2040).
            Rem::tenths(250),
            move |row: Signal<MachineOperationDto>| {
                // Built again only when the run comes to have a log or to
                // have none, so focus stays on its button as the row is
                // read again.
                let logged = Memo::new(move |_| row.with(has_log));
                let log = {
                    let label = text(&localizer, msg::UI_MACHINE_RUN_LOG);
                    move || logged.get().then(|| log_button(label.clone(), row, open))
                };
                let localizer = Arc::clone(&localizer);
                let shown = move || {
                    let OperationDetails { failure, warnings } =
                        row.with(|row| details(&localizer, row));
                    let failure = failure.map(|failure| match failure {
                        Failure::Sentence(sentence) => {
                            view! { <p>{sentence_view(sentence)}</p> }.into_any()
                        }
                        Failure::Code(code) => view! {
                            <p>
                                <bdi>{code}</bdi>
                            </p>
                        }
                        .into_any(),
                    });
                    let warnings = (!warnings.is_empty()).then(|| {
                        view! { <ul>{warnings.into_iter().map(|warning| view! { <li>{warning}</li> }).collect_view()}</ul> }
                    });
                    view! {
                        {failure}
                        {warnings}
                    }
                };
                view! {
                    {shown}
                    {log}
                }
                .into_any()
            },
        )
    };
    (started, vec![ended, outcome, details])
}

/// The Log button of the run `row`: it shows the run's log below the table,
/// in place of the one `open` shows, or closes it when it shows this run's.
fn log_button(
    label: String,
    row: Signal<MachineOperationDto>,
    open: RwSignal<Option<OpenLog>>,
) -> impl IntoView {
    let operation = row.with_untracked(|row| row.operation.clone());
    let id = button_id(&operation);
    let shows = Signal::derive(move || open.with(|open| expanded(open.as_ref(), &operation)));
    let toggle = Callback::new(move |()| {
        let pressed = row.get_untracked();
        open.update(|open| *open = press(open.as_ref(), &pressed));
    });
    view! {
        <p class=ACTIONS>
            <Button
                content=Content::Text(label.into())
                id=id
                expanded=shows
                controls=LOG_SECTION_ID.to_owned()
                on_press=toggle
            />
        </p>
    }
}

/// The columns of a machine's plans: each plan, its row's header, how and
/// when it last ran, and when it runs next, each by the machine's clock.
fn plan_columns(
    localizer: &Arc<Localizer>,
    viewer: Option<IanaZone>,
    zone: Signal<Option<String>>,
) -> (Column<MachinePlanDto>, Vec<Column<MachinePlanDto>>) {
    let plan = Column::new(
        "plan",
        text(localizer, msg::UI_DASHBOARD_PLAN),
        Rem::tenths(160),
        |row: Signal<MachinePlanDto>| {
            view! { <bdi>{move || row.with(|row| row.plan.clone())}</bdi> }.into_any()
        },
    );
    let last_run = {
        let localizer = Arc::clone(localizer);
        let viewer = viewer.clone();
        Column::new(
            "last-run",
            text(&localizer, msg::UI_DASHBOARD_LAST_RUN),
            Rem::tenths(240),
            move |row: Signal<MachinePlanDto>| {
                let localizer = Arc::clone(&localizer);
                let viewer = viewer.clone();
                (move || match row.with(|row| row.last_run.clone()) {
                    Some(run) => {
                        let shown = shown_instant(
                            &localizer,
                            &run.at,
                            viewer.as_ref(),
                            zone.get().as_deref(),
                        );
                        let (state, label) = badge_of(&localizer, &run.status);
                        view! {
                            <StatusBadge state=state label=label />
                            " "
                            {time_view(shown, Some(run.at))}
                        }
                        .into_any()
                    }
                    None => text(&localizer, msg::UI_DASHBOARD_NEVER_RUN).into_any(),
                })
                .into_any()
            },
        )
    };
    let next_run = {
        let localizer = Arc::clone(localizer);
        Column::new(
            "next-run",
            text(&localizer, msg::UI_DASHBOARD_NEXT_RUN),
            Rem::tenths(160),
            move |row: Signal<MachinePlanDto>| {
                let localizer = Arc::clone(&localizer);
                let viewer = viewer.clone();
                (move || match row.with(|row| row.next_run.clone()) {
                    Some(raw) => {
                        let shown =
                            shown_instant(&localizer, &raw, viewer.as_ref(), zone.get().as_deref());
                        time_view(shown, Some(raw))
                    }
                    None => text(&localizer, msg::UI_DASHBOARD_NOT_PLANNED).into_any(),
                })
                .into_any()
            },
        )
    };
    (plan, vec![last_run, next_run])
}

//! The gallery's machine card demo (technical design §4.5, "Tests").

use std::sync::Arc;

use api::MsgArg;
use l10n::{Localizer, msg};
use leptos::prelude::*;

use super::DemoHeading;
use crate::backend::Progress as Reading;
use crate::components::button::{Appearance, Content};
use crate::components::card::{CARD_ITEM, CARDS};
use crate::components::link::rules::{Destination, Matching};
use crate::components::status_badge::rules::BadgeState;
use crate::components::time_text::age_text;
use crate::components::{Button, CardFact, DisclosureMenu, FactValue, MachineCard, TitleLevel};
use crate::routes::text_with;
use crate::text;

/// The instants the demo's cards tell, fixed so the demo never changes.
const HUB_BACKUP: &str = "2026-11-09T09:00:00Z";
const HUB_NEXT: &str = "2026-11-10T09:00:00Z";
const LAPTOP_SEEN: &str = "2026-11-08T18:30:00Z";
const LAPTOP_BACKUP: &str = "2026-11-05T18:00:00Z";
const LAPTOP_RUN: &str = "2026-11-08T18:00:00Z";

/// The demo's clock, which its cards' times read their ages against:
/// 2026-11-10T08:20:00Z, 40 minutes before the hub's next run.
const NOW_MS: i64 = 1_794_298_800_000;

/// The machine card's demo (`#machine-card-demo`): three cards in the list
/// the dashboard lays them out in, as the dashboard draws them, each
/// hostname a link to the machine's page. The hub's own, marked "This hub",
/// its Back up menu ending its actions; one whose last run failed, which
/// needs attention, tells its last good backup beside that run, and whose
/// version is older than the hub's, noted quietly; and one that backs up
/// its plan "photos", its progress bar at 25 percent saying so in its
/// step's place (#1791), before it gave a version.
#[component]
pub(super) fn MachineCardDemo(localizer: Arc<Localizer>) -> impl IntoView {
    let t = |id| text(&localizer, id);
    let fact = |term, words: String| CardFact {
        term: t(term),
        value: FactValue::Words(words),
    };
    let time = |term, at: &str| CardFact {
        term: t(term),
        value: FactValue::Time(at.to_owned()),
    };
    // A version as its machine wrote it, with the catalog's note when
    // `against` names one (#1707).
    let version = |against, version: &str| CardFact {
        term: t(msg::UI_MACHINE_CARD_VERSION),
        value: FactValue::Written(text_with(
            &localizer,
            against,
            &[("version", MsgArg::Text(version.to_owned()))],
        )),
    };
    let count = |count: u64| {
        text_with(
            &localizer,
            msg::UI_MACHINE_CARD_PLAN_COUNT,
            &[("count", MsgArg::Count(count))],
        )
    };
    let named = |id, hostname: &str| {
        text_with(
            &localizer,
            id,
            &[("hostname", MsgArg::Text(hostname.to_owned()))],
        )
    };
    let page =
        |hostname: &str| Destination::route(&format!("/machines/{hostname}"), Matching::Exact);
    let (heading, back_up) = (
        t(msg::UI_GALLERY_MACHINE_CARD_HEADING),
        named(msg::UI_MACHINE_CARD_BACK_UP, "demo-hub"),
    );
    let (succeeded, failed_badge, running_badge) = (
        t(msg::UI_STATUS_SUCCEEDED),
        t(msg::UI_STATUS_FAILED),
        t(msg::UI_STATUS_RUNNING),
    );
    let labels = ["demo-hub", "demo-laptop", "demo-desktop"]
        .map(|hostname| named(msg::UI_DASHBOARD_PROGRESS, hostname));
    let [hub_label, laptop_label, desktop_label] = labels;
    let online = t(msg::UI_DASHBOARD_ONLINE_NOW);
    let hub_facts = vec![
        time(msg::UI_MACHINE_CARD_LAST_BACKUP, HUB_BACKUP),
        time(msg::UI_MACHINE_CARD_NEXT_RUN, HUB_NEXT),
        fact(msg::UI_MACHINE_CARD_PLANS, count(2)),
        version(msg::UI_MACHINE_CARD_VERSION_SHOWN, "0.6.0"),
    ];
    let laptop_facts = vec![
        time(msg::UI_MACHINE_CARD_LAST_BACKUP, LAPTOP_BACKUP),
        time(msg::UI_MACHINE_CARD_LAST_RUN, LAPTOP_RUN),
        fact(
            msg::UI_MACHINE_CARD_NEXT_RUN,
            t(msg::UI_DASHBOARD_NOT_PLANNED),
        ),
        fact(msg::UI_MACHINE_CARD_PLANS, count(3)),
        version(msg::UI_MACHINE_CARD_VERSION_OLDER, "0.5.2"),
    ];
    let desktop_facts = vec![
        fact(
            msg::UI_MACHINE_CARD_LAST_BACKUP,
            t(msg::UI_MACHINE_CARD_NO_BACKUP),
        ),
        fact(
            msg::UI_MACHINE_CARD_NEXT_RUN,
            t(msg::UI_DASHBOARD_NOT_PLANNED),
        ),
        fact(msg::UI_MACHINE_CARD_PLANS, count(1)),
        fact(
            msg::UI_MACHINE_CARD_VERSION,
            t(msg::UI_MACHINE_CARD_VERSION_UNREPORTED),
        ),
    ];
    let laptop_seen = text_with(
        &localizer,
        msg::UI_DASHBOARD_LAST_CONNECTED,
        &[(
            "when",
            MsgArg::Text(age_text(&localizer, LAPTOP_SEEN, NOW_MS)),
        )],
    );
    let failed = text_with(
        &localizer,
        msg::UI_MACHINE_CARD_FAILED,
        &[("plan", MsgArg::Text("photos".to_owned()))],
    );
    let backing_up = text_with(
        &localizer,
        msg::UI_MACHINE_CARD_BACKING_UP,
        &[("plan", MsgArg::Text("photos".to_owned()))],
    );
    let start = |plan: &str| {
        text_with(
            &localizer,
            msg::UI_START_PLAN,
            &[("plan", MsgArg::Text(plan.to_owned()))],
        )
    };
    let rows = [start("documents"), start("music")].map(|words| {
        view! {
            <li class="px-2">
                <Button content=Content::Text(words.into()) appearance=Appearance::Ghost />
            </li>
        }
    });
    let running = Reading {
        step: Some(api::OperationStep::BackingUp),
        unit: api::ProgressUnit::Bytes,
        current: 512,
        total: Some(2048),
        reported_at: None,
        since: None,
        run: Some(1),
    };
    let none = Signal::stored(Vec::<String>::new());
    let now = Signal::stored(NOW_MS);
    let no_progress = Signal::stored(None::<Reading>);
    let menu = ViewFnOnce::from(move || {
        view! {
            <DisclosureMenu
                label=back_up
                panel_id="machine-card-demo-menu".to_owned()
                current=false
            >
                <ul>{rows}</ul>
            </DisclosureMenu>
        }
    });
    let (hub_localizer, laptop_localizer, desktop_localizer) = (
        Arc::clone(&localizer),
        Arc::clone(&localizer),
        Arc::clone(&localizer),
    );
    view! {
        <section id="machine-card-demo">
            <DemoHeading text=heading />
            <ul class=CARDS role="list">
                <li class=CARD_ITEM>
                    <MachineCard
                        localizer=hub_localizer
                        hostname="demo-hub".to_owned()
                        heading_id="machine-card-demo-hub".to_owned()
                        level=TitleLevel::Three
                        this_hub=true
                        to=page("demo-hub")
                        connection=Signal::stored(online.clone())
                        attention=none
                        status=Signal::stored((BadgeState::Succeeded, succeeded))
                        facts=Signal::stored(hub_facts)
                        now=now
                        progress_label=hub_label
                        progress=no_progress
                        menu=Some(menu)
                    />
                </li>
                <li class=CARD_ITEM>
                    <MachineCard
                        localizer=laptop_localizer
                        hostname="demo-laptop".to_owned()
                        heading_id="machine-card-demo-laptop".to_owned()
                        level=TitleLevel::Three
                        to=page("demo-laptop")
                        connection=Signal::stored(laptop_seen)
                        attention=Signal::stored(vec![failed])
                        status=Signal::stored((BadgeState::Failed, failed_badge))
                        facts=Signal::stored(laptop_facts)
                        now=now
                        progress_label=laptop_label
                        progress=no_progress
                    />
                </li>
                <li class=CARD_ITEM>
                    <MachineCard
                        localizer=desktop_localizer
                        hostname="demo-desktop".to_owned()
                        heading_id="machine-card-demo-desktop".to_owned()
                        level=TitleLevel::Three
                        to=page("demo-desktop")
                        connection=Signal::stored(online)
                        attention=none
                        status=Signal::stored((BadgeState::Running, running_badge))
                        facts=Signal::stored(desktop_facts)
                        now=now
                        progress_label=desktop_label
                        progress=Signal::stored(Some(running))
                        doing=Signal::stored(Some(backing_up))
                    />
                </li>
            </ul>
        </section>
    }
}

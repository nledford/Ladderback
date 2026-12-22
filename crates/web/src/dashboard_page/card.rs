//! The machine cards: each machine's, and the hub's own.

use std::sync::Arc;

use api::{HubMachineDto, IanaZone, MachineVersionDto, MsgArg};
use l10n::{Localizer, msg};
use leptos::prelude::*;

use super::back_up_menu::{back_up_menu, follow_start};
use crate::components::link::rules::{Destination, Matching};
use crate::components::status_badge::rules::BadgeState;
use crate::components::time_text::age_text;
use crate::components::{CardFact, FactValue, MachineCard, TitleLevel};
use crate::dashboard::{
    CardFacts, CardStatus, Fleet, NextRun, Telling, attention_words, card_facts, connection_line,
    instant, last_good_told, left_out_words, plan_count_words, progress_reading, progress_words,
    repository_words, version_words,
};
use crate::operations_page::badge_of;
use crate::routes::text_with;
use crate::text;
use crate::wording::Words;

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
    // Decision 210: after its plans, only when the hub refused a claim.
    let refused = facts.refused.map(|count| {
        fact(
            msg::UI_MACHINE_CARD_MAINTENANCE,
            FactValue::Words(text_with(
                localizer,
                msg::UI_MACHINE_CARD_CLAIMS_REFUSED,
                &[("count", MsgArg::Count(count))],
            )),
        )
    });
    // #2031: first after the last backup, as it stops every backup's report.
    let connection = facts.connection_refused.then(|| {
        fact(
            msg::UI_MACHINE_CARD_CONNECTION,
            FactValue::Words(t(msg::UI_MACHINE_CARD_CONNECTION_REFUSED)),
        )
    });
    let rest = [
        fact(msg::UI_MACHINE_CARD_NEXT_RUN, next),
        fact(msg::UI_MACHINE_CARD_PLANS, FactValue::Words(plans)),
    ];
    let version_fact = [fact(
        msg::UI_MACHINE_CARD_VERSION,
        if version.is_some() {
            FactValue::Written(version_said)
        } else {
            FactValue::Words(version_said)
        },
    )];
    std::iter::once(fact(msg::UI_MACHINE_CARD_LAST_BACKUP, backup))
        .chain(connection)
        .chain(last_run)
        .chain(rest)
        .chain(refused)
        .chain(version_fact)
        .collect()
}

/// The card of `first`, a machine as the page first showed it, kept as the
/// page shows it since, its hostname a link to its page (decision 189): the
/// hub's own marked "This hub" and holding the Back up menu. Its hostname is the
/// one it was approved under, which a later read doesn't change.
pub(super) fn card(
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
                let Some(facts) = facts.as_ref() else {
                    return Vec::new();
                };
                facts
                    .attention
                    .iter()
                    .map(|attention| attention_words(attention, &shown_at))
                    .chain(
                        facts
                            .repositories
                            .iter()
                            .map(|attention| repository_words(attention, None)),
                    )
                    .chain(left_out_words(facts))
                    .map(|words| text_with(&localizer, words.id, &words.args))
                    .collect()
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

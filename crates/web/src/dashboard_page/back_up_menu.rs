//! The hub's own card's Back up menu and what it says of a start.

use std::sync::Arc;
use std::time::Duration;

use api::{HubMachineDto, MsgArg};
use l10n::{Localizer, msg};
use lepticons_data::LucideGlyph;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::announcer::Politeness;
use crate::components::button::{Appearance, Content};
use crate::components::{Alert, Button, DisclosureMenu, sentence_view};
use crate::dashboard::Fleet;
use crate::dashboard::back_up::{Standing, Start, lines_of};
use crate::live::reply;
use crate::operations_page::StartBackup;
use crate::routes::{refused_sentence, text_with};
use crate::ws::{self, Posted};

/// How long the hub may take to answer a Back up menu's start before the
/// card says the hub didn't confirm it (#1690, #1954). The hub answers once
/// the operation log holds the backup queued, a write that may wait up to
/// the store's 5-second busy timeout behind another, so it has longer than
/// a read.
const START_PATIENCE: Duration = Duration::from_secs(15);

/// The latest start from the hub's own Back up menu (#1953, #1954), as the
/// card of `machine` says it: the alert it comes to show said assertively,
/// once as it comes (4.1.3), since the alert is no live region; and gone
/// once the card shows that plan's run, as `Start::goes` decides.
pub(super) fn follow_start(machine: Signal<Option<HubMachineDto>>) -> RwSignal<Option<Start>> {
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
pub(super) fn back_up_menu(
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

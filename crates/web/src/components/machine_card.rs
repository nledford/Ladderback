//! The machine card (components §4.5; §16, decisions 175 and 189): one
//! machine at a glance on the hub's dashboard. What it tells, and why a
//! machine needs attention, is `dashboard.rs`'s, decided on the host; this
//! is the glue that draws it.

use std::sync::Arc;

use api::IanaZone;
use l10n::{Localizer, msg};
use leptos::prelude::*;

use super::card::CardStatus;
use super::link::rules::Destination;
use super::status_badge::rules::BadgeState;
use super::{Card, Progress, TimeText, TitleLevel};
use crate::backend;
use crate::repositories::{Run, runs};
use crate::text;

/// One fact a card tells: its term, and what it says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardFact {
    pub term: String,
    pub value: FactValue,
}

/// What a fact says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FactValue {
    /// Words the page wrote.
    Words(String),
    /// A value as its machine wrote it, such as a version: the value the
    /// catalog isolated stands in a `<bdi>`, and any words the catalog puts
    /// around it are a quiet note, muted (#1707). Words that are the value
    /// alone stand in the `<bdi>` whole.
    Written(String),
    /// An instant (RFC 3339), which reads as its age against the card's
    /// clock, the shared [`TimeText`] (#1882).
    Time(String),
}

/// The words of a fact `written` (#1707): each value the catalog isolated
/// in a `<bdi>`, the words around it a note in Muted; the words whole in a
/// `<bdi>` when the catalog isolated nothing, being the value alone.
fn written_view(words: String) -> AnyView {
    let found = runs(&words);
    if !found.iter().any(|run| matches!(run, Run::Placeable(_))) {
        return view! { <bdi>{words}</bdi> }.into_any();
    }
    found
        .into_iter()
        .map(|run| match run {
            Run::Placeable(value) => view! { <bdi>{value.to_owned()}</bdi> }.into_any(),
            Run::Words(note) => {
                view! { <span class="text-muted">{note.to_owned()}</span> }.into_any()
            }
        })
        .collect_view()
        .into_any()
}

/// The facts' list, a ledger (DESIGN.md, The Ledger; #1787): each term
/// above its value while the room it stands in is narrow, and from 16rem
/// two columns, the terms' as wide as the widest and the values' the rest,
/// so every value starts at one inline position. Its rows stand a little
/// apart, nearer than the card's groups are.
const FACTS: &str = "grid grid-cols-1 @min-[16rem]:grid-cols-[auto_minmax(0,1fr)] \
     @min-[16rem]:gap-x-4 gap-y-1 m-0";

/// A fact of the list, its term and its value, in the list's own columns
/// (`grid-template-columns: subgrid`).
const FACT: &str = "grid grid-cols-subgrid col-span-full";

/// A machine card (§4.5, decisions 175 and 189): the shared [`Card`], named
/// by its heading, the machine's `hostname`, which `this_hub` marks "This
/// hub" in words under it. The hostname is a link to the machine's page
/// while `to` names it, the card's first stop for Tab, named by the
/// hostname alone. Then, in this order:
///
/// - **The status**, the card's status: the status badge (`status`), then,
///   while `attention` holds the reason, the attention mark that says why.
/// - **The state**: the connection's line (`connection`), online now or
///   when it last connected; then the progress of the operation the machine
///   runs, while `progress` holds one, in the shared progress bar named
///   `progress_label`, which is never announced (decision 83) and hands
///   focus to the heading when it goes. While `doing` holds words of what
///   runs, the plan a backup backs up, the bar shows them in its step's
///   place and is named by them, so the card says it runs once, in its
///   badge (#1791).
/// - **The facts**, a description list (`facts`) laid out as a ledger, each
///   term beside its value in two columns the facts share, or above it
///   where the card is narrow (#1787); a value as its machine wrote it in a
///   `<bdi>` and a note beside it in Muted; a time as its age against
///   `now`, the page's clock, which a pause holds (#1882).
/// - **The menu**, while given: the caller's disclosure menu, the card's one
///   action, at its foot and its inline end.
///
/// Each of these groups stands farther from the next than its parts do
/// from each other, as every [`Card`]'s do.
///
/// The card itself is never a stop for Tab, nor a control: its title's
/// link, its menu and its progress bar are. Its heading takes focus from a
/// script (`tabindex="-1"`), at `level`. It is flat, as every [`Card`] is.
/// Cards stand in a list the caller lays out with `CARDS`, each in an item
/// of `CARD_ITEM`: one column on a narrow page, several side by side on a
/// wide one, their badges at one height across a row.
///
/// What the caller owes WCAG 2.2 AA: a `heading_id` unique on the page, the
/// heading's level in the page's outline, and a menu named by the machine
/// it acts on (2.4.6), as "Back up demo-hub" is.
#[component]
pub fn MachineCard(
    localizer: Arc<Localizer>,
    hostname: String,
    heading_id: String,
    #[prop(optional)] level: TitleLevel,
    #[prop(optional)] this_hub: bool,
    #[prop(optional_no_strip)] to: Option<Destination>,
    #[prop(into)] connection: Signal<String>,
    #[prop(into)] attention: Signal<Option<String>>,
    #[prop(into)] status: Signal<(BadgeState, String)>,
    #[prop(into)] facts: Signal<Vec<CardFact>>,
    #[prop(into)] now: Signal<i64>,
    progress_label: String,
    #[prop(into)] progress: Signal<Option<backend::Progress>>,
    #[prop(optional, into)] doing: MaybeProp<String>,
    #[prop(default = None)] zone: Option<IanaZone>,
    #[prop(optional_no_strip)] menu: Option<ViewFnOnce>,
) -> impl IntoView {
    let hub_mark = this_hub.then(|| text(&localizer, msg::UI_MACHINE_CARD_THIS_HUB));
    let then_focus = heading_id.clone();
    let card_status = Signal::derive(move || CardStatus {
        badge: status.get(),
        attention: attention.get(),
    });
    let card_localizer = Arc::clone(&localizer);
    let fact_localizer = Arc::clone(&localizer);
    let running = Memo::new(move |_| progress.with(Option::is_some));
    let bar = move || {
        running.get().then(|| {
            view! {
                <Progress
                    localizer=Arc::clone(&localizer)
                    label=progress_label.clone()
                    then_focus=then_focus.clone()
                    reading=Signal::derive(move || progress.get().unwrap_or_default())
                    zone=zone.clone()
                    doing=doing
                />
            }
        })
    };
    let list = move || {
        let localizer = Arc::clone(&fact_localizer);
        facts
            .get()
            .into_iter()
            .map(move |fact| {
                view! {
                    <div class=FACT>
                        <dt class="text-muted">{fact.term}</dt>
                        <dd class="m-0 [min-inline-size:0]">
                            {match fact.value {
                                FactValue::Words(words) => words.into_any(),
                                FactValue::Written(words) => written_view(words),
                                FactValue::Time(at) => {
                                    view! {
                                        <TimeText localizer=Arc::clone(&localizer) at=at now=now />
                                    }
                                        .into_any()
                                }
                            }}
                        </dd>
                    </div>
                }
            })
            .collect::<Vec<_>>()
    };
    view! {
        <Card
            localizer=card_localizer
            heading_id=heading_id
            level=level
            heading=move || view! { <bdi>{hostname}</bdi> }
            heading_note=hub_mark
            to=to
            status=card_status
            menu=menu
        >
            <div class="flex flex-col gap-2">
                <p class="m-0">{connection}</p>
                {bar}
            </div>
            <div class="@container">
                <dl class=FACTS>{list}</dl>
            </div>
        </Card>
    }
}

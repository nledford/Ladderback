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
use super::{Card, Progress, TitleLevel};
use crate::backend;
use crate::repositories::{Run, runs};
use crate::routes::time_view;
use crate::text;

/// One fact a card tells: its term, and its words, with the instant
/// (RFC 3339) they write when they are a time, which a `<time>` carries.
/// Words `written` hold a value as its machine wrote it, such as a version:
/// the value the catalog isolated stands in a `<bdi>`, and any words the
/// catalog puts around it are a quiet note, muted (#1707). Words that are
/// the value alone stand in the `<bdi>` whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardFact {
    pub term: String,
    pub words: String,
    pub time: Option<String>,
    pub written: bool,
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

/// A machine card (§4.5, decisions 175 and 189): the shared [`Card`], named
/// by its heading, the machine's `hostname`, which `this_hub` marks "This
/// hub" in words under it. The hostname is a link to the machine's page
/// while `to` names it, the card's first stop for Tab, named by the
/// hostname alone. Then, in this order:
///
/// - **The status**, the card's status: the status badge (`status`), then,
///   while `attention` holds the reason, the attention mark that says why.
/// - **The connection's line** (`connection`), online now or when it last
///   connected.
/// - **The progress** of the operation the machine runs, while `progress`
///   holds one, in the shared progress bar named `progress_label`, which
///   is never announced (decision 83) and hands focus to the heading when
///   it goes.
/// - **The facts**, a description list (`facts`), a value as its machine
///   wrote it in a `<bdi>` and a note beside it in Muted.
/// - **The menu**, while given: the caller's disclosure menu, the card's one
///   action, at its foot and its inline end.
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
    progress_label: String,
    #[prop(into)] progress: Signal<Option<backend::Progress>>,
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
                />
            }
        })
    };
    let list = move || {
        facts
            .get()
            .into_iter()
            .map(|fact| {
                view! {
                    <div class="flex flex-wrap gap-x-2">
                        <dt class="text-muted">{fact.term}</dt>
                        <dd class="m-0 [min-inline-size:0] wrap-anywhere">
                            {if fact.written {
                                written_view(fact.words)
                            } else {
                                time_view(fact.words, fact.time).into_any()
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
            <p class="m-0">{connection}</p>
            {bar}
            <dl class="flex flex-col gap-1 m-0">{list}</dl>
        </Card>
    }
}

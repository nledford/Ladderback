//! The card (components §4.5; DESIGN.md, The Summary Card Rule; §16,
//! decisions 175 and 189): the shared frame of a summary of one thing that
//! stands on its own, as a machine on the hub's dashboard does.

use std::sync::Arc;

use api::MsgArg;
use l10n::{Localizer, msg};
use lepticons_data::LucideGlyph;
use leptos::prelude::*;

use super::link::rules::{Destination, LinkPlacement};
use super::status_badge::rules::BadgeState;
use super::{Icon, Link, StatusBadge, TitleLevel};
use crate::repositories::{Run, runs};
use crate::routes::text_with;
use crate::variants::{Size, Tone};

/// A card's status (decision 189): its status badge, the state and its
/// words, and, while the thing needs attention, the sentences that say
/// why, each its own mark, none ranked over another (§16, decision 231).
/// The card draws both itself, so a caller can't put a tone, a second badge
/// or other words in their place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardStatus {
    pub badge: (BadgeState, String),
    pub attention: Vec<String>,
}

/// The card's frame: the page's color showing through, a 1px edge in Field
/// Edge with the small corner, and no shadow (the Flat Ledger Rule). Its
/// padding follows the window's width as a table's does (DESIGN.md,
/// Layout): 1rem, or a fortieth of the window where that is less, so at
/// 320 px with 200 % text its words keep the room they need (#1788). Its
/// parts stand on four rows, the title's, the status's, the body's and the
/// actions', which in a list of cards are the list's own
/// (`grid-template-rows: subgrid`), so each part starts at one height on
/// every card of a row whatever the parts above it hold. Its rows have no
/// gap: each part's own margin sets it off from the one before, so a row a
/// card leaves empty takes no room. Its one column is never wider than the
/// card, whatever a part's longest word: a part wraps inside it instead
/// (1.4.10).
pub(crate) const FRAME: &str = "grid grid-cols-[minmax(0,1fr)] grid-rows-subgrid row-span-4 gap-y-0 \
     [min-inline-size:0] m-0 p-[min(1rem,2.5vw)] border border-solid border-field-edge \
     rounded-(--radius-small)";

/// The title's row: the heading.
const TITLE: &str = "row-start-1 m-0";

/// The status's row, drawn empty on a card without one, so the rows after
/// it stay in their places.
const STATUS_ROW: &str = "row-start-2";

/// The status: its badge, then the attention mark under it, close under
/// the title, since the title and the status are one group (#1787).
const STATUS: &str = "flex flex-col items-start gap-2 mbs-2";

/// The body's row: the caller's parts, each a group of the card, in a
/// column set farther apart than the parts within a group (#1787), and as
/// far from the status above them.
const BODY: &str = "row-start-3 flex flex-col gap-4 mbs-4 [min-inline-size:0]";

/// The actions' row, at the card's foot, drawn empty on a card without
/// actions.
const ACTIONS_ROW: &str = "row-start-4";

/// The actions: their controls at the inline end, wrapping onto more lines
/// where the card is narrow (1.4.10), a group of their own, as far from the
/// body as its groups are from each other.
const ACTIONS: &str =
    "flex flex-wrap items-center justify-end gap-x-4 gap-y-2 mbs-4 [&:not(:has(*))]:hidden";

/// The classes of the list cards stand in: a grid of columns at least 18rem
/// wide, or the page's whole width where it is narrower, which wraps by its
/// own width (1.4.10). Its rows have no gap, so the rows of a card's parts
/// meet; each item's own margin ([`CARD_ITEM`]) sets a row of cards off from
/// the next, and the list takes the last one back.
pub(crate) const CARDS: &str = "grid grid-cols-[repeat(auto-fill,minmax(min(100%,18rem),1fr))] \
     gap-x-4 gap-y-0 mx-0 mbs-0 -mbe-4 p-0 list-none";

/// The classes of each item of the list ([`CARDS`]), which holds one card:
/// four of the list's rows, handed on to its card (`grid-template-rows:
/// subgrid`) through the item, which keeps its role as an item of a list
/// (never `display: contents`). Its margin under it is the gap to the next
/// row of cards.
pub(crate) const CARD_ITEM: &str = "grid grid-rows-subgrid row-span-4 mbe-4";

/// The attention mark (decision 189): "Needs attention:" in bold, then the
/// reason's sentence, one message with the reason in it (§8.4), after a
/// Warning icon a screen reader doesn't hear. Never color alone, never a
/// colored edge or fill.
fn attention_mark(localizer: &Localizer, reason: String) -> impl IntoView + use<> {
    // The catalog's words around the reason, the placeable it isolates, are
    // the mark's lead: in bold, whichever side of the reason a language puts
    // them.
    let words = text_with(
        localizer,
        msg::UI_CARD_ATTENTION,
        &[("reason", MsgArg::Text(reason))],
    );
    let lead = runs(&words)
        .into_iter()
        .map(|run| match run {
            Run::Words(words) => view! { <strong>{words.to_owned()}</strong> }.into_any(),
            Run::Placeable(reason) => reason.to_owned().into_any(),
        })
        .collect_view();
    // The icon at the small size, so a narrow card leaves "Needs attention:"
    // the room to stand whole beside it (#1788).
    view! {
        <p class="flex items-start gap-2 m-0">
            <Icon glyph=LucideGlyph::TriangleAlert tone=Tone::Warning size=Size::Small />
            <span>{lead}</span>
        </p>
    }
}

/// A card (§4.5, The Summary Card Rule, decision 189): an `<article>` named
/// by its title (`aria-labelledby`), a heading at `level`. Then, in this
/// order:
///
/// - **The title**, `heading`'s words: a [`Link`] standing alone to the
///   thing's own page while `to` names it, the card's first stop for Tab,
///   else plain words. A `heading_note` stands after them in the heading,
///   outside the link, in words in Slate Note under them, so it names the
///   card but not the link.
/// - **The status**, while given: the shared [`StatusBadge`], then, while
///   the thing needs attention, an attention mark for each reason.
/// - **The body**, `children`: what the card tells.
/// - **The actions**, while given: the caller's controls, then the
///   disclosure `menu`, always last, since its panel ends at its button's
///   end and grows toward the start; in a row at the card's foot and its
///   inline end.
///
/// It is never a control: never a link, a button or a stop for Tab, so a
/// keyboard user passes only through its title's link and the controls
/// inside it. Its heading takes focus from a script alone (`tabindex="-1"`),
/// as when a part of the card that held focus goes. It is flat: the page's
/// color inside a 1px Field Edge with the small corner, and no shadow. It
/// takes no tone and no size: a status is its badge's words. Cards stand in
/// a list the caller lays out with [`CARDS`], each in an item of
/// [`CARD_ITEM`], so their parts line up across a row.
///
/// What the caller owes WCAG 2.2 AA: a `heading_id` unique on the page, the
/// heading's level in the page's outline (1.3.1), and controls named by the
/// thing they act on (2.4.6).
#[component]
pub fn Card(
    localizer: Arc<Localizer>,
    heading_id: String,
    level: TitleLevel,
    #[prop(into)] heading: ViewFnOnce,
    #[prop(optional_no_strip)] heading_note: Option<String>,
    #[prop(optional_no_strip)] to: Option<Destination>,
    #[prop(optional, into)] status: Option<Signal<CardStatus>>,
    #[prop(optional_no_strip)] actions: Option<ViewFnOnce>,
    #[prop(optional_no_strip)] menu: Option<ViewFnOnce>,
    children: Children,
) -> impl IntoView {
    let labeled_by = heading_id.clone();
    let words = match to {
        Some(to) => view! {
            <Link to=to localizer=Arc::clone(&localizer) placement=LinkPlacement::Alone>
                {heading.run()}
            </Link>
        }
        .into_any(),
        None => heading.run().into_any(),
    };
    let note = heading_note.map(|note| {
        view! {
            " "
            <span class="block text-base font-normal text-muted">{note}</span>
        }
    });
    let title = match level {
        TitleLevel::Two => view! {
            <h2 id=heading_id class=TITLE tabindex="-1">
                {words}
                {note}
            </h2>
        }
        .into_any(),
        TitleLevel::Three => view! {
            <h3 id=heading_id class=TITLE tabindex="-1">
                {words}
                {note}
            </h3>
        }
        .into_any(),
    };
    let status = status.map(|status| {
        let mark = move || {
            status
                .with(|status| status.attention.clone())
                .into_iter()
                .map(|reason| attention_mark(&localizer, reason))
                .collect_view()
        };
        view! {
            <div class=STATUS>
                <p class="m-0 max-inline-full">
                    <StatusBadge
                        state=Signal::derive(move || status.with(|status| status.badge.0))
                        label=Signal::derive(move || status.with(|status| status.badge.1.clone()))
                    />
                </p>
                {mark}
            </div>
        }
        .into_any()
    });
    let actions = (actions.is_some() || menu.is_some()).then(|| {
        view! { <div class=ACTIONS>{actions.map(ViewFnOnce::run)} {menu.map(ViewFnOnce::run)}</div> }
            .into_any()
    });
    // Its parts and itself are erased (`into_any`), so a list of cards'
    // nested view types stays within the compiler's depth limit.
    view! {
        <article class=FRAME aria-labelledby=labeled_by>
            {title}
            <div class=STATUS_ROW>{status}</div>
            <div class=BODY>{children()}</div>
            <div class=ACTIONS_ROW>{actions}</div>
        </article>
    }
    .into_any()
}

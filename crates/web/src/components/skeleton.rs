use leptos::prelude::*;

use rules::Shape;

// What a skeleton draws, decided on the host; `Skeleton` is its glue.
pub(crate) mod rules;

/// A skeleton (§4.5): the still shape of content on its way, standing where
/// the content will, so the page doesn't jump when it arrives. Its `shape`
/// says what it stands for, lines of text or a block, sized from the
/// reader's text; [`rules`] decides the bars it draws. It has no tone (it is
/// not a status) and no size (it takes the content's).
///
/// It is hidden from a screen reader (`aria-hidden`), has no role and is
/// never a stop for Tab. It never moves, in any motion setting: it starts by
/// itself beside content the reader can use, may stay past 5 s on a slow
/// daemon, and nothing on the page could pause it (2.2.2).
///
/// What the caller owes, since the skeleton says nothing:
///
/// - **Words.** It is never a stand-in for words: the page says the wait in
///   words ("Loading…"), visible, on a line just before the region it stands
///   for and outside it, since a screen reader may leave a busy region
///   unread (§4.5).
/// - **Busy.** The region it stands for carries `aria-busy="true"` until the
///   content arrives.
/// - **Arrival.** The content takes its place without moving focus and
///   without an announcement of its own: the announcer stays the page's.
#[component]
pub fn Skeleton(shape: Shape) -> impl IntoView {
    view! {
        <span class=shape.class() aria-hidden="true">
            {shape
                .bars()
                .into_iter()
                .map(|bar| {
                    // Style properties, which the page's content security
                    // policy allows (§10.1), not a `style` attribute, which it
                    // refuses.
                    view! {
                        <span
                            class=rules::BAR
                            style:inline-size=bar.inline
                            style:block-size=bar.block
                        ></span>
                    }
                })
                .collect_view()}
        </span>
    }
    .into_any()
}

/// A still card (§4.5, decision 189): the skeleton of a card on its way,
/// in the card's own frame, its title's line, its status badge and its
/// facts each on the card's row, so it stands in an item of the cards' grid
/// (`CARD_ITEM`) where the card will, as wide as it and its parts where the
/// card's start. [`rules::CardShape`] decides its parts. Hidden from a
/// screen reader as a whole, with no role and no heading, and never a stop
/// for Tab; the caller owes it the words, the busy region and the arrival,
/// as for any skeleton.
#[component]
pub fn CardSkeleton(card: rules::CardShape) -> impl IntoView {
    view! {
        <div class=super::card::FRAME aria-hidden="true">
            <div class=rules::CARD_TITLE>
                <Skeleton shape=card.title />
            </div>
            <div class=rules::CARD_STATUS>
                <Skeleton shape=card.badge />
            </div>
            <div class=rules::CARD_BODY>
                <Skeleton shape=card.facts />
            </div>
        </div>
    }
}

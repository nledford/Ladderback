//! The gallery's card demo (technical design §4.5, "Tests").

use std::sync::Arc;

use l10n::{Localizer, msg};
use leptos::prelude::*;

use super::DemoHeading;
use crate::components::button::{Appearance, Content};
use crate::components::card::{CARD_ITEM, CARDS};
use crate::components::link::rules::{Destination, Matching};
use crate::components::status_badge::rules::BadgeState;
use crate::components::{Button, Card, CardStatus, DisclosureMenu, TitleLevel};
use crate::text;

/// The card's demo (`#card-demo`): three cards in the list cards stand in,
/// their parts lined up across the row. One of words alone, its status a
/// Succeeded badge, with no link and no actions, so Tab passes it by; one
/// whose title is a link to the start page, whose Failed badge has the
/// attention mark after it, and whose actions, a button and then a
/// disclosure menu, which ends them, follow its words: its link and its
/// actions are the card's only stops for Tab; and one at level 2, as the
/// dashboard's cards are, its title larger, with a badge of longer words
/// (#1791).
#[component]
pub(super) fn CardDemo(localizer: Arc<Localizer>) -> impl IntoView {
    let t = |id| text(&localizer, id);
    let heading = t(msg::UI_GALLERY_CARD_HEADING);
    let (plain, plain_words) = (
        t(msg::UI_GALLERY_CARD_PLAIN),
        t(msg::UI_GALLERY_CARD_PLAIN_WORDS),
    );
    let (controls, controls_words) = (
        t(msg::UI_GALLERY_CARD_CONTROLS),
        t(msg::UI_GALLERY_CARD_CONTROLS_WORDS),
    );
    let plain_status = CardStatus {
        badge: (BadgeState::Succeeded, t(msg::UI_STATUS_SUCCEEDED)),
        attention: Vec::new(),
    };
    let controls_status = CardStatus {
        badge: (BadgeState::Failed, t(msg::UI_STATUS_FAILED)),
        attention: vec![t(msg::UI_GALLERY_CARD_ATTENTION)],
    };
    let (level_two, level_two_words) = (
        t(msg::UI_GALLERY_CARD_LEVEL_TWO),
        t(msg::UI_GALLERY_CARD_LEVEL_TWO_WORDS),
    );
    let level_two_status = CardStatus {
        badge: (
            BadgeState::SucceededWithWarnings,
            t(msg::UI_STATUS_SUCCEEDED_WITH_WARNINGS),
        ),
        attention: Vec::new(),
    };
    let action = t(msg::UI_GALLERY_CARD_ACTION);
    let (menu_label, menu_row) = (
        t(msg::UI_GALLERY_CARD_MENU),
        t(msg::UI_GALLERY_CARD_MENU_ROW),
    );
    let actions = ViewFnOnce::from(move || {
        view! { <Button content=Content::Text(action.into()) /> }
    });
    let menu = ViewFnOnce::from(move || {
        view! {
            <DisclosureMenu label=menu_label panel_id="card-demo-menu".to_owned() current=false>
                <ul>
                    <li class="px-2">
                        <Button
                            content=Content::Text(menu_row.into())
                            appearance=Appearance::Ghost
                        />
                    </li>
                </ul>
            </DisclosureMenu>
        }
    });
    view! {
        <section id="card-demo">
            <DemoHeading text=heading />
            <ul class=CARDS role="list">
                <li class=CARD_ITEM>
                    <Card
                        localizer=Arc::clone(&localizer)
                        heading_id="card-demo-plain".to_owned()
                        level=TitleLevel::Three
                        heading=move || plain
                        status=Signal::stored(plain_status)
                    >
                        <p class="m-0">{plain_words}</p>
                    </Card>
                </li>
                <li class=CARD_ITEM>
                    <Card
                        localizer=Arc::clone(&localizer)
                        heading_id="card-demo-controls".to_owned()
                        level=TitleLevel::Three
                        heading=move || controls
                        to=Destination::route("/", Matching::Exact)
                        status=Signal::stored(controls_status)
                        actions=Some(actions)
                        menu=Some(menu)
                    >
                        <p class="m-0">{controls_words}</p>
                    </Card>
                </li>
                <li class=CARD_ITEM>
                    <Card
                        localizer=Arc::clone(&localizer)
                        heading_id="card-demo-level-two".to_owned()
                        level=TitleLevel::Two
                        heading=move || level_two
                        status=Signal::stored(level_two_status)
                    >
                        <p class="m-0">{level_two_words}</p>
                    </Card>
                </li>
            </ul>
        </section>
    }
}

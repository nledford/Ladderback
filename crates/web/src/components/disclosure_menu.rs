//! The disclosure menu (components §4.5): a button that shows and hides a
//! panel of links under it, or over it near the window's foot. [`rules`]
//! decides when it opens and closes and where, host-tested; this module is
//! the glue that draws it.

use leptos::html;
use leptos::prelude::*;
use leptos::wasm_bindgen::JsCast;

use super::{Icon, Spinner};
use crate::components::button::rules::{takes_press, unavailable};
use crate::components::spinner::rules::LabelShown;
use crate::variants::Tone;
use rules::{Choice, FocusMoved, Trailing};

// When the menu opens and closes and what its button tells, decided on the
// host; `DisclosureMenu` is its glue.
pub(crate) mod rules;

/// A disclosure menu (§4.5, decision 152): a native `<button>` whose words
/// are `label`, then a chevron, and under it a panel holding `children`, the
/// rows: links, and buttons where a row does something (Sign out). Not
/// ARIA's `menu` role, which is for an application's commands and makes a
/// screen reader treat links as menu items: its rows are links and buttons
/// Tab reaches in order, with no arrow keys of their own.
///
/// - **The button** says whether the panel shows (`aria-expanded`) and names
///   it (`aria-controls`, `panel_id`). It looks like the links beside it:
///   the text's color, no box, the underline under the pointer. A press, or
///   Enter or Space, shows the panel; the pointer resting on it never does.
///   While `current` holds, the page the reader is on is one of the panel's,
///   so the button carries `aria-current="true"` and is drawn as a current
///   link is, bold with a 3px bar at its inline start: where the reader is
///   shows with the panel closed.
/// - **The panel** stands under the button, its inline end at the button's,
///   in the page's color with an edge in `--field-edge` and the small radius,
///   as wide as its longest row up to 22rem, never wider than the window
///   less 2rem nor past the window's inline start (1.4.10). Where it would
///   run past the window's foot and fits over the button, it stands there
///   instead, chosen as it opens. It
///   covers what lies under it, so it closes whenever focus moves out of the
///   menu (2.4.11); focus is never kept in it.
/// - **It closes** on Escape, which returns focus to the button; on a row's
///   link chosen; on a row's button pressed, which returns focus to the
///   button, as a menu button's item does; on focus moving to an element
///   outside it; and on a press of the pointer outside it. Escape does
///   nothing while the button isn't drawn: a page may show the panel's
///   rows in a menu of its own and hide the button, as the header's
///   hamburger panel does below 58rem
///   (`style.css`), and that menu's Escape is then its own.
/// - **Busy**, while `busy` holds, as a busy [`super::Button`] is: at work
///   for a row pressed, as the hub card's Back up menu is while a start is
///   on its way (#1953). Its button is unavailable (`aria-disabled="true"`,
///   never `disabled`), still in the Tab order, and a press doesn't show
///   the panel; a spinner a screen reader skips stands in its chevron's
///   place, and the button keeps its name.
/// - **Described**, while `described_by` names the ids of what describes
///   it (`aria-describedby`), such as what the page says of a row's press.
///
/// What the caller owes WCAG 2.2 AA, since the menu does none of it:
///
/// - **A `label` that names the group of rows** (2.4.6), the same whether
///   the panel shows or not.
/// - **A `panel_id` unique on the page**, which `aria-controls` names.
/// - **Announcing the end of a busy menu's work (4.1.3)**: the menu is no
///   live region, so the page says how the work ended through the
///   announcer, once for each press. The wait itself shows through the
///   unavailable button, which keeps focus, so it needs no announcement.
#[component]
pub fn DisclosureMenu(
    label: String,
    panel_id: String,
    #[prop(into)] current: Signal<bool>,
    #[prop(optional, into)] busy: Signal<bool>,
    #[prop(optional, into)] described_by: Signal<Option<String>>,
    children: Children,
) -> impl IntoView {
    let open = RwSignal::new(false);
    let side = RwSignal::new(rules::Side::Below);
    let root = NodeRef::<html::Div>::new();
    let button = NodeRef::<html::Button>::new();
    let panel = NodeRef::<html::Div>::new();
    let spinner_label = Signal::stored(label.clone());

    // The button pressed: as the panel opens, its width is capped at its
    // room toward the inline start, measured from the button, and it stands
    // under the button; once it is drawn there, its side is chosen from
    // what it measures, before the frame is painted. A busy button takes no
    // press, as a busy Button doesn't.
    let on_click = move |_| {
        if !takes_press(false, busy.get_untracked()) {
            return;
        }
        let opens = rules::toggled(open.get_untracked());
        if opens {
            if let (Some(button), Some(panel)) = (button.get_untracked(), panel.get_untracked()) {
                cap_width(&button, &panel);
            }
            side.set(rules::Side::Below);
            request_animation_frame(move || {
                let measured = button
                    .try_get_untracked()
                    .flatten()
                    .zip(panel.try_get_untracked().flatten())
                    .and_then(|(button, panel)| placement(&button, &panel));
                if let Some(at) = measured {
                    let _ = side.try_set(rules::side(at));
                }
            });
        }
        open.set(opens);
    };

    // Escape closes the panel and returns focus to the button, while the
    // button is drawn: a `display: none` box has no size.
    let on_keydown = move |event: web_sys::KeyboardEvent| {
        let drawn = button.get_untracked().is_some_and(|button| {
            let rect = button.get_bounding_client_rect();
            rules::is_drawn(rect.width(), rect.height())
        });
        if rules::escape_closes(open.get_untracked(), &event.key(), drawn) {
            open.set(false);
            if let Some(button) = button.get_untracked() {
                // A failed focus leaves focus where it was.
                let _ = button.focus();
            }
        }
    };
    // Focus leaving an element of the menu: inside it, outside it, or to
    // nothing at all.
    let on_focusout = move |event: web_sys::FocusEvent| {
        let moved = match event
            .related_target()
            .and_then(|target| target.dyn_into::<web_sys::Node>().ok())
        {
            None => FocusMoved::Nowhere,
            Some(target) => {
                let inside = root
                    .get_untracked()
                    .is_some_and(|root| root.contains(Some(&target)));
                if inside {
                    FocusMoved::Inside
                } else {
                    FocusMoved::Outside
                }
            }
        };
        if rules::closes_when_focus_moves(open.get_untracked(), moved) {
            open.set(false);
        }
    };
    // A press of the pointer anywhere on the page: outside the menu it
    // closes it, as focus moving there would.
    let pressed = window_event_listener(leptos::ev::pointerdown, move |event| {
        let inside = event
            .target()
            .and_then(|target| target.dyn_into::<web_sys::Node>().ok())
            .is_some_and(|target| {
                root.get_untracked()
                    .is_some_and(|root| root.contains(Some(&target)))
            });
        if rules::closes_on_press(open.get_untracked(), inside) {
            open.set(false);
        }
    });
    on_cleanup(move || pressed.remove());
    // A row's link chosen closes the panel, the current page's too, which
    // changes no route: focus then goes back to the button, since no page's
    // heading takes it and the link it was on is no longer drawn. A row's
    // button pressed closes it too, and focus goes back to the button: its
    // action stays on the page, and the row it was on is no longer drawn.
    let on_panel_click = move |event: web_sys::MouseEvent| {
        let row = event
            .target()
            .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
            .and_then(|target| target.closest("a, button").ok().flatten());
        if let Some(row) = row {
            let current = row.get_attribute("aria-current");
            let choice = if row.tag_name().eq_ignore_ascii_case("a") {
                Choice::Link {
                    current: current.as_deref(),
                }
            } else {
                Choice::Button
            };
            open.set(false);
            if rules::focus_returns_on_choice(choice)
                && let Some(button) = button.get_untracked()
            {
                // A failed focus leaves focus where it was.
                let _ = button.focus();
            }
        }
    };

    view! {
        <div
            class="disclosure-menu relative"
            node_ref=root
            on:keydown=on_keydown
            on:focusout=on_focusout
        >
            <button
                type="button"
                class=rules::BUTTON
                node_ref=button
                aria-expanded=move || if open.get() { "true" } else { "false" }
                aria-controls=panel_id.clone()
                aria-current=move || rules::current(current.get())
                aria-describedby=move || described_by.get()
                aria-disabled=move || unavailable(false, busy.get())
                on:click=on_click
            >
                {label}
                {move || match rules::trailing(open.get(), busy.get()) {
                    Trailing::Chevron(glyph) => view! { <Icon glyph=glyph /> }.into_any(),
                    Trailing::Spinner => {
                        // The button keeps its name: the spinner, named by the
                        // same words, is hidden from a screen reader with all it
                        // holds.
                        view! {
                            <span class="button-spinner inline-flex" aria-hidden="true">
                                <Spinner
                                    shown=LabelShown::Hidden
                                    tone=Tone::Inherit
                                    label=spinner_label
                                />
                            </span>
                        }
                            .into_any()
                    }
                }}
            </button>
            <div
                id=panel_id
                class=move || rules::panel_class(open.get(), side.get())
                node_ref=panel
                on:click=on_panel_click
            >
                {children()}
            </div>
        </div>
    }
}

/// Caps the panel's width at its room toward the inline start from
/// `button`'s inline end, as `--disclosure-menu-room` ([`rules::room_cap`]),
/// through the style object, which the page's content security policy
/// allows where a `style` attribute is refused. Nothing where the page
/// can't be measured.
fn cap_width(button: &web_sys::Element, panel: &web_sys::HtmlElement) {
    let window = window();
    let Some(root) = window
        .document()
        .and_then(|document| document.document_element())
    else {
        return;
    };
    let Ok(Some(computed)) = window.get_computed_style(button) else {
        return;
    };
    let direction =
        l10n::Direction::of_computed(&computed.get_property_value("direction").unwrap_or_default());
    let rect = button.get_bounding_client_rect();
    let room = rules::room_toward_start(
        direction,
        rect.left(),
        rect.right(),
        f64::from(root.client_width()),
    );
    // An element's own style is never read-only, so this doesn't fail.
    let _ = panel
        .style()
        .set_property("--disclosure-menu-room", &rules::room_cap(room));
}

/// What the open panel's side is chosen from ([`rules::Placement`]),
/// measured with it drawn under `button`; none where the page can't be
/// measured.
fn placement(button: &web_sys::Element, panel: &web_sys::Element) -> Option<rules::Placement> {
    let root = window().document()?.document_element()?;
    let button = button.get_bounding_client_rect();
    Some(rules::Placement {
        button_top: button.top(),
        button_foot: button.bottom(),
        panel_foot: panel.get_bounding_client_rect().bottom(),
        window_height: f64::from(root.client_height()),
    })
}

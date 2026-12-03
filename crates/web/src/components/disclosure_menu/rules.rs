//! What the disclosure menu decides (components §4.5): when its panel shows
//! and when it closes again, the chevron its button shows, and whether its
//! button marks the current page's group. Decided here and tested on the
//! host; `components/disclosure_menu.rs`'s `DisclosureMenu` is the glue.

use l10n::Direction;
use lepticons_data::LucideGlyph;

/// Where focus went as it left an element of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FocusMoved {
    /// To another element of the menu: its button, a row of its panel.
    Inside,
    /// To an element outside the menu.
    Outside,
    /// To no element: a press on something that takes no focus, or one
    /// in a browser that doesn't focus what it presses, as WebKit doesn't
    /// a link or a button. A press outside closes the menu on its own
    /// ([`closes_on_press`]); a press inside must still reach its row.
    Nowhere,
}

/// Whether the panel shows once the button is pressed, given whether it
/// showed before.
pub(crate) fn toggled(open: bool) -> bool {
    !open
}

/// What follows the button's words: its chevron, or, while the menu is
/// busy, a spinner in its place, as a busy button's spinner takes its
/// icon's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trailing {
    Chevron(LucideGlyph),
    Spinner,
}

/// What follows the button's words, given whether the panel shows and
/// whether the menu is busy: the spinner while it is, else the chevron.
pub(crate) fn trailing(open: bool, busy: bool) -> Trailing {
    if busy {
        Trailing::Spinner
    } else {
        Trailing::Chevron(chevron(open))
    }
}

/// The chevron after the button's words: down while the panel is hidden,
/// up while it shows, as a table's Columns button's.
pub(crate) fn chevron(open: bool) -> LucideGlyph {
    if open {
        LucideGlyph::ChevronUp
    } else {
        LucideGlyph::ChevronDown
    }
}

/// Whether a key pressed in the menu closes it and returns focus to its
/// button: Escape, only while the panel shows and only while the button is
/// drawn. A page may leave the button undrawn and the panel's rows shown
/// in a menu of its own, as the header's hamburger does below its
/// breakpoint; that menu's Escape is then its own.
pub(crate) fn escape_closes(open: bool, key: &str, button_drawn: bool) -> bool {
    open && key == "Escape" && button_drawn
}

/// Whether focus leaving an element of the menu closes it: only to an
/// element outside, so the panel never covers what focus moved to (2.4.11)
/// and focus is never kept in it.
pub(crate) fn closes_when_focus_moves(open: bool, moved: FocusMoved) -> bool {
    open && moved == FocusMoved::Outside
}

/// Whether a press of the pointer closes the menu: one outside it, while it
/// is open.
pub(crate) fn closes_on_press(open: bool, inside: bool) -> bool {
    open && !inside
}

/// A row the reader chose in the panel: a link, with its `aria-current`,
/// or a button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice<'a> {
    Link { current: Option<&'a str> },
    Button,
}

/// Whether focus goes back to the button once a row is chosen, which
/// closes the panel either way. For a link, only the current page's, which
/// changes no route, so no page's heading takes focus and the link it was
/// on is no longer drawn (2.4.3); any other link's route change moves focus
/// to the new page's heading, as every link's does. For a button, always:
/// it acts on the page, which stays, and the button it was is no longer
/// drawn, as a menu button's item returns focus to its button.
pub(crate) fn focus_returns_on_choice(choice: Choice<'_>) -> bool {
    match choice {
        Choice::Link { current } => current == Some("page"),
        Choice::Button => true,
    }
}

/// The button's `aria-current`: `true` while the page the reader is on is
/// one of the panel's, so the closed menu still says where the reader is.
pub(crate) fn current(group_holds_page: bool) -> Option<&'static str> {
    group_holds_page.then_some("true")
}

/// Whether a box of this size is drawn: a `display: none` box has none.
/// The glue reads the button's box and asks this, so the decision is the
/// host's and the glue only reads the DOM.
pub(crate) fn is_drawn(width: f64, height: f64) -> bool {
    width > 0.0 && height > 0.0
}

/// Which side of its button the open panel stands on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Side {
    /// Under the button, where it opens first.
    #[default]
    Below,
    /// Over the button, where the window has more room for it.
    Above,
}

/// What the open panel's side is chosen from, measured with the panel
/// under its button: in CSS pixels from the window's top, the button's top
/// and foot and the panel's foot, and the window's height without its
/// scroll bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placement {
    pub(crate) button_top: f64,
    pub(crate) button_foot: f64,
    pub(crate) panel_foot: f64,
    pub(crate) window_height: f64,
}

/// The side the open panel stands on: under its button while it fits
/// there, and over it where it doesn't and fits over it, as a menu at the
/// window's foot does. A panel that fits neither side stays under its
/// button: its first row stays beside the button, where over it the rows
/// it starts with would be above the window, and the page scrolls on to
/// the rest.
pub(crate) fn side(at: Placement) -> Side {
    let needed = at.panel_foot - at.button_foot;
    let below = at.window_height - at.button_foot;
    if needed > below && needed <= at.button_top {
        Side::Above
    } else {
        Side::Below
    }
}

/// The room the panel has toward its inline start, in CSS pixels: from the
/// button's inline end, where the panel's end stands, to the window's
/// inline start, given the button's box (its `left` and `right` from the
/// window's left edge), the window's width without its scroll bar and the
/// direction the menu's text runs.
pub(crate) fn room_toward_start(
    direction: Direction,
    left: f64,
    right: f64,
    window_width: f64,
) -> f64 {
    match direction {
        Direction::Ltr => right,
        Direction::Rtl => window_width - left,
    }
}

/// The cap on the panel's width once it has `room` toward its inline
/// start, as its `--disclosure-menu-room`: the room less the page's 1rem
/// margin, so it never runs past the window's inline start, wherever its
/// button stands.
pub(crate) fn room_cap(room: f64) -> String {
    format!("calc({room}px - 1rem)")
}

/// The button's classes, in Tailwind utilities (decision 117), logical ones
/// only: a native button drawn as the links beside it are, in the text's
/// color with no box, its words then its chevron, underlined under the
/// pointer as a link standing alone is. While busy (`aria-disabled`), it
/// takes no press, so, as a busy button, it has no underline under the
/// pointer and the cursor says so. While its group holds the page
/// (`aria-current`), a 3px bar in the text's color at its inline start, its
/// words kept where they were, and bold (`style.css`, since the base rule
/// gives every button the font of the text around it).
pub(crate) const BUTTON: &str = "disclosure-menu-button inline-flex items-center gap-1 m-0 \
     px-2 py-1 border-0 bg-transparent text-inherit cursor-pointer \
     aria-disabled:cursor-not-allowed not-aria-disabled:hover:underline \
     decoration-(length:--link-underline-hover) \
     underline-offset-(--link-underline-offset) aria-[current=true]:border-s-3 \
     aria-[current=true]:border-fg aria-[current=true]:ps-[calc(0.5rem-3px)]";

/// The panel's classes, the same open or not but for the last.
macro_rules! panel {
    ($state:literal) => {
        concat!(
            "disclosure-menu-panel absolute inset-e-0 z-10 bg-bg border \
             border-solid border-field-edge rounded-(--radius-small) [inline-size:max-content] \
             [min-inline-size:min(max(100%,12rem),100vw-2rem,var(--disclosure-menu-room))] \
             [max-inline-size:min(22rem,100vw-2rem,var(--disclosure-menu-room))] py-1 \
             [&_ul]:m-0 [&_ul]:p-0 [&_ul]:list-none [&_a]:flex [&_a]:items-center [&_a]:min-h-11 \
             [&_a]:px-4 ",
            $state
        )
    };
}

/// The panel's classes: on `side` of the button, its inline end at the
/// button's, over what lies there; the page's color inside an edge in
/// `--field-edge` with the small radius (Flat Ledger: no shadow). As wide as
/// its longest row, at least as its button and 12rem, at most 22rem, beyond
/// which its rows wrap; never wider than the window less the page's 1rem
/// margins (1.4.10), nor than its room toward the inline start less one
/// ([`room_cap`]). Its rows, the links of a list, are blocks 2.75rem tall
/// with 1rem of inline padding. Hidden until the button shows it, from a
/// screen reader too (`hidden`, a `display: none` a page's own rules may
/// override where it shows the rows without the button, as the header's
/// hamburger panel does).
pub(crate) fn panel_class(open: bool, side: Side) -> &'static str {
    match (open, side) {
        (false, _) => panel!("hidden"),
        (true, Side::Below) => panel!("block top-full mt-1"),
        (true, Side::Above) => panel!("block bottom-full mb-1"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_shows_what_was_hidden_and_hides_what_was_shown() {
        assert!(toggled(false));
        assert!(!toggled(true));
    }

    /// A busy menu's spinner takes its chevron's place, open or not; an
    /// idle one shows its chevron.
    #[test]
    fn a_busy_menus_spinner_takes_its_chevrons_place() {
        assert_eq!(trailing(false, true), Trailing::Spinner);
        assert_eq!(trailing(true, true), Trailing::Spinner);
        assert_eq!(
            trailing(false, false),
            Trailing::Chevron(LucideGlyph::ChevronDown)
        );
        assert_eq!(
            trailing(true, false),
            Trailing::Chevron(LucideGlyph::ChevronUp)
        );
    }

    #[test]
    fn the_chevron_points_down_while_the_panel_is_hidden_and_up_while_it_shows() {
        assert_eq!(chevron(false), LucideGlyph::ChevronDown);
        assert_eq!(chevron(true), LucideGlyph::ChevronUp);
    }

    #[test]
    fn escape_closes_the_menu_only_while_it_shows_and_its_button_is_drawn() {
        assert!(escape_closes(true, "Escape", true));
        for (open, key, drawn) in [
            (false, "Escape", true),
            (true, "Enter", true),
            (true, "Tab", true),
            (true, "escape", true),
            // The rows shown in another menu, the button undrawn: that
            // menu's Escape is its own.
            (true, "Escape", false),
            (false, "Escape", false),
        ] {
            assert!(
                !escape_closes(open, key, drawn),
                "open {open}, key {key}, button drawn {drawn}"
            );
        }
    }

    #[test]
    fn focus_moving_outside_closes_the_menu_and_focus_moving_inside_or_nowhere_does_not() {
        assert!(closes_when_focus_moves(true, FocusMoved::Outside));
        for (open, moved) in [
            (true, FocusMoved::Inside),
            (true, FocusMoved::Nowhere),
            (false, FocusMoved::Outside),
            (false, FocusMoved::Inside),
            (false, FocusMoved::Nowhere),
        ] {
            assert!(
                !closes_when_focus_moves(open, moved),
                "open {open}, moved {moved:?}"
            );
        }
    }

    #[test]
    fn a_press_outside_the_open_menu_closes_it_and_a_press_inside_does_not() {
        assert!(closes_on_press(true, false));
        assert!(!closes_on_press(true, true));
        assert!(!closes_on_press(false, false));
        assert!(!closes_on_press(false, true));
    }

    #[test]
    fn the_button_is_current_only_while_its_group_holds_the_page() {
        assert_eq!(current(true), Some("true"));
        assert_eq!(current(false), None);
    }

    #[test]
    fn choosing_the_current_pages_link_returns_focus_to_the_button() {
        let link = |current| Choice::Link { current };
        assert!(focus_returns_on_choice(link(Some("page"))));
        assert!(!focus_returns_on_choice(link(None)));
        assert!(!focus_returns_on_choice(link(Some("true"))));
    }

    #[test]
    fn pressing_a_rows_button_returns_focus_to_the_menus_button() {
        assert!(focus_returns_on_choice(Choice::Button));
    }

    #[test]
    fn the_panel_is_hidden_until_the_button_shows_it() {
        for side in [Side::Below, Side::Above] {
            let has =
                |open: bool, class: &str| panel_class(open, side).split(' ').any(|c| c == class);
            assert!(has(false, "hidden"), "{side:?}");
            assert!(!has(true, "hidden"), "{side:?}");
            assert!(has(true, "disclosure-menu-panel"), "{side:?}");
            assert!(has(false, "disclosure-menu-panel"), "{side:?}");
        }
    }

    #[test]
    fn a_box_is_drawn_only_with_a_width_and_a_height() {
        assert!(is_drawn(1.0, 1.0));
        assert!(is_drawn(0.5, 0.5));
        for (width, height) in [(0.0, 48.0), (48.0, 0.0), (0.0, 0.0), (-1.0, 48.0)] {
            assert!(!is_drawn(width, height), "{width} by {height}");
        }
    }

    /// A placement with the button 40px tall at `button_top` in a window
    /// 600px tall and a panel `panel` tall from its button's foot.
    fn placed(button_top: f64, panel: f64) -> Placement {
        Placement {
            button_top,
            button_foot: button_top + 40.0,
            panel_foot: button_top + 40.0 + panel,
            window_height: 600.0,
        }
    }

    #[test]
    fn the_panel_opens_under_its_button_while_it_fits_there() {
        // 300px under the button, 260px over it.
        assert_eq!(side(placed(260.0, 100.0)), Side::Below);
        // 260px under it, 300px over it: exactly to the window's foot.
        assert_eq!(side(placed(300.0, 260.0)), Side::Below);
        // 60px under it, 500px over it.
        assert_eq!(side(placed(500.0, 60.0)), Side::Below);
    }

    #[test]
    fn a_panel_past_the_windows_foot_opens_over_its_button_where_it_fits_there() {
        // 60px under the button, 500px over it.
        assert_eq!(side(placed(500.0, 61.0)), Side::Above);
        // Exactly to the window's top.
        assert_eq!(side(placed(500.0, 500.0)), Side::Above);
    }

    #[test]
    fn a_panel_that_fits_neither_side_stays_under_its_button_whichever_has_more_room() {
        // 60px under the button, 500px over it.
        assert_eq!(side(placed(500.0, 501.0)), Side::Below);
        // 380px under it, 180px over it.
        assert_eq!(side(placed(180.0, 400.0)), Side::Below);
    }

    #[test]
    fn with_equal_room_on_each_side_the_panel_stays_under_its_button() {
        // 280px each side: it fits, then fits neither.
        assert_eq!(side(placed(280.0, 280.0)), Side::Below);
        assert_eq!(side(placed(280.0, 281.0)), Side::Below);
    }

    #[test]
    fn the_room_toward_the_inline_start_runs_from_the_buttons_end_to_the_windows_start() {
        // A button from 200px to 300px in a window 1000px wide.
        assert!(
            (room_toward_start(Direction::Ltr, 200.0, 300.0, 1000.0) - 300.0).abs() < f64::EPSILON
        );
        assert!(
            (room_toward_start(Direction::Rtl, 200.0, 300.0, 1000.0) - 800.0).abs() < f64::EPSILON
        );
    }

    #[test]
    fn the_panels_width_is_capped_at_its_room_less_the_pages_margin() {
        assert_eq!(room_cap(288.5), "calc(288.5px - 1rem)");
    }
}

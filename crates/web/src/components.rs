//! The shared component set (technical design §4.5): native HTML first, each
//! component shown in the gallery with demo state (loading, empty, error,
//! success) and driven by keyboard-only journeys.
//!
//! Native elements carry the accessibility work: `<dialog>` with `showModal`
//! traps focus and returns it on close, table headers `scope` their columns,
//! and `aria-describedby` ties a form field's error to its input. The
//! announcer ([`crate::live`]) speaks what §4.5 says is spoken, and nothing
//! else: a progress bar's value is never announced.

use std::rc::Rc;
use std::sync::Arc;

use l10n::Localizer;
use leptos::prelude::*;
use leptos::wasm_bindgen::closure::Closure;
use leptos::wasm_bindgen::{JsCast, JsValue};

use crate::announcer::Politeness;
use crate::focus::{FocusWrap, focus_wrap};
use crate::live::{reply, say};
use crate::repositories::{CellRun, Sentence, address_parts, cell_runs, prose_direction};
use alert::rules::AlertTone;
use skeleton::CardSkeleton;
use skeleton::rules::{Awaited, Layout, Load, NOT_YET, Reveal, Timer};

pub(crate) mod alert;
pub(crate) mod badge;
pub(crate) mod banner;
pub(crate) mod button;
pub(crate) mod card;
mod checkbox;
pub(crate) mod disclosure_menu;
mod error_summary;
pub(crate) mod fingerprint;
mod footer;
pub(crate) mod icon;
pub(crate) mod link;
pub(crate) mod machine_card;
mod modal_dialog;
pub(crate) mod navigation_bar;
mod pause_updates;
mod progress;
mod radio_group;
mod review_dialog;
pub(crate) mod skeleton;
pub(crate) mod spinner;
pub(crate) mod status_badge;
mod step_up_field;
pub(crate) mod steps;
pub(crate) mod table;
pub(crate) mod tabs;
pub(crate) mod text_field;
pub(crate) mod time_text;
mod toast;
pub(crate) mod tooltip;
pub(crate) mod tree;

pub use alert::{Alert, Dismissal};
pub use badge::Badge;
pub use banner::{Banner, BannerDismissal};
pub use button::Button;
pub use card::{Card, CardStatus};
pub use checkbox::Checkbox;
pub use disclosure_menu::DisclosureMenu;
pub(crate) use error_summary::{ErrorSummary, SummaryItem};
pub use fingerprint::Fingerprint;
pub use footer::Footer;
pub use icon::Icon;
pub use link::Link;
pub use machine_card::{CardFact, FactValue, MachineCard};
pub use modal_dialog::{ModalDialog, TitleLevel};
pub use navigation_bar::{NavigationBar, NavigationPage};
pub(crate) use pause_updates::PauseUpdates;
pub use progress::Progress;
pub use radio_group::{LabelLanguage, RadioGroup};
pub use review_dialog::{Confirmation, ReviewDialog, Working};
pub use skeleton::Skeleton;
pub use spinner::Spinner;
pub use status_badge::StatusBadge;
pub use step_up_field::{StepUp, StepUpField};
pub(crate) use step_up_field::{point_at_refusal, show_answer};
pub use steps::{Reached, Steps, StepsName};
pub use table::{
    Align, ChangeMarks, Column, ColumnsChoice, Cue, Footer, MarkAllSeen, Name, RowNote, Sentences,
    Sort, SortKey, State, Table,
};
pub use tabs::{Tab, Tabs};
pub use text_field::TextField;
pub use time_text::TimeText;
pub use toast::{Toast, ToastTone, Toasts};
pub use tooltip::{Tip, Tooltip};
pub(crate) use tree::{FolderLoader, FolderPage, Tree};

/// A row of actions, in Tailwind utilities (decision 117), logical ones
/// only: its buttons, and any text field, half a rem apart in a row that
/// wraps on a small screen, so each stands apart from the next and none
/// leaves the screen. The row stretches its items, so a button keeps its
/// own height, centered on the row. A row that holds a text field lines its
/// items up at their foot instead, so the field's box and a button of its
/// size stand level, the label above; that field grows from 12rem up to
/// 32rem, without the rem above and below a field takes elsewhere.
pub const ACTIONS: &str = "actions flex flex-wrap gap-2 [&>.button]:self-center \
    has-[>.text-field]:items-end has-[>.text-field]:[&>.button]:self-auto \
    [&>.text-field]:flex-[1_1_12rem] [&>.text-field]:max-inline-[32rem] [&>.text-field]:my-0";

/// Wraps Tab focus from the dialog's last focusable back to its first (and
/// Shift-Tab from the first to the last), keeping keyboard focus inside the
/// open dialog however the Tab key was pressed. The wrap decision is
/// [`crate::focus::focus_wrap`], tested there; this is the DOM glue.
pub(crate) fn trap_focus(dialog: &NodeRef<leptos::html::Dialog>, event: &web_sys::KeyboardEvent) {
    let Some(element) = dialog.get() else {
        return;
    };
    let Ok(focusables) = element
        .unchecked_ref::<web_sys::Element>()
        .query_selector_all(
            "button:not([disabled]), a[href], input:not([disabled]), \
         select:not([disabled]), textarea:not([disabled]), \
         [tabindex]:not([tabindex=\"-1\"])",
        )
    else {
        return;
    };
    let first = focusables.item(0);
    let last = focusables
        .length()
        .checked_sub(1)
        .and_then(|i| focusables.item(i));
    let active = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.active_element());
    let Some((active, first, last)) = active.zip(first).zip(last).map(|((a, f), l)| (a, f, l))
    else {
        return;
    };
    let single = first.is_same_node(Some(&last));
    let on_last = active.is_same_node(Some(&last));
    let on_first = active.is_same_node(Some(&first));
    match focus_wrap(
        event.key() == "Tab",
        event.shift_key(),
        single,
        on_last,
        on_first,
    ) {
        Some(FocusWrap::First) => {
            event.prevent_default();
            if let Some(el) = first.dyn_ref::<web_sys::HtmlElement>() {
                let _ = el.focus();
            }
        }
        Some(FocusWrap::Last) => {
            event.prevent_default();
            if let Some(el) = last.dyn_ref::<web_sys::HtmlElement>() {
                let _ = el.focus();
            }
        }
        None => {}
    }
}

/// Writes `copied_text` to the clipboard, then says in `said`, a polite
/// region of the dialog's own (the announcer waits while a modal is open),
/// whether it is there. A page not served over HTTPS or from this computer
/// has no clipboard, and a browser may refuse it: then it says `refused`,
/// which tells the person to copy it by hand.
pub(crate) fn copy_text(
    copied_text: &str,
    said: RwSignal<Option<String>>,
    copied: String,
    refused: String,
) {
    said.set(None);
    write_clipboard(copied_text, move |done| {
        said.try_set(Some(if done {
            copied.clone()
        } else {
            refused.clone()
        }));
    });
}

/// Writes `text` to the clipboard, then calls `then` once with whether it is
/// there, for a button that says so in a region of its own choosing. A page
/// not served over HTTPS or from this computer has no clipboard, and a
/// browser may refuse it: then `then` hears `false`, at once when there is no
/// clipboard, otherwise once the browser has answered.
pub(crate) fn write_clipboard(text: &str, then: impl Fn(bool) + 'static) {
    let clipboard = web_sys::window()
        .and_then(|window| {
            js_sys::Reflect::get(window.navigator().as_ref(), &"clipboard".into()).ok()
        })
        .and_then(|clipboard| clipboard.dyn_into::<web_sys::Clipboard>().ok());
    let Some(clipboard) = clipboard else {
        then(false);
        return;
    };
    let then = Rc::new(then);
    let on_done = Rc::clone(&then);
    let done = Closure::once(move |_: JsValue| on_done(true));
    let failed = Closure::once(move |_: JsValue| then(false));
    let _ = clipboard.write_text(text).then2(&done, &failed);
    // The promise calls one of them once, after this returns; each is a few
    // bytes, left to the page rather than dropped before it is called.
    done.forget();
    failed.forget();
}

/// A sentence, with the engine's own words in it marked as English.
pub(crate) fn sentence_view(sentence: Sentence) -> impl IntoView {
    let Sentence { before, detail } = sentence;
    let detail = detail.map(|(detail, after)| {
        view! {
            <span lang="en">{detail}</span>
            {after}
        }
    });
    view! {
        {before}
        {detail}
    }
}

/// A refusal shown on a page (§4.5, #929): an Error [`Alert`] holding its
/// sentence, the sender's words marked as English (3.1.2). The alert is no
/// live region: the page says the refusal with [`say_refusals`], or, inside
/// a dialog, draws it with [`dialog_refusal_alert`].
pub(crate) fn refusal_alert(
    localizer: &Arc<Localizer>,
    sentence: Sentence,
) -> impl IntoView + use<> {
    view! {
        <Alert localizer=Arc::clone(localizer) tone=AlertTone::Error>
            {sentence_view(sentence)}
        </Alert>
    }
}

/// A refusal shown inside a modal dialog: its [`refusal_alert`] inside a
/// `role="alert"` of the dialog's own (the Dialog contract, §4.5). The
/// modal makes the announcer's regions inert, so the dialog says it itself,
/// and the page doesn't say it again.
pub(crate) fn dialog_refusal_alert(
    localizer: &Arc<Localizer>,
    sentence: Sentence,
) -> impl IntoView + use<> {
    view! { <div role="alert">{refusal_alert(localizer, sentence)}</div> }
}

/// The utilities of a size container (`@container`) that the page's margins
/// pass as they pass a plain box, for a box that holds content which comes
/// and goes (#1761's review). A size container lays out what it holds on
/// its own, so its content's margins no longer collapse with the page's
/// around it, and each gap at its edges would be the two added. So the box
/// takes back at each edge the margin of a paragraph beside it (`-1em`) and
/// gives it back inside, as the margin of an empty line at each end, which
/// collapses with its content's: each gap is the larger of the two margins,
/// as it was. Last in its parent, dialogs aside, the box keeps its content's
/// margin inside, where a parent that lays out its own content keeps it.
///
/// Its look is static: no state of its content picks its margins, nor a
/// class a page sets with that content. WebKit lays out a size container
/// whose own style, or its parent's, is computed again as its content
/// changes as if that content had not come, which shortens the page for
/// that pass and lowers the window's scroll, taking focus below it out of
/// view, as a container that comes does (#1761). Only what stands beside
/// it may change its look, since that changes with no content of its own.
/// A macro, so [`AWAITED`] and the table's own box (`Table`) join it at
/// compile time.
macro_rules! size_container {
    () => {
        "@container -my-[1em] before:block before:my-[1em] after:block after:my-[1em] \
         [&:not(:has(~:not(dialog)))]:mbe-0 [&:not(:has(~:not(dialog)))]:after:hidden"
    };
}
pub(crate) use size_container;

/// The classes of the box a page draws a [`first_load`] and the content that
/// takes its place in, when that content holds tables (§4.5): the tables'
/// size container ([`size_container`]), which stays as they come, where a
/// table's own would come with it. WebKit lays a size container out empty in
/// the pass it comes in, which shortened the page for that pass and lowered
/// the window's scroll, taking focus below the region out of view (#1761). A
/// table directly in the box, or in a section directly in it, measures
/// against it and is a plain box itself (`@container-normal`, with none of
/// the margins and empty lines a container of its own takes), so nothing
/// between them may take inline room. After a toast's slot or a pause
/// button's row, whose margin is 0.5rem, not a paragraph's, the box takes
/// back and gives back 0.5rem above.
pub(crate) const AWAITED: &str = concat!(
    size_container!(),
    " [:is(.toast-slot,.pause-updates)+&]:-mbs-2",
    " [:is(.toast-slot,.pause-updates)+&]:before:my-2",
    " [:is(&,&>section)>.data-table-place]:@container-normal",
    " [:is(&,&>section)>.data-table-place]:my-0",
    " [:is(&,&>section)>.data-table-place]:before:hidden",
    " [:is(&,&>section)>.data-table-place]:after:hidden",
);

/// A region's first load (§4.5, the skeleton's caller): the wait said in
/// `words`, visible, on a line just before the region and outside it, since
/// ARIA lets assistive technology leave a busy region unread until it stops
/// being busy; then the region, busy, showing the still shape of what is
/// coming as [`Awaited::layout`] decides: row by row, or still cards in the
/// cards' grid ([`card::CARDS`]), each in an item of it, as a card stands.
/// The page draws it where its content will stand and drops it whole when
/// the content comes, so nothing busy or saying the wait stays, focus stays
/// where it was, and nothing is announced: the announcer stays the page's.
///
/// Where the content holds tables, the page draws the first load and the
/// content in turn in one box of the class [`AWAITED`], which stays.
///
/// The region is busy from the start, but its words and shape show only as
/// `pace` says ([`paced`]): until then they keep their room unseen, and a
/// screen reader skips them as a sighted reader does.
pub(crate) fn first_load(words: String, awaited: Awaited, pace: Pace) -> impl IntoView + use<> {
    let region = match awaited.layout() {
        Layout::Rows(rows) => view! {
            <div aria-busy="true">
                {rows
                    .into_iter()
                    .map(|row| {
                        view! {
                            <div class="my-2 flex gap-4">
                                {row
                                    .into_iter()
                                    .map(|shape| {
                                        view! {
                                            <div class="min-w-0 flex-1">
                                                <Skeleton shape=shape />
                                            </div>
                                        }
                                    })
                                    .collect_view()}
                            </div>
                        }
                    })
                    .collect_view()}
            </div>
        }
        .into_any(),
        Layout::Cards { count, card } => view! {
            <div class=card::CARDS aria-busy="true">
                {(0..count.get())
                    .map(|_| {
                        view! {
                            <div class=card::CARD_ITEM>
                                <CardSkeleton card=card />
                            </div>
                        }
                    })
                    .collect_view()}
            </div>
        }
        .into_any(),
    };
    view! {
        <div class=move || if pace.visible() { "" } else { NOT_YET }>
            <p>{words}</p>
            {region}
        </div>
    }
}

/// When a region's first load shows its wait ([`Reveal`], decided on the
/// host), and the one timer it waits on.
#[derive(Clone, Copy)]
pub(crate) struct Pace {
    reveal: RwSignal<Reveal>,
    timer: StoredValue<Option<TimeoutHandle>>,
}

impl Pace {
    /// Takes in `load` and does what [`Reveal::on`] says of the timer.
    /// Nothing, once the page has gone.
    fn send(self, load: Load) {
        let Some(timer) = self.reveal.try_update(|reveal| reveal.on(load)) else {
            return;
        };
        match timer {
            Timer::Keep => {}
            Timer::CallOff => self.call_off(),
            Timer::Start(after) => {
                self.call_off();
                let over = move || {
                    self.timer.try_set_value(None);
                    self.send(Load::WaitOver);
                };
                if let Ok(handle) = set_timeout_with_handle(over, after) {
                    self.timer.try_set_value(Some(handle));
                }
            }
        }
    }

    /// Calls off the timer, if one is running.
    fn call_off(self) {
        if let Some(Some(handle)) = self.timer.try_update_value(Option::take) {
            handle.clear();
        }
    }

    /// Whether the wait's words and shape show now.
    fn visible(self) -> bool {
        self.reveal
            .try_with(|reveal| reveal.visible())
            .unwrap_or(false)
    }
}

/// What a page shows, `shown`, paced for its first load (§4.5): the value
/// to match on, which keeps a `loading` value while its wait, once shown,
/// hasn't stayed its least time, though the answer has come; and the
/// [`Pace`] its [`first_load`] shows its wait by. Called once, where the
/// page makes its signals; the timer stops with the page.
pub(crate) fn paced<T>(
    shown: impl Fn() -> T + Send + Sync + 'static,
    loading: fn(&T) -> bool,
) -> (Memo<T>, Pace)
where
    T: Clone + PartialEq + Send + Sync + 'static,
{
    let pace = Pace {
        reveal: RwSignal::new(Reveal::default()),
        timer: StoredValue::new(None),
    };
    let current = Memo::new(move |_| shown());
    Effect::new(move |was: Option<bool>| {
        let is = current.with(loading);
        if was != Some(is) {
            pace.send(if is { Load::Began } else { Load::Ended });
        }
        is
    });
    on_cleanup(move || pace.call_off());
    // The value before is the last one shown: while the wait holds, the
    // loading one it shows stays, whatever has come since.
    let held = Memo::new(move |before: Option<&T>| {
        let now = current.get();
        match before {
            Some(before)
                if !loading(&now)
                    && loading(before)
                    && pace
                        .reveal
                        .try_with(|reveal| reveal.holds())
                        .unwrap_or(false) =>
            {
                before.clone()
            }
            _ => now,
        }
    });
    (held, pace)
}

/// Says each refusal `refused` comes to hold through the announcer's
/// assertive region, as the page's answer (4.1.3), since its
/// [`refusal_alert`] is no live region. Each is said once: a page that reads
/// again and is refused in the same words keeps its alert and says nothing
/// new, and one cleared, then refused again, is said again. `refused` may be
/// derived, as a panel's refusal put into words is. Called once, where the
/// page makes the signal; it stops with the page.
pub(crate) fn say_refusals(refused: impl Into<Signal<Option<Sentence>>>) {
    let refused = refused.into();
    let shown = Memo::new(move |_| refused.get());
    Effect::new(move |_| {
        if let Some(sentence) = shown.get() {
            reply(Politeness::Assertive, &sentence.plain());
        }
    });
}

/// Says `words` through the announcer's polite region each time `shown`
/// turns true: a status sentence a page shows by itself, with no change of
/// focus (4.1.3), which is no live region. Said once each time it appears:
/// a page that reads again and still shows it says nothing new. It waits
/// while live updates are paused, as what happened by itself does. Called
/// once, where the page makes the signal; it stops with the page.
pub(crate) fn say_when_shown(shown: impl Into<Signal<bool>>, words: String) {
    let shown = shown.into();
    let shown = Memo::new(move |_| shown.get());
    Effect::new(move |_| {
        if shown.get() {
            say(Politeness::Polite, &words);
        }
    });
}

/// A sentence in a table's cell, as [`sentence_view`] says it, with the
/// catalog's placeables in it kept whole as [`runs_view`] keeps them.
pub(crate) fn cell_sentence_view(sentence: Sentence) -> impl IntoView {
    let Sentence { before, detail } = sentence;
    let detail = detail.map(|(detail, after)| {
        view! {
            <span lang="en">{detail}</span>
            {runs_view(&after)}
        }
    });
    view! {
        {runs_view(&before)}
        {detail}
    }
}

/// A catalog's text in a table's cell, each placeable in it (a name, a path,
/// an address) a `placeable` of its own with the punctuation that closes on
/// it ([`cell_runs`]): the cell moves the two whole to the next line rather
/// than breaking the value where a line runs out, or leaving the comma to
/// start a line, and breaks one longer than a line only after a separator in
/// it (#430, #482, #512). The value is a `<bdi>`, which runs its own way;
/// the punctuation after it follows the words' direction
/// ([`prose_direction`]), never the value's, and the cell's when the words
/// have none. No character is added, so a copy reads as the catalog wrote it.
pub(crate) fn runs_view(text: &str) -> impl IntoView + use<> {
    let runs = cell_runs(text);
    let dir = prose_direction(&runs).map(|direction| direction.attribute());
    runs.into_iter()
        .map(|run| match run {
            CellRun::Words(words) => words.to_owned().into_any(),
            CellRun::Placeable { value, trailing } => view! {
                <span class="placeable" dir=dir>
                    <bdi>{address_view(value)}</bdi>
                    {trailing.to_owned()}
                </span>
            }
            .into_any(),
        })
        .collect_view()
}

/// An address, or any text that splits like one, which may break only
/// between its parts ([`address_parts`]) where a line has no room for it
/// whole (#482).
pub(crate) fn address_view(address: &str) -> impl IntoView + use<> {
    address_parts(address)
        .into_iter()
        .enumerate()
        .map(|(at, part)| {
            view! {
                {(at > 0).then(|| view! { <wbr /> })}
                {part.to_owned()}
            }
        })
        .collect_view()
}

/// Moves focus to the element with `id`, when the page has one that takes it.
/// Whether focus is on it now.
pub(crate) fn focus_element(id: &str) -> bool {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return false;
    };
    let Some(element) = document
        .get_element_by_id(id)
        .and_then(|element| element.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        return false;
    };
    // A failed focus leaves focus where it was.
    let _ = element.focus();
    let node: &web_sys::Node = &element;
    document
        .active_element()
        .is_some_and(|active| active.is_same_node(Some(node)))
}

/// Returns focus to the control `to` that asked for a dialog, or to `fallback`
/// when that control is gone, so that focus never falls to the page.
fn return_focus(to: &str, fallback: Option<&str>) {
    if !focus_element(to)
        && let Some(fallback) = fallback
    {
        focus_element(fallback);
    }
}

/// Moves focus to the element with `id` when focus has fallen to the page
/// itself, as it does when the control that held it leaves the page. Focus
/// anywhere else stays where the reader put it.
pub(crate) fn recover_focus(id: &str) {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    if focus_fell_to_page(&document) {
        focus_element(id);
    }
}

/// As [`return_focus`], only when focus has fallen to the page itself, as it
/// does when the control focus returned to leaves the page. Focus anywhere
/// else stays where the reader put it.
fn recover_focus_to(to: &str, fallback: Option<&str>) {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    if focus_fell_to_page(&document) {
        return_focus(to, fallback);
    }
}

fn focus_fell_to_page(document: &web_sys::Document) -> bool {
    let body: Option<web_sys::Node> = document.body().map(Into::into);
    document
        .active_element()
        .is_none_or(|active| active.is_same_node(body.as_ref()))
}

/// Whether `element` holds focus now.
pub(crate) fn holds_focus(element: &web_sys::Element) -> bool {
    let node: &web_sys::Node = element;
    web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.active_element())
        .is_some_and(|active| active.is_same_node(Some(node)))
}

/// Hands focus to the element with the ID `then_focus` when the element
/// `node` refers to goes while it holds focus, as a run's progress bar and
/// its Cancel button do when the run ends, so focus does not fall to the page
/// (WCAG 2.4.3; §16, decision 83). It is a cleanup of the reactive view being
/// built, which runs before that view takes the element off the page, so it
/// still knows whether the element holds focus. A keyed list takes its item
/// off the page before the item's cleanups run, so the hand-off finds focus
/// already fallen: a control in a table's row hands focus on through the
/// table's `row_focus_fallback`, as its row leaves (#2052), and for a whole
/// subtree, capture focus before the DOM changes and recover it afterward.
pub(crate) fn hand_focus_when_gone<E>(node: NodeRef<E>, then_focus: String)
where
    E: leptos::html::ElementType,
    E::Output: JsCast + Clone + AsRef<web_sys::Element> + 'static,
{
    hand_focus_when_gone_to(node, move || Some(then_focus));
}

/// As [`hand_focus_when_gone`], to the element whose ID `then_focus` gives
/// as the element goes, for a target that changes while the element stays;
/// `None` hands focus to nothing.
pub(crate) fn hand_focus_when_gone_to<E>(
    node: NodeRef<E>,
    then_focus: impl FnOnce() -> Option<String> + Send + Sync + 'static,
) where
    E: leptos::html::ElementType,
    E::Output: JsCast + Clone + AsRef<web_sys::Element> + 'static,
{
    on_cleanup(move || {
        if node
            .get_untracked()
            .is_some_and(|element| holds_focus(element.as_ref()))
            && let Some(id) = then_focus()
        {
            focus_element(&id);
        }
    });
}

/// As [`hand_focus_when_gone`], for focus anywhere in a subtree. Defer the
/// handoff until after unmount so a route change cannot focus its old heading.
pub(crate) fn hand_focus_when_gone_within<E>(node: NodeRef<E>, then_focus: &'static str)
where
    E: leptos::html::ElementType,
    E::Output: JsCast + Clone + AsRef<web_sys::Node> + 'static,
{
    on_cleanup(move || {
        if let Some(focused) = node
            .get_untracked()
            .and_then(|element| focused_within(element.as_ref()))
        {
            hand_focus_after_update(focused, None, Some(then_focus));
        }
    });
}

/// The focused HTML element in `container`, including the container itself.
pub(crate) fn focused_within(container: &web_sys::Node) -> Option<web_sys::HtmlElement> {
    let active = container.owner_document()?.active_element()?;
    if container.contains(Some(&active)) {
        active.dyn_into().ok()
    } else {
        None
    }
}

/// Hands focus to the element with the ID `to` when the item of the keyed
/// list `container` that holds it leaves as the items the list shows, by
/// key, `shown`, become `next` (`table::rules::row_leaves`). `item` selects
/// the items among the list's children: `tr:not([data-row-note])` in a
/// table's body, whose rows' notes are rows of their own but no items, `li`
/// in a list. Called just before the list changes, while that item still
/// stands and still holds focus: a keyed list takes an item off the page
/// before the item's cleanups run, so a handoff made later finds focus
/// already fallen (#2052, #2067).
pub(crate) fn hand_focus_off_leaving_item<K: PartialEq>(
    container: &web_sys::Element,
    item: &str,
    shown: &[K],
    next: &[K],
    to: &str,
) {
    let Some(leaving) = focused_within(container)
        .and_then(|focused| focused.closest(item).ok().flatten())
        .map(web_sys::Node::from)
    else {
        return;
    };
    let children = container.children();
    let (mut drawn, mut at) = (0_usize, None);
    for candidate in (0..children.length())
        .filter_map(|at| children.item(at))
        .filter(|candidate| candidate.matches(item).unwrap_or(false))
    {
        if candidate.is_same_node(Some(&leaving)) {
            at = Some(drawn);
        }
        drawn = drawn.saturating_add(1);
    }
    if at.is_some_and(|at| table::rules::row_leaves(shown, drawn, at, next)) {
        focus_element(to);
    }
}

/// Hands focus to the element with the ID `to` when focus is in `container`,
/// which is about to leave the page, or has already fallen to the page.
/// Focus anywhere else stays where the reader put it (2.4.3).
pub(crate) fn hand_focus_off(container: &web_sys::Node, to: &str) {
    let Some(document) = container.owner_document() else {
        return;
    };
    if focused_within(container).is_some() || focus_fell_to_page(&document) {
        focus_element(to);
    }
}

/// Gives focus back after a DOM update moves the focused element. If it
/// went away, prefer its surviving row header, then `then_focus`. Only try
/// again at the next frame if the update has not displaced focus yet.
pub(crate) fn hand_focus_after_update(
    focused: web_sys::HtmlElement,
    row_header: Option<web_sys::HtmlElement>,
    then_focus: Option<&str>,
) {
    let Some(document) = focused.owner_document() else {
        return;
    };
    // Resolve the ID before the update, not afterward: another route can
    // reuse the same ID, but must manage its own focus.
    let fallback = then_focus
        .and_then(|id| document.get_element_by_id(id))
        .and_then(|element| element.dyn_into::<web_sys::HtmlElement>().ok());
    let restore = move || {
        if !focus_fell_to_page(&document) {
            return holds_focus(&focused)
                || row_header
                    .as_ref()
                    .is_some_and(|header| holds_focus(header));
        }
        let target = std::iter::once(&focused)
            .chain(row_header.as_ref())
            .chain(fallback.as_ref())
            .find(|target| target.is_connected());
        if let Some(target) = target {
            let _ = target.focus();
        }
        false
    };
    leptos::task::spawn_local(async move {
        if restore()
            && let Some(window) = web_sys::window()
        {
            let frame = Closure::once_into_js(move || {
                restore();
            });
            let _ = window.request_animation_frame(frame.unchecked_ref());
        }
    });
}

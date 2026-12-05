use leptos::either::Either;
use leptos::prelude::*;
use leptos::wasm_bindgen::JsCast;

use super::button::Content;
use super::{Button, recover_focus, recover_focus_to, return_focus, trap_focus};
use crate::live::{close_modal_when_gone, modal_gone, open_modal};

/// The level of a modal dialog's title: `Two` for a dialog of the page's
/// own, `Three` for one titled under the section of the page that asked for
/// it, as a review is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TitleLevel {
    #[default]
    Two,
    Three,
}

/// A modal dialog (`<dialog>` + `showModal`), open while `open` is `true`:
/// its owner sets `open` to open it and clears it to close it, and the dialog
/// clears it however else it closes. Focus is trapped inside while it is open
/// (the browser's trap, backed by an explicit Tab wrap, since a synthetic Tab
/// press escapes a native dialog), and returns to the invoker as it closes,
/// in the same task, or to the element with the id `fallback` when focus
/// would fall to the page. That holds for every close the dialog makes
/// itself (Escape, its Close button, its owner clearing `open`); a close
/// only the browser makes, Chromium's on a second Escape the page can't
/// keep, returns focus when its `close` event runs. While it is open,
/// polite messages wait ([`crate::live::modal_opened`]).
///
/// With `returns_to`, focus returns instead to the control with that id
/// however the dialog closes, its owner clearing `open` too, so it finds a
/// control the page drew anew while the dialog was open; `fallback` then
/// names where focus goes when that control is gone.
///
/// It is named by its title, an `<h2>` (or an `<h3>`, by `title_level`) with
/// the id `{id}-title`, and described by the element in `children` with the
/// id `described_by`, so a screen reader reads both as focus moves in. Focus
/// starts on its first control, or on `starts_on`. With a `close_label` it
/// ends on a button that closes it.
///
/// Escape closes it, unless the owner takes Escape with `on_cancel`: the
/// dialog then stays open, and the owner closes it by clearing `open` once it
/// has done what Escape asks. A browser may still close it on a second
/// Escape (Chromium's close watcher), which clears `open` as any close does,
/// unless `holds_escape` says `true` when Escape is pressed in the dialog
/// itself: its key press is then held back, so no Escape closes it. An
/// Escape in a dialog opened above it is that dialog's, and isn't held. A
/// `cancel` event that bubbles up from a control in the dialog, as a file
/// input's does when its picker is dismissed, is no close request: it
/// neither closes the dialog nor reaches `on_cancel`.
/// `on_close` runs each time it closes while its owner still shows it,
/// before `open` is cleared; taking the dialog away closes it without.
#[component]
pub fn ModalDialog(
    open: RwSignal<bool>,
    #[prop(into)] id: String,
    title: String,
    #[prop(optional)] title_level: TitleLevel,
    #[prop(optional, into)] described_by: Option<String>,
    #[prop(optional)] close_label: Option<String>,
    #[prop(optional)] starts_on: Option<NodeRef<leptos::html::Button>>,
    #[prop(optional)] on_cancel: Option<Callback<()>>,
    #[prop(optional)] on_close: Option<Callback<()>>,
    #[prop(optional)] holds_escape: Option<Callback<(), bool>>,
    #[prop(optional, into)] returns_to: Option<String>,
    // Not stripped, so a component drawn with it passes on its own optional
    // fallback.
    #[prop(optional_no_strip, into)] fallback: Option<String>,
    children: Children,
) -> impl IntoView {
    let dialog = NodeRef::<leptos::html::Dialog>::new();
    // Whether the announcer counts the dialog as an open modal, so leaving the
    // page while it is open closes it and ends the count however it went away.
    let counted = RwSignal::new(false);
    close_modal_when_gone(dialog, counted);
    // Where focus goes as the dialog closes, beside the browser's own return
    // to the control that opened it: `returns_to`, or `fallback` when focus
    // would fall to the page. Given `true`, only when focus has fallen to the
    // page since, so focus the reader has moved stays where they put it.
    let give_back = Callback::new(move |fallen_only: bool| match (&returns_to, &fallback) {
        (Some(to), fallback) if fallen_only => recover_focus_to(to, fallback.as_deref()),
        (Some(to), fallback) => return_focus(to, fallback.as_deref()),
        (None, Some(fallback)) => recover_focus(fallback),
        (None, None) => {}
    });
    // What a close does beyond the browser's own return of focus, done in the
    // task that closes the dialog. The browser tells of a close only by a
    // `close` event it queues, which Chromium has been seen to raise after
    // the reader's next key press: focus returned then would be taken back
    // from wherever the reader had moved it since (#2039). The announcer is
    // told first, so `counted` says the close is done when that event comes.
    let closed = Callback::new(move |()| {
        modal_gone(counted);
        if let Some(on_close) = on_close {
            on_close.try_run(());
        }
        if open.try_get_untracked() == Some(true) {
            open.set(false);
        }
        give_back.try_run(false);
    });
    Effect::new(move |_| {
        let wanted = open.get();
        let Some(dialog) = dialog.get() else {
            return;
        };
        if wanted {
            // A dialog closed by the browser alone, its `close` event not yet
            // come, and opened again at once: that closing is over, so it is
            // counted gone now, and its event, come late, finds the dialog
            // open and is left alone.
            if !dialog.open() {
                modal_gone(counted);
            }
            open_modal(&dialog, counted);
            // The browser puts focus on the first control it finds.
            if let Some(first) = starts_on.and_then(|button| button.get_untracked()) {
                let _ = first.focus();
            }
        } else if dialog.open() {
            dialog.close();
            // Untracked: the owner's `on_close` reads what it likes.
            untrack(|| closed.try_run(()));
        }
    });
    let title_id = format!("{id}-title");
    let heading = match title_level {
        TitleLevel::Two => Either::Left(view! { <h2 id=title_id.clone()>{title}</h2> }),
        TitleLevel::Three => Either::Right(view! { <h3 id=title_id.clone()>{title}</h3> }),
    };
    let body = children();
    let close = close_label.map(|label| {
        view! {
            <Button
                content=Content::Text(label.into())
                on_press=Callback::new(move |()| {
                    if let Some(dialog) = dialog.get() {
                        dialog.close();
                        closed.try_run(());
                    }
                })
            />
        }
    });
    view! {
        // Escape, or another close request, raises `cancel` in the task that
        // closes the dialog, before the browser closes it: the dialog closes
        // itself there and does what a close does, and the browser's own
        // close then finds it closed. Only a `cancel` raised at the dialog
        // itself is a close request: one that bubbles up from a control in
        // it, as a file input's does when its picker is dismissed, neither
        // closes the dialog nor reaches `on_cancel`. A `close` event comes
        // after the dialog has closed. For a close the dialog didn't make
        // itself, as Chromium makes on a second Escape that it won't let the
        // page keep, it does what a close does. Once that close is done, it
        // only gives focus back if it has fallen to the page since, as it
        // does when the control it returned to leaves with its row; focus the
        // reader moved stays. Once the dialog has opened again, it is left
        // alone, or it would close the dialog under the reader.
        <dialog
            node_ref=dialog
            aria-labelledby=title_id
            aria-describedby=described_by
            on:cancel=move |event: web_sys::Event| {
                let Some(Some(own)) = dialog.try_get_untracked() else {
                    return;
                };
                if !event.target().is_some_and(|target| own.is_same_node(target.dyn_ref())) {
                    return;
                }
                if let Some(on_cancel) = on_cancel {
                    event.prevent_default();
                    on_cancel.try_run(());
                } else {
                    own.close();
                    closed.try_run(());
                }
            }
            on:close=move |_| {
                let Some(Some(own)) = dialog.try_get_untracked() else {
                    return;
                };
                if own.open() {
                    return;
                }
                if counted.try_get_untracked() == Some(true) {
                    closed.try_run(());
                } else {
                    give_back.try_run(true);
                }
            }
            on:keydown=move |event: web_sys::KeyboardEvent| {
                if event.key() == "Escape" && escape_held(&dialog, &event, holds_escape) {
                    event.prevent_default();
                }
                trap_focus(&dialog, &event);
            }
        >
            {heading}
            {body}
            {close}
        </dialog>
    }
}

/// Whether Escape's key `event` is pressed in `dialog` itself, not in a dialog
/// opened above it, while `holds_escape` says to hold it back.
fn escape_held(
    dialog: &NodeRef<leptos::html::Dialog>,
    event: &web_sys::KeyboardEvent,
    holds_escape: Option<Callback<(), bool>>,
) -> bool {
    let Some(own) = dialog.try_get_untracked().flatten() else {
        return false;
    };
    let in_own = event
        .target()
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
        .and_then(|target| target.closest("dialog").ok().flatten())
        .is_some_and(|closest| own.is_same_node(Some(&closest)));
    in_own && holds_escape.and_then(|holds| holds.try_run(())) == Some(true)
}

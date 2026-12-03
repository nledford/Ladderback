//! What the screen reader is told of the machines as they change.

use std::sync::Arc;

use gloo_timers::callback::Timeout;
use l10n::Localizer;
use leptos::prelude::*;

use crate::components::time_text::age_text;
use crate::dashboard::Fleet;
use crate::dashboard::news::{Change, News, told};
use crate::live::say;
use crate::routes::text_with;
use crate::ws::{self};

/// Tells the screen reader what changed of the machines `fleet` shows, or
/// of the one machine `only` names, as `news` decides (#1729, #1881;
/// decision 202): once the reads settle, on the page's own clock, which
/// [`ws::now_ms`] reads as `TimeText` does, through one timer; nothing
/// while paused. Returns what the page's resume runs (`pause_control`),
/// which tells at once what changed since the page last told. Called once,
/// where the page is built; it stops with the page.
pub(crate) fn tell_news(
    localizer: &Arc<Localizer>,
    fleet: Fleet,
    only: Option<Memo<String>>,
) -> Callback<()> {
    let news = StoredValue::new(News::default());
    let timer = StoredValue::new_local(None::<Timeout>);
    on_cleanup(move || {
        let _ = timer.try_set_value(None);
    });
    let shown = fleet.shown();
    let now = fleet.shown_now();
    let localizer = Arc::clone(localizer);
    let tell = move |changes: Option<Vec<Change>>, resumed: bool| {
        let at = now.get_untracked();
        let Some(told) = told(&changes.unwrap_or_default(), resumed, |raw| {
            age_text(&localizer, raw, at)
        }) else {
            return;
        };
        let said = told
            .sentences
            .iter()
            .map(|words| text_with(&localizer, words.id, &words.args))
            .collect::<Vec<_>>()
            .join(" ");
        say(told.politeness, &said);
    };
    let (flushed, resumed) = (tell.clone(), tell);
    let flush = move || {
        let paused = fleet.paused();
        flushed(
            news.try_update_value(|news| news.flush(ws::now_ms(), paused)),
            false,
        );
    };
    Effect::new(move |_| {
        let paused = fleet.paused();
        let only = only.map(|only| only.get());
        let due = shown
            .with(|machines| {
                news.try_update_value(|news| {
                    news.heard(machines, only.as_deref(), paused, ws::now_ms())
                })
            })
            .flatten();
        let Some(due) = due else {
            return;
        };
        let wait = u32::try_from(due.saturating_sub(ws::now_ms()).max(0)).unwrap_or(u32::MAX);
        let flush = flush.clone();
        let _ = timer.try_set_value(Some(Timeout::new(wait, flush)));
    });
    Callback::new(move |()| {
        let _ = timer.try_set_value(None);
        let only = only.map(|only| only.get_untracked());
        let changes = shown.with_untracked(|machines| {
            news.try_update_value(|news| news.resume(machines, only.as_deref(), ws::now_ms()))
        });
        resumed(changes, true);
    })
}

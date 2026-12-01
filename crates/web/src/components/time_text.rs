//! The time text (components §4.5; #1882, #1595): an instant as a person
//! asks of it "is this recent?", its age against the page's clock in whole
//! minutes, hours or days, never seconds ("2 days ago", "in 40 minutes"),
//! the instant itself in a `<time datetime>` a machine reads. It reads on as
//! the clock it is given moves, and holds while that clock does, as a
//! paused page's does (A3). An instant that can't be read stands as it
//! came, never a blank. [`rules`] decides the age, host-tested.

use std::sync::Arc;

use l10n::Localizer;
use leptos::prelude::*;

use crate::routes::text_with;

// What an instant reads as, decided on the host.
pub(crate) mod rules;

/// The instant `at` (RFC 3339) as its age against `now`, the page's clock
/// in ms since the Unix epoch, in a `<time>` whose `datetime` is `at`; `at`
/// as it came, with no `<time>`, when it can't be read. Never a stop for
/// Tab and never a live region: a reader hears its age where it stands.
#[component]
pub fn TimeText(
    localizer: Arc<Localizer>,
    /// The instant, as `2026-11-19T08:00:00Z`.
    #[prop(into)]
    at: String,
    /// The page's clock, which a pause holds.
    #[prop(into)]
    now: Signal<i64>,
) -> impl IntoView {
    if at.parse::<jiff::Timestamp>().is_err() {
        return at.into_any();
    }
    let reads = {
        let at = at.clone();
        move || age_text(&localizer, &at, now.get())
    };
    view! { <time datetime=at>{reads}</time> }.into_any()
}

/// The age of `at` (RFC 3339) against `now_ms` in words, for a sentence
/// that tells a time ("Last connected 2 days ago."), where no `<time>` can
/// stand; `at` as it came when it can't be read.
pub(crate) fn age_text(localizer: &Localizer, at: &str, now_ms: i64) -> String {
    rules::age_of(at, now_ms).map_or_else(
        || at.to_owned(),
        |age| {
            let words = rules::words(age);
            text_with(localizer, words.id, &words.args)
        },
    )
}

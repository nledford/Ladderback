//! The gallery's time text demo (technical design §4.5, "Tests").

use std::sync::Arc;

use l10n::{Localizer, msg};
use leptos::prelude::*;

use super::DemoHeading;
use crate::components::TimeText;
use crate::text;

/// The demo's clock, which its times read their ages against:
/// 2026-11-21T08:00:00Z.
const NOW_MS: i64 = 1_795_248_000_000;

/// The instants the demo shows, each in a state the time text can show:
/// days, hours and a moment before the clock, minutes and a moment after
/// it, one day, and one that can't be read, which stands as it came.
const INSTANTS: [&str; 7] = [
    "2026-11-19T08:00:00Z",
    "2026-11-21T05:00:00Z",
    "2026-11-21T07:59:50Z",
    "2026-11-21T08:40:00Z",
    "2026-11-21T08:00:20Z",
    "2026-11-20T08:00:00Z",
    "2026-11-31T08:00:00Z",
];

/// The time text's demo (`#time-text-demo`): a list of instants, each as
/// its age against the demo's fixed clock.
#[component]
pub(super) fn TimeTextDemo(localizer: Arc<Localizer>) -> impl IntoView {
    let now = Signal::stored(NOW_MS);
    let items = INSTANTS
        .into_iter()
        .map(|at| {
            view! {
                <li>
                    <TimeText localizer=Arc::clone(&localizer) at=at now=now />
                </li>
            }
        })
        .collect_view();
    view! {
        <section id="time-text-demo">
            <DemoHeading text=text(&localizer, msg::UI_GALLERY_TIME_TEXT_HEADING) />
            <ul>{items}</ul>
        </section>
    }
}

//! Pause live updates and its banner while paused.

use std::sync::Arc;

use l10n::{Localizer, msg};
use leptos::prelude::*;

use crate::components::PauseUpdates;
use crate::dashboard::Fleet;
use crate::pause;
use crate::routes::text_with;
use crate::text;

/// The banner beside the pause button while the page is paused.
const PAUSED_ID: &str = "dashboard-paused";

/// The pause button of a page that shows `fleet`, and its banner while
/// paused (A3; §16, decision 65). The resume runs `resumed` once the page
/// shows its live machines again and before the announcer resumes, so what
/// it tells waits for the resume's sentence and follows it.
pub(crate) fn pause_control(
    localizer: &Arc<Localizer>,
    fleet: Fleet,
    resumed: Callback<()>,
) -> impl IntoView + use<> {
    // The fleet outlives the page, the header counting it, so the pause
    // ends with the page that took it (decision 65).
    on_cleanup(move || fleet.release());
    let (pause_label, paused_said) = (
        text(localizer, msg::UI_LIVE_PAUSE),
        text(localizer, msg::UI_LIVE_PAUSED),
    );
    let banner_localizer = Arc::clone(localizer);
    let resume_localizer = Arc::clone(localizer);
    let on_resume = Callback::new(move |()| {
        let words = fleet.resume();
        resumed.run(());
        text_with(&resume_localizer, words.id, &words.args)
    });
    view! {
        <PauseUpdates
            label=pause_label
            paused_said=paused_said
            paused=Signal::derive(move || fleet.paused())
            banner=Signal::derive(move || {
                let words = pause::banner(fleet.pending());
                text_with(&banner_localizer, words.id, &words.args)
            })
            banner_id=PAUSED_ID
            on_pause=Callback::new(move |()| fleet.pause())
            on_resume=on_resume
        />
    }
}

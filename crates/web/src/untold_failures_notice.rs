//! The DOM glue of the start page's warning of scheduled plans whose failed
//! backups no notification rule would tell (technical design §11; #1730): on
//! a hub's dashboard it follows the status the dashboard reads again; on the
//! start page it reads the status summary once. While some plan's failures
//! would go untold, it shows a warning banner with the way to where
//! notifications are set up. What it says is `untold_failures.rs`'s, on the
//! host; the `@ui` scenarios of `features/ui/start_page.feature` run this in
//! the browsers.

use std::sync::Arc;

use api::{StatusDto, UntoldFailuresDto};
use l10n::{Localizer, msg};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::components::banner::rules::BannerTone;
use crate::components::link::rules::{Destination, LinkPlacement};
use crate::components::{Banner, Link};
use crate::routes::text_with;
use crate::text;
use crate::untold_failures::{NOTIFICATIONS_URL, sentence};
use crate::ws::{self, Got};

/// The route the warning reads (§4.2).
const READ_PATH: &str = "/api/v1/status";

/// The start page's warning that no notification rule would tell anyone of
/// some scheduled plans' failed backups. It has no Dismiss: the warning
/// goes once the rules tell of every scheduled plan's failure, and hiding it
/// before would bring back the silence it warns of. `found` is the page's
/// own read of the status, when it has one; without it the warning reads
/// the status once. Nothing shows before the read is answered, or after one
/// refused or unanswered.
#[component]
pub(crate) fn UntoldFailures(
    localizer: Arc<Localizer>,
    found: Option<RwSignal<Option<UntoldFailuresDto>>>,
) -> impl IntoView {
    let found = found.unwrap_or_else(|| {
        let found = RwSignal::<Option<UntoldFailuresDto>>::new(None);
        spawn_local(async move {
            let url = format!("{}{READ_PATH}", ws::origin());
            if let Some(Got::Read(read)) = ws::get::<StatusDto>(&url).await {
                // The reader may have left the page before the answer came.
                found.try_set(read.untold_failures);
            }
        });
        found
    });
    let link = text(&localizer, msg::UI_UNTOLD_FAILURES_LINK);
    move || {
        let (id, args) = found.with(|found| sentence(found.as_ref()))?;
        let words = text_with(&localizer, id, &args);
        let link = link.clone();
        let link_localizer = Arc::clone(&localizer);
        Some(view! {
            <Banner localizer=Arc::clone(&localizer) tone=BannerTone::Warning>
                {words}
                " "
                {Destination::outside(NOTIFICATIONS_URL)
                    .map(|to| {
                        view! {
                            <Link to=to localizer=link_localizer placement=LinkPlacement::InText>
                                {link}
                            </Link>
                        }
                    })}
            </Banner>
        })
    }
}

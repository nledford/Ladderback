//! What the page shows while no machine but the hub is approved: the
//! link "Add a machine".

use std::sync::Arc;

use l10n::{Localizer, msg};
use leptos::prelude::*;

use crate::components::Link;
use crate::components::link::rules::{Destination, LinkPlacement, Matching};
use crate::settings_tabs::Section;
use crate::text;

/// The link to the Machines tab of Settings, where pairing a machine starts
/// (decision 193), under the sentence that no machine is approved.
pub(super) fn add_machine_link(localizer: &Arc<Localizer>) -> impl IntoView + use<> {
    let words = text(localizer, msg::UI_DASHBOARD_ADD_MACHINE);
    let localizer = Arc::clone(localizer);
    let href = format!("/settings#{}", Section::Agents.fragment());
    Destination::route(&href, Matching::Exact).map(|to| {
        view! {
            <Link to=to localizer=localizer placement=LinkPlacement::Alone>
                {words}
            </Link>
        }
    })
}

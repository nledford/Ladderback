//! An operation's page, the route `/operations/{id}` (technical design §4.4;
//! §16, decision 204, point 3): the operation's name as its heading, how it
//! stands, when it was queued, a link back to the Operations page, and its
//! Log section, the lines its run wrote to the daemon log, newest first, a
//! page at a time. An operation the history doesn't know is a page not
//! found. The `@ui` scenarios of `features/ui/operation_page.feature` run
//! it.

use std::sync::Arc;

use l10n::Localizer;
use leptos::prelude::*;

/// The route `/operations/:id`.
#[component]
pub(crate) fn OperationPage(localizer: Arc<Localizer>) -> AnyView {
    drop(localizer);
    todo!()
}

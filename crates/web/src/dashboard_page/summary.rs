//! The sentence above the cards and its attention links, and the
//! sentences that stand in for the hub's own machine unread.

use std::sync::Arc;

use api::{HubMachineDto, RepositoryAttentionDto};
use l10n::{Localizer, MessageId, msg};
use leptos::prelude::*;

use crate::components::link::rules::{Destination, LinkPlacement, Matching};
use crate::components::time_text::age_text;
use crate::components::{Link, say_when_shown};
use crate::dashboard::{attention_link, repository_words, summary};
use crate::routes::text_with;
use crate::text;

/// One machine that needs attention, as the sentence's links name it: its
/// ID, its hostname, why its coverage needs it, and its repositories that
/// need it, each a link of its own (§16, decision 231).
pub(super) type Needing = (
    String,
    String,
    Option<crate::dashboard::Attention>,
    Vec<RepositoryAttentionDto>,
);

/// The sentence that says where the machines stand: the label's weight, in
/// the page's measure ([`MEASURE`](super::MEASURE)'s; Tailwind finds whole
/// class names only).
const SUMMARY: &str = "font-semibold [&&]:max-inline-[50ch]";

/// Says each sentence that stands in for the hub's own machine unread,
/// once, as it appears while `shows` holds (4.1.3): the one `own_unread`
/// names.
pub(crate) fn say_own_unread(
    localizer: &Localizer,
    own_unread: Signal<Option<MessageId>>,
    shows: impl Fn() -> bool + Copy + Send + Sync + 'static,
) {
    for id in [
        msg::UI_DASHBOARD_OWN_UNANSWERED,
        msg::UI_DASHBOARD_OWN_STATUS_UNANSWERED,
    ] {
        say_when_shown(
            Signal::derive(move || shows() && own_unread.get() == Some(id)),
            text(localizer, id),
        );
    }
}

/// The sentence above the cards (decision 175): how many machines show,
/// and a link to the page of each that needs attention, which says why;
/// the hub's own counted among them while it is unread. The list is kept
/// by the IDs of the machines shown, which change only as machines are
/// approved or removed, each item a link while its machine needs
/// attention; so a change in any machine's attention leaves every other
/// link, and its focus, in place (WCAG 2.4.3).
pub(super) fn summary_view(
    localizer: &Arc<Localizer>,
    shown: Signal<Vec<HubMachineDto>>,
    counted: Memo<(usize, Vec<Needing>)>,
    own_unread: Signal<Option<MessageId>>,
    now: Signal<i64>,
) -> impl IntoView + use<> {
    let say = Arc::clone(localizer);
    let sentence = move || {
        let unread = own_unread.with(Option::is_some);
        counted.with(|(count, needing)| {
            let words = summary(*count, needing.len(), unread);
            text_with(&say, words.id, &words.args)
        })
    };
    let machine_ids = Memo::new(move |_| {
        shown.with(|machines| {
            machines
                .iter()
                .map(|machine| machine.machine_id.clone())
                .collect::<Vec<_>>()
        })
    });
    let any = Memo::new(move |_| counted.with(|(_, needing)| !needing.is_empty()));
    let localizer = Arc::clone(localizer);
    view! {
        // The answer, at the label's weight: a weight, never a size (The
        // Flat Ledger Rule).
        <p class=SUMMARY>{sentence}</p>
        {move || {
            let localizer = Arc::clone(&localizer);
            any.get()
                .then(move || {
                    view! {
                        <ul>
                            <For
                                each=move || machine_ids.get()
                                key=String::clone
                                children=move |agent_id: String| {
                                    attention_item(&localizer, counted, now, agent_id)
                                }
                            />
                        </ul>
                    }
                })
        }}
    }
}

/// The items of the sentence's list for the machine `agent_id`, read from
/// its entry in `counted` alone: while its coverage needs attention, a link
/// to its page that says why, then one for each of its repositories that
/// needs attention, kept by the repository's condition, so a change in one
/// leaves the others, and their focus, in place.
fn attention_item(
    localizer: &Arc<Localizer>,
    counted: Memo<(usize, Vec<Needing>)>,
    now: Signal<i64>,
    agent_id: String,
) -> impl IntoView + use<> {
    let page = format!("/machines/{agent_id}");
    let say = Arc::clone(localizer);
    let id = agent_id.clone();
    let words = Memo::new(move |_| {
        counted.with(|(_, needing)| {
            needing.iter().find(|(listed, ..)| *listed == id).and_then(
                |(_, hostname, attention, _)| {
                    let now = now.get();
                    let words =
                        attention_link(hostname, attention.as_ref()?, |at| age_text(&say, at, now));
                    Some(text_with(&say, words.id, &words.args))
                },
            )
        })
    });
    let repositories = Memo::new(move |_| {
        counted.with(|(_, needing)| {
            needing
                .iter()
                .find(|(listed, ..)| *listed == agent_id)
                .map(|(_, hostname, _, repositories)| {
                    repositories
                        .iter()
                        .map(|attention| (hostname.clone(), attention.clone()))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    });
    let needs = Memo::new(move |_| words.with(Option::is_some));
    let coverage = {
        let localizer = Arc::clone(localizer);
        let page = page.clone();
        move || {
            let to = needs
                .get()
                .then(|| Destination::route(&page, Matching::Exact))
                .flatten()?;
            Some(view! {
                <li>
                    <Link to=to localizer=Arc::clone(&localizer) placement=LinkPlacement::InText>
                        {move || words.get().unwrap_or_default()}
                    </Link>
                </li>
            })
        }
    };
    let localizer = Arc::clone(localizer);
    view! {
        {coverage}
        <For
            each=move || repositories.get()
            key=Clone::clone
            children=move |(hostname, attention): (String, RepositoryAttentionDto)| {
                let words = repository_words(&attention, Some(&hostname));
                let to = Destination::route(&page, Matching::Exact);
                let localizer = Arc::clone(&localizer);
                to.map(move |to| {
                    view! {
                        <li>
                            <Link
                                to=to
                                localizer=Arc::clone(&localizer)
                                placement=LinkPlacement::InText
                            >
                                {text_with(&localizer, words.id, &words.args)}
                            </Link>
                        </li>
                    }
                })
            }
        />
    }
}

//! The section of a run's log on a machine's page on the hub (§16, decision
//! 204, point 7), below the operations' table, so a log never widens it:
//! a heading naming the run, which takes focus as it opens, "Back to the
//! run", which closes it, and the newest page of the run's lines, read from
//! the machine over the link as it opens, and older pages when asked, in
//! the operation page's lines table. When
//! the hub has no page it says why: the machine is offline and keeps its
//! log, runs a release that sends none, turned its hub's commands off, or
//! didn't answer in time, which is worth asking again. Beside the lines it
//! says what the operation's page says of them (`operations::run_log`).
//! Which run it shows, where focus goes back to, where it reads, how a
//! page joins those shown, which page Try again reads and whether to offer
//! it are decided on the host (`operations::hub_log`).

use std::sync::Arc;

use api::{IanaZone, LogLineDto, MachineRunLogDto, MsgArg};
use l10n::{Localizer, msg};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::announcer::Politeness;
use crate::components::button::Content;
use crate::components::{
    ACTIONS, Button, ColumnsChoice, Name as TableName, hand_focus_when_gone, refusal_alert,
    say_refusals,
};
use crate::dashboard_page::shown_instant;
use crate::live::reply;
use crate::operation_page::{lines_table, notes_view};
use crate::operations::hub_log::{
    LOG_HEADING_ID, NoPage, OpenLog, Reading, RunTime, join, log_url, refusal_clears, worth_again,
};
use crate::repositories::Sentence;
use crate::routes::{refused_sentence, text_with};
use crate::text;
use crate::ws::{self, Got};

/// What the panel holds while it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Panel {
    /// Nothing read yet, or a reading on its way.
    Unread,
    /// A page or a refusal came.
    Read,
    /// The hub didn't answer.
    Unreachable,
}

/// The section of the log of the run `open` on the machine `machine`,
/// its times read in the viewer's zone `viewer` and the machine's `zone`;
/// `back` closes it and takes focus back to the run.
#[component]
pub(crate) fn HubRunLog(
    localizer: Arc<Localizer>,
    machine: String,
    open: OpenLog,
    viewer: Option<IanaZone>,
    zone: Option<String>,
    back: Callback<()>,
) -> impl IntoView {
    let OpenLog { operation, when } = open;
    let lines = RwSignal::new(Vec::<LogLineDto>::new());
    let next = RwSignal::new(None::<u64>);
    // The run's `(written, let_go, lost)`, as the last page read gave them.
    let counts = RwSignal::new(None::<(u64, u64, u64)>);
    let reading = RwSignal::new(Reading::default());
    let panel_state = RwSignal::new(Panel::Unread);
    let refused = RwSignal::<Option<Sentence>>::new(None);
    // Whether the last reading came back without a page worth asking for
    // again (`hub_log::worth_again`).
    let again_worth = RwSignal::new(false);
    say_refusals(Signal::derive(move || refused.get()));
    let base = ws::origin();
    let read_localizer = Arc::clone(&localizer);
    // Reads the page below `before`; how it joins the lines shown is
    // decided on the host (`hub_log::join`).
    let read_page = Callback::new(move |before: Option<u64>| {
        let mut started = false;
        reading.update(|reading| started = reading.begin(before));
        if !started {
            return;
        }
        let url = log_url(&base, &machine, &operation, before);
        let localizer = Arc::clone(&read_localizer);
        spawn_local(async move {
            let got = ws::get::<MachineRunLogDto>(&url).await;
            if reading.try_update(Reading::end).is_none() {
                return;
            }
            match got {
                Some(Got::Read(page)) => {
                    let mut added = 0;
                    lines.update(|lines| added = join(lines, before, page.lines));
                    if before.is_some() {
                        reply(
                            Politeness::Polite,
                            &text_with(
                                &localizer,
                                msg::UI_OPERATION_LOG_OLDER_SHOWN,
                                &[("count", MsgArg::Count(added))],
                            ),
                        );
                    }
                    next.set(page.next);
                    counts.set(Some((page.written, page.let_go, page.lost)));
                    refused.set(None);
                    again_worth.set(false);
                    panel_state.set(Panel::Read);
                }
                Some(Got::Refused(code, args, detail)) => {
                    if refusal_clears(before) {
                        lines.set(Vec::new());
                        next.set(None);
                        counts.set(None);
                    }
                    let sentence = refused_sentence(&localizer, code, &args, detail.as_deref());
                    refused.set(Some(sentence));
                    again_worth.set(worth_again(NoPage::Refused(code)));
                    panel_state.set(Panel::Read);
                }
                None => {
                    refused.set(None);
                    again_worth.set(worth_again(NoPage::Unreachable));
                    panel_state.set(Panel::Unreachable);
                }
            }
        });
    });
    // The section is built as its run's Log is pressed, and each opening
    // reads the newest page again: the hub keeps none.
    read_page.run(None);
    let older_press = Callback::new(move |()| {
        if let Some(before) = next.get_untracked() {
            read_page.run(Some(before));
        }
    });
    let again_press = Callback::new(move |()| read_page.run(reading.get_untracked().again()));
    let at = |raw: &str| shown_instant(&localizer, raw, viewer.as_ref(), zone.as_deref());
    let label = match when {
        RunTime::Ended(raw) => text_with(
            &localizer,
            msg::UI_MACHINE_RUN_LOG_HEADING_ENDED,
            &[("when", MsgArg::Text(at(&raw)))],
        ),
        RunTime::Started(raw) => text_with(
            &localizer,
            msg::UI_MACHINE_RUN_LOG_HEADING_STARTED,
            &[("when", MsgArg::Text(at(&raw)))],
        ),
        RunTime::Unknown => text(&localizer, msg::UI_MACHINE_RUN_LOG_HEADING_UNKNOWN),
    };
    let back_words = text(&localizer, msg::UI_MACHINE_RUN_LOG_BACK);
    let body = text(&localizer, msg::UI_MACHINE_RUN_LOG_BODY);
    let loading = text(&localizer, msg::UI_LOADING);
    let unreachable = text(&localizer, msg::UI_UNREACHABLE_BODY);
    let older = text(&localizer, msg::UI_OPERATION_LOG_OLDER);
    let again = text(&localizer, msg::UI_MACHINE_RUN_LOG_AGAIN);
    let notes_localizer = Arc::clone(&localizer);
    // What the operation's page says of the run's lines, from the counts
    // the last page gave: none before a page came.
    let shown_notes = move || {
        counts
            .get()
            .map_or_else(Vec::new, |(written, let_go, lost)| {
                notes_view(&notes_localizer, written, let_go, lost)
            })
    };
    let table = lines_table(
        &localizer,
        lines,
        TableName::Heading(LOG_HEADING_ID.to_owned()),
        ColumnsChoice::new("operation-log", Arc::clone(&localizer)),
    );
    let alert_localizer = Arc::clone(&localizer);
    // Each button is built again only when it comes or goes, not with each
    // reading, so focus stays on it while it stays; focus it held as it
    // goes is handed to the panel's heading, not to the page (2.4.3).
    let more = Memo::new(move |_| next.with(Option::is_some));
    let offers_again = Memo::new(move |_| again_worth.get());
    let busy = Memo::new(move |_| reading.get().in_flight());
    // The heading takes focus once it is on the page: the section opens
    // as its run's Log is pressed (2.4.3).
    let heading = NodeRef::<leptos::html::H2>::new();
    Effect::new(move |_| {
        if let Some(heading) = heading.get() {
            // A failed focus leaves focus on the Log button.
            let _ = heading.focus();
        }
    });
    view! {
        <section aria-labelledby=LOG_HEADING_ID class="mt-6">
            <h2 id=LOG_HEADING_ID tabindex="-1" node_ref=heading>
                {label}
            </h2>
            <p class=ACTIONS>
                <Button content=Content::Text(back_words.into()) on_press=back />
            </p>
            <p>{body}</p>
            <div aria-busy=move || {
                if busy.get() { "true" } else { "false" }
            }>
                {move || {
                    if busy.get() && lines.with(Vec::is_empty) {
                        view! { <p>{loading.clone()}</p> }.into_any()
                    } else if !busy.get() && panel_state.get() == Panel::Unreachable {
                        view! { <p>{unreachable.clone()}</p> }.into_any()
                    } else {
                        ().into_any()
                    }
                }}
                {move || {
                    refused.get().map(|sentence| refusal_alert(&alert_localizer, sentence))
                }}
                {move || {
                    offers_again
                        .get()
                        .then(|| {
                            let button = NodeRef::<leptos::html::Button>::new();
                            hand_focus_when_gone(button, LOG_HEADING_ID.to_owned());
                            view! {
                                <p class=ACTIONS>
                                    <Button
                                        content=Content::Text(again.clone().into())
                                        node_ref=button
                                        on_press=again_press
                                    />
                                </p>
                            }
                        })
                }}
            </div>
            {shown_notes}
            <div hidden=move || lines.with(Vec::is_empty)>{table}</div>
            {move || {
                more.get()
                    .then(|| {
                        let button = NodeRef::<leptos::html::Button>::new();
                        hand_focus_when_gone(button, LOG_HEADING_ID.to_owned());
                        view! {
                            <p class=ACTIONS>
                                <Button
                                    content=Content::Text(older.clone().into())
                                    node_ref=button
                                    on_press=older_press
                                />
                            </p>
                        }
                    })
            }}
        </section>
    }
}

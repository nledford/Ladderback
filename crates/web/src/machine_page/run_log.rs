//! A run's Log disclosure on a machine's page on the hub (§16, decision
//! 204, point 7): a button that shows a panel with the newest page of the
//! run's lines, read from the machine over the link when the panel opens,
//! and older pages when asked, in the operation page's lines table. When
//! the hub has no page it says why: the machine is offline and keeps its
//! log, runs a release that sends none, turned its hub's commands off, or
//! didn't answer in time, which is worth asking again. Which runs have one,
//! where it reads and whether to offer asking again are decided on the
//! host (`operations::hub_log`).

use std::sync::Arc;

use api::{LogLineDto, MachineRunLogDto, MsgArg};
use l10n::{Localizer, msg};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::announcer::Politeness;
use crate::components::button::Content;
use crate::components::{
    ACTIONS, Button, ColumnsChoice, Name as TableName, refusal_alert, say_refusals,
};
use crate::live::reply;
use crate::operation_page::lines_table;
use crate::operations::hub_log::{NoPage, log_url, panel_id, worth_again};
use crate::repositories::Sentence;
use crate::routes::{refused_sentence, text_with};
use crate::text;
use crate::ws::{self, Got};

/// What the panel holds while it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Panel {
    /// Nothing read yet.
    Unread,
    /// A page is on its way.
    Reading,
    /// A page or a refusal came.
    Read,
    /// The hub didn't answer.
    Unreachable,
}

/// The Log disclosure of the run `operation` on the machine `machine`.
#[component]
pub(crate) fn HubRunLog(
    localizer: Arc<Localizer>,
    machine: String,
    operation: String,
) -> impl IntoView {
    let open = RwSignal::new(false);
    let lines = RwSignal::new(Vec::<LogLineDto>::new());
    let next = RwSignal::new(None::<u64>);
    let reading = RwSignal::new(Panel::Unread);
    let refused = RwSignal::<Option<(Sentence, bool)>>::new(None);
    say_refusals(Signal::derive(move || {
        refused.get().map(|(sentence, _)| sentence)
    }));
    let panel = panel_id(&operation);
    let heading = format!("{panel}-heading");
    let base = ws::origin();
    let read_localizer = Arc::clone(&localizer);
    // Reads the page below `before`, adding its lines under those shown;
    // the first page replaces whatever showed before.
    let read_page = Callback::new(move |before: Option<u64>| {
        if reading.get_untracked() == Panel::Reading {
            return;
        }
        reading.set(Panel::Reading);
        let url = log_url(&base, &machine, &operation, before);
        let localizer = Arc::clone(&read_localizer);
        spawn_local(async move {
            let got = ws::get::<MachineRunLogDto>(&url).await;
            if reading.try_get_untracked().is_none() {
                return;
            }
            match got {
                Some(Got::Read(page)) => {
                    let added = u64::try_from(page.lines.len()).unwrap_or(u64::MAX);
                    if before.is_none() {
                        lines.set(page.lines);
                    } else {
                        lines.update(|lines| lines.extend(page.lines));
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
                    refused.set(None);
                    reading.set(Panel::Read);
                }
                Some(Got::Refused(code, args, detail)) => {
                    let sentence = refused_sentence(&localizer, code, &args, detail.as_deref());
                    refused.set(Some((sentence, worth_again(NoPage::Refused(code)))));
                    reading.set(Panel::Read);
                }
                None => reading.set(Panel::Unreachable),
            }
        });
    });
    let toggle = Callback::new(move |()| {
        let opening = !open.get_untracked();
        open.set(opening);
        // Each opening reads the newest page again: the hub keeps none.
        if opening {
            read_page.run(None);
        }
    });
    let older_press = Callback::new(move |()| {
        if let Some(before) = next.get_untracked() {
            read_page.run(Some(before));
        }
    });
    let again_press = Callback::new(move |()| read_page.run(None));
    let label = text(&localizer, msg::UI_MACHINE_RUN_LOG);
    let body = text(&localizer, msg::UI_MACHINE_RUN_LOG_BODY);
    let loading = text(&localizer, msg::UI_LOADING);
    let unreachable = text(&localizer, msg::UI_UNREACHABLE_BODY);
    let older = text(&localizer, msg::UI_OPERATION_LOG_OLDER);
    let again = text(&localizer, msg::UI_MACHINE_RUN_LOG_AGAIN);
    let table = lines_table(
        &localizer,
        lines,
        TableName::Heading(heading.clone()),
        ColumnsChoice::new("operation-log", Arc::clone(&localizer)),
    );
    let alert_localizer = Arc::clone(&localizer);
    view! {
        <Button
            content=Content::Text(label.clone().into())
            expanded=Signal::from(open)
            controls=panel.clone()
            on_press=toggle
        />
        <div id=panel hidden=move || !open.get()>
            <h3 id=heading class="sr-only">
                {label}
            </h3>
            <p>{body}</p>
            <div aria-busy=move || {
                if reading.get() == Panel::Reading { "true" } else { "false" }
            }>
                {move || match reading.get() {
                    Panel::Reading if lines.with(Vec::is_empty) => {
                        view! { <p>{loading.clone()}</p> }.into_any()
                    }
                    Panel::Unreachable => view! { <p>{unreachable.clone()}</p> }.into_any(),
                    _ => ().into_any(),
                }}
                {move || {
                    refused
                        .get()
                        .map(|(sentence, worth)| {
                            let again = again.clone();
                            view! {
                                {refusal_alert(&alert_localizer, sentence)}
                                {worth
                                    .then(|| {
                                        view! {
                                            <p class=ACTIONS>
                                                <Button
                                                    content=Content::Text(again.into())
                                                    on_press=again_press
                                                />
                                            </p>
                                        }
                                    })}
                            }
                        })
                }}
            </div>
            <div hidden=move || lines.with(Vec::is_empty)>{table}</div>
            {move || {
                next.with(Option::is_some)
                    .then(|| {
                        view! {
                            <p class=ACTIONS>
                                <Button
                                    content=Content::Text(older.clone().into())
                                    on_press=older_press
                                />
                            </p>
                        }
                    })
            }}
        </div>
    }
}

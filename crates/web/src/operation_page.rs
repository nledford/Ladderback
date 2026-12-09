//! An operation's page, the route `/operations/{id}` (technical design §4.4;
//! §16, decision 204, point 3): the operation's name as its heading, how it
//! stands, when it was queued, a link back to the Operations page, and its
//! Log section, the lines its run wrote to the daemon log, newest first, a
//! page at a time. It reads the operation through `GET
//! /api/v1/operations/{id}` and its lines through `GET
//! /api/v1/operations/{id}/log`; an operation the history doesn't know is a
//! page not found. The `@ui` scenarios of `features/ui/operation_page.feature`
//! run it.

use std::sync::Arc;

use api::{ErrorCode, LogLineDto, MsgArg, OperationDetailDto, OperationLogDto};
use l10n::{Localizer, msg};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::use_params_map;

use crate::announcer::Politeness;
use crate::components::button::Content;
use crate::components::link::rules::{Destination, LinkPlacement, Matching};
use crate::components::skeleton::rules::Awaited;
use crate::components::{
    ACTIONS, AWAITED, Button, Column, ColumnsChoice, Link, Name as TableName, Sentences, State,
    StatusBadge, Table, first_load, hand_focus_when_gone, paced, refusal_alert, say_refusals,
};
use crate::daemon_log::level_name;
use crate::live::reply;
use crate::operations::first_read::{self, FirstRead};
use crate::operations::run_log::{self, LogNote};
use crate::operations::{self, Name};
use crate::operations_page::badge_of;
use crate::repositories::Sentence;
use crate::routes::{NotFound, PageHeading, instant, refused_sentence, text_with};
use crate::text;
use crate::variants::Rem;
use crate::visit::Visit;
use crate::ws::{self, Got, Phase};

/// The `id` of the Log section's heading, which names its table and takes
/// focus when the last older lines are shown and their button goes while it
/// has focus.
const LOG_HEADING_ID: &str = "operation-log";

/// The `id` of the button that shows older lines.
const OLDER_ID: &str = "operation-log-older";

/// Sets the page's title, for the browser's tab and history.
fn set_title(title: &str) {
    if let Some(document) = web_sys::window().and_then(|window| window.document()) {
        document.set_title(title);
    }
}

/// The operation's name, as its row on the Operations page words it.
fn operation_name(localizer: &Localizer, detail: &OperationDetailDto) -> String {
    match operations::name(&detail.operation) {
        Name::Plan(plan) => plan,
        Name::Words(words) => text_with(localizer, words.id, &words.args),
    }
}

/// The address of a page of the operation `id`'s log: its newest lines, or
/// those below the line numbered `before`.
fn log_url(base: &str, id: &str, before: Option<u64>) -> String {
    let id = js_sys::encode_uri_component(id);
    match before {
        Some(before) => format!("{base}/api/v1/operations/{id}/log?before={before}"),
        None => format!("{base}/api/v1/operations/{id}/log"),
    }
}

/// The route `/operations/:id`. Another operation's address draws the page
/// anew, so its heading takes focus as any page's does after a route change.
#[component]
pub(crate) fn OperationPage(localizer: Arc<Localizer>) -> impl IntoView {
    let params = use_params_map();
    move || {
        let id = params.with(|params| params.get("id").unwrap_or_default());
        operation_view(Arc::clone(&localizer), id)
    }
}

/// What the page has of the operation.
#[derive(Clone, PartialEq)]
enum Read {
    Loading,
    Unreachable,
    Missing,
    Refused(Sentence),
    Found(Box<OperationDetailDto>),
}

fn operation_view(localizer: Arc<Localizer>, id: String) -> impl IntoView {
    let read = RwSignal::new(Read::Loading);
    // How many times the events stream has opened: a read that reached no
    // daemon is read again once the daemon answers, which an opening tells
    // the page, as on the pages that listen to it. The Log section reads
    // its first page again then too.
    let opened = RwSignal::new(0_u64);
    // Whether a read of the operation is out: one at a time, so an opening
    // while it is out is that read's to act on (`first_read`).
    let reading = StoredValue::new(false);
    let base = ws::origin();
    let url = format!(
        "{base}/api/v1/operations/{}",
        js_sys::encode_uri_component(&id)
    );
    let load_localizer = Arc::clone(&localizer);
    let load = move || {
        if reading.get_value() {
            return;
        }
        reading.set_value(true);
        let (url, localizer) = (url.clone(), Arc::clone(&load_localizer));
        spawn_local(async move {
            let got = loop {
                let sent = FirstRead::sent(opened.get_untracked());
                let got = ws::get::<OperationDetailDto>(&url).await;
                // The reader may have left the page before the answer came.
                if read.try_get_untracked().is_none() {
                    return;
                }
                if got.is_some() || !sent.again(opened.get_untracked()) {
                    break got;
                }
            };
            reading.set_value(false);
            read.set(match got {
                Some(Got::Read(detail)) => Read::Found(Box::new(detail)),
                Some(Got::Refused(ErrorCode::OperationUnknown, _, _)) => Read::Missing,
                Some(Got::Refused(code, args, detail)) => {
                    Read::Refused(refused_sentence(&localizer, code, &args, detail.as_deref()))
                }
                None => Read::Unreachable,
            });
        });
    };
    load();
    let (visit, departure) = Visit::begin();
    on_cleanup(move || drop(departure));
    ws::listen(
        &base,
        &visit,
        move || {
            opened.try_update(|count| *count = count.wrapping_add(1));
        },
        |_| {},
    );
    Effect::new(move |seen: Option<()>| {
        opened.track();
        if seen.is_some() && read.with_untracked(|read| *read == Read::Unreachable) {
            load();
        }
    });
    let missing = Memo::new(move |_| read.with(|read| *read == Read::Missing));
    let name = {
        let localizer = Arc::clone(&localizer);
        Memo::new(move |_| {
            read.with(|read| match read {
                Read::Found(detail) => Some(operation_name(&localizer, detail)),
                _ => None,
            })
        })
    };
    // The page is its title's one writer (`routes::title` gives it none): an
    // operation's until it has read the name, then the operation's name
    // (WCAG 2.4.2), and a page not found once the history doesn't know it.
    // The route's title, given again when the page learns whether the daemon
    // is a hub, would otherwise replace whichever came first.
    let title_localizer = Arc::clone(&localizer);
    Effect::new(move |_| {
        let title = if missing.get() {
            text(&title_localizer, msg::UI_NOT_FOUND_TITLE)
        } else if let Some(name) = name.get() {
            text_with(
                &title_localizer,
                msg::UI_OPERATION_PAGE_NAMED_TITLE,
                &[("name", MsgArg::Text(name))],
            )
        } else {
            text(&title_localizer, msg::UI_OPERATION_PAGE_TITLE)
        };
        set_title(&title);
    });
    let waiting = text(&localizer, msg::UI_OPERATION_PAGE_HEADING);
    let unreachable_heading = text(&localizer, msg::UI_UNREACHABLE_HEADING);
    let loading = text(&localizer, msg::UI_LOADING);
    let unreachable = text(&localizer, msg::UI_UNREACHABLE_BODY);
    let phase = Signal::derive(move || {
        read.with(|read| match read {
            Read::Loading => Phase::Loading,
            Read::Unreachable => Phase::Unreachable,
            _ => Phase::Ready,
        })
    });
    let (phase, pace) = paced(move || phase.get(), |phase| *phase == Phase::Loading);
    let refused = RwSignal::<Option<Sentence>>::new(None);
    say_refusals(refused);
    Effect::new(move |_| {
        if let Read::Refused(sentence) = read.get() {
            refused.set(Some(sentence));
        }
    });
    let back = Destination::route("/operations", Matching::Exact);
    let back_words = text(&localizer, msg::UI_OPERATION_PAGE_BACK);
    let back_localizer = Arc::clone(&localizer);
    let section_localizer = Arc::clone(&localizer);
    let not_found_localizer = Arc::clone(&localizer);
    // The heading is built once, its words following the read, so it takes
    // focus once, as the page arrives; a page not found takes its place.
    move || {
        if missing.get() {
            return view! { <NotFound localizer=Arc::clone(&not_found_localizer) /> }.into_any();
        }
        let (waiting, unreachable_heading) = (waiting.clone(), unreachable_heading.clone());
        let heading = move || {
            if phase.get() == Phase::Unreachable {
                unreachable_heading.clone()
            } else {
                name.get().unwrap_or_else(|| waiting.clone())
            }
        };
        let (loading, unreachable) = (loading.clone(), unreachable.clone());
        let localizer = Arc::clone(&section_localizer);
        let id = id.clone();
        let section = move || match phase.get() {
            Phase::Loading => first_load(loading.clone(), Awaited::table(2), pace).into_any(),
            Phase::Unreachable => view! { <p>{unreachable.clone()}</p> }.into_any(),
            Phase::Ready => match read.get_untracked() {
                Read::Found(detail) => {
                    operation_section(&localizer, &id, &detail, opened).into_any()
                }
                _ => refused
                    .get()
                    .map(|sentence| refusal_alert(&localizer, sentence))
                    .into_any(),
            },
        };
        let back = back.clone();
        let (back_words, back_localizer) = (back_words.clone(), Arc::clone(&back_localizer));
        view! {
            <PageHeading>
                <bdi>{heading}</bdi>
            </PageHeading>
            <div class=AWAITED>{section}</div>
            <p>
                {back
                    .map(|to| {
                        view! {
                            <Link to=to localizer=back_localizer placement=LinkPlacement::InText>
                                {back_words}
                            </Link>
                        }
                    })}
            </p>
        }
        .into_any()
    }
}

/// How the operation `detail` stands, when it was queued, and its Log
/// section, which reads its first page again when `opened` tells it the
/// events stream opened again.
fn operation_section(
    localizer: &Arc<Localizer>,
    id: &str,
    detail: &OperationDetailDto,
    opened: RwSignal<u64>,
) -> impl IntoView + use<> {
    let (state, label) = badge_of(localizer, &detail.operation.status);
    let zone = l10n::viewer_zone();
    let queued = text_with(
        localizer,
        msg::UI_OPERATION_PAGE_QUEUED,
        &[(
            "when",
            MsgArg::Text(instant(
                localizer,
                &detail.operation.queued_at,
                zone.as_ref(),
            )),
        )],
    );
    view! {
        <p>
            <StatusBadge state=state label=label />
        </p>
        <p>{queued}</p>
        <RunLog localizer=Arc::clone(localizer) id=id.to_owned() opened=opened />
    }
}

/// The Log section (decision 204, point 3): the newest page of the run's
/// lines, newest first, and a button that adds the next older page below
/// them while there is one, saying politely how many it added; once the
/// log is read, a sentence when older lines were let go, one when lines
/// were lost while the log was busy, and one when every line of the run is
/// gone. A first read that reached no daemon is read again each time
/// `opened` changes, and once more straight away when it changed while that
/// read was out.
#[component]
fn RunLog(localizer: Arc<Localizer>, id: String, opened: RwSignal<u64>) -> impl IntoView {
    let lines = RwSignal::new(Vec::<LogLineDto>::new());
    let next = RwSignal::new(None::<u64>);
    let let_go = RwSignal::new(0_u64);
    let lost = RwSignal::new(0_u64);
    let written = RwSignal::new(0_u64);
    // Whether a page of the log was read: until then, no count is known.
    let read_once = RwSignal::new(false);
    let phase = RwSignal::new(Phase::Loading);
    let refused = RwSignal::<Option<Sentence>>::new(None);
    say_refusals(refused);
    let reading = RwSignal::new(false);
    let base = ws::origin();
    let read_localizer = Arc::clone(&localizer);
    // Reads the page below `before`, adding its lines under those shown.
    let read_page = Callback::new(move |before: Option<u64>| {
        if reading.get_untracked() {
            return;
        }
        reading.set(true);
        let url = log_url(&base, &id, before);
        let localizer = Arc::clone(&read_localizer);
        spawn_local(async move {
            // Only the first page's read is sent again on its own
            // (`first_read`); a later page's stays the button's to ask again.
            let got = loop {
                let sent = FirstRead::sent(opened.get_untracked());
                let got = ws::get::<OperationLogDto>(&url).await;
                if phase.try_get_untracked().is_none() {
                    return;
                }
                if !first_read::retry_log(sent, before, got.is_some(), || opened.get_untracked()) {
                    break got;
                }
            };
            reading.set(false);
            match got {
                Some(Got::Read(page)) => {
                    let added = u64::try_from(page.lines.len()).unwrap_or(u64::MAX);
                    lines.update(|lines| lines.extend(page.lines));
                    let_go.set(page.let_go);
                    lost.set(page.lost);
                    written.set(page.written);
                    next.set(page.next);
                    read_once.set(true);
                    // A refusal of an earlier ask no longer stands.
                    refused.set(None);
                    phase.set(Phase::Ready);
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
                }
                Some(Got::Refused(code, args, detail)) => {
                    refused.set(Some(refused_sentence(
                        &localizer,
                        code,
                        &args,
                        detail.as_deref(),
                    )));
                    phase.set(Phase::Ready);
                }
                None => phase.set(Phase::Unreachable),
            }
        });
    });
    read_page.run(None);
    // A first read that reached no daemon is read again once the daemon
    // answers; a later page's stays the button's to ask again.
    Effect::new(move |seen: Option<()>| {
        opened.track();
        if first_read::reopen_log(
            seen.is_some(),
            || read_once.get_untracked(),
            || phase.get_untracked() == Phase::Unreachable,
        ) {
            read_page.run(None);
        }
    });

    let heading_words = text(&localizer, msg::UI_OPERATION_LOG_HEADING);
    let body = text(&localizer, msg::UI_OPERATION_LOG_BODY);
    let loading = text(&localizer, msg::UI_LOADING);
    let unreachable = text(&localizer, msg::UI_UNREACHABLE_BODY);
    let older = text(&localizer, msg::UI_OPERATION_LOG_OLDER);
    let notes_localizer = Arc::clone(&localizer);
    let table_localizer = Arc::clone(&localizer);
    let (shown_phase, pace) = paced(move || phase.get(), |phase| *phase == Phase::Loading);
    // Which notes show is decided on the host (`operations::run_log`), and
    // only from counts the page has read: a refused or failed read says
    // nothing of the run's lines.
    let notes = move || {
        if !read_once.get() {
            return Vec::new();
        }
        notes_view(&notes_localizer, written.get(), let_go.get(), lost.get())
    };
    // Built again only when the button comes or goes, not with each page
    // it adds, so focus stays on it while older lines are left.
    let more = Memo::new(move |_| next.with(Option::is_some));
    let older_press = Callback::new(move |()| {
        if let Some(before) = next.get_untracked() {
            read_page.run(Some(before));
        }
    });
    let table = lines_table(
        &table_localizer,
        lines,
        TableName::Heading(LOG_HEADING_ID.to_owned()),
        ColumnsChoice::new("operation-log", Arc::clone(&table_localizer)),
    );
    view! {
        <h2 id=LOG_HEADING_ID tabindex="-1">
            {heading_words}
        </h2>
        <p>{body}</p>
        <div class=AWAITED>
            {move || match shown_phase.get() {
                Phase::Loading => first_load(loading.clone(), Awaited::table(4), pace).into_any(),
                Phase::Unreachable => view! { <p>{unreachable.clone()}</p> }.into_any(),
                Phase::Ready => {
                    match refused.get() {
                        Some(sentence) => refusal_alert(&localizer, sentence).into_any(),
                        None => ().into_any(),
                    }
                }
            }}
        </div>
        {move || (shown_phase.get() == Phase::Ready).then(notes.clone())}
        <div hidden=move || lines.with(Vec::is_empty)>{table}</div>
        {move || {
            more.get()
                .then(|| {
                    let button = NodeRef::<leptos::html::Button>::new();
                    hand_focus_when_gone(button, LOG_HEADING_ID.to_owned());
                    // Runs as the last page takes the button away, while it
                    // is still on the page: focus it held goes to the
                    // section's heading, not to the page (2.4.3); focus the
                    // reader took elsewhere meanwhile stays there.
                    view! {
                        <p class=ACTIONS>
                            <Button
                                content=Content::Text(older.clone().into())
                                id=OLDER_ID
                                node_ref=button
                                on_press=older_press
                            />
                        </p>
                    }
                })
        }}
    }
}

/// What a run's Log says of its lines, from the counts a page of them gave
/// (`written`, `let_go`, `lost`), each a paragraph; which notes show is
/// decided on the host (`operations::run_log`). A machine's page on the hub
/// says the same of its runs (`machine_page/run_log.rs`).
pub(crate) fn notes_view(
    localizer: &Localizer,
    written: u64,
    let_go: u64,
    lost: u64,
) -> Vec<AnyView> {
    run_log::notes(written, let_go, lost)
        .into_iter()
        .map(|note| {
            let count = |id, count| text_with(localizer, id, &[("count", MsgArg::Count(count))]);
            let words = match note {
                LogNote::Gone => text(localizer, msg::UI_OPERATION_LOG_GONE),
                LogNote::LetGo(let_go) => count(msg::UI_OPERATION_LOG_LET_GO, let_go),
                LogNote::Lost(lost) => count(msg::UI_OPERATION_LOG_LOST, lost),
                LogNote::NoLines => text(localizer, msg::UI_OPERATION_LOG_NONE),
            };
            view! { <p>{words}</p> }.into_any()
        })
        .collect()
}

/// The table of the run's lines shown, newest first: when each was written,
/// its level, its source and its message; named `name`, with the Columns
/// panel `columns_choice`. A machine's page on the hub shows its runs'
/// lines in it too (`machine_page/run_log.rs`).
pub(crate) fn lines_table(
    localizer: &Arc<Localizer>,
    lines: RwSignal<Vec<LogLineDto>>,
    name: TableName,
    columns_choice: ColumnsChoice,
) -> impl IntoView + use<> {
    // The table is hidden while it has no line, and the notes say why: its
    // own empty sentence would sit hidden in the page, saying the run wrote
    // nothing even when the log could not be read.
    let sentences = Sentences {
        loading: text(localizer, msg::UI_LOADING),
        empty: String::new(),
        unreachable: text(localizer, msg::UI_UNREACHABLE_BODY),
    };
    let [at, level, source, message] = [
        msg::UI_LOG_AT,
        msg::UI_LOG_LEVEL,
        msg::UI_LOG_SOURCE,
        msg::UI_LOG_MESSAGE,
    ]
    .map(|id| text(localizer, id));
    // When a line was written, in the words and the zone the operation's
    // queued time has; the wire's text stays its `datetime`.
    let zone = l10n::viewer_zone();
    let at_localizer = Arc::clone(localizer);
    let row_header = Column::new(
        "at",
        at,
        Rem::tenths(140),
        move |row: Signal<LogLineDto>| {
            let datetime = move || row.with(|line| line.at.clone());
            let (localizer, zone) = (Arc::clone(&at_localizer), zone.clone());
            let shown =
                move || row.with(|line| run_log::written_at(&localizer, &line.at, zone.as_ref()));
            view! { <time datetime=datetime>{shown}</time> }.into_any()
        },
    );
    let level_localizer = Arc::clone(localizer);
    let columns = vec![
        Column::new(
            "level",
            level,
            Rem::tenths(70),
            move |row: Signal<LogLineDto>| {
                let localizer = Arc::clone(&level_localizer);
                (move || text(&localizer, level_name(row.with(|line| line.level)))).into_any()
            },
        ),
        Column::new(
            "source",
            source,
            Rem::tenths(120),
            |row: Signal<LogLineDto>| {
                view! { <span lang="en">{move || row.with(|line| line.source.clone())}</span> }
                    .into_any()
            },
        ),
        // A message keeps the line breaks the log wrote.
        Column::new(
            "message",
            message,
            Rem::tenths(240),
            |row: Signal<LogLineDto>| {
                view! {
                    <span class="whitespace-pre-wrap" lang="en">
                        {move || row.with(|line| line.message.clone())}
                    </span>
                }
                .into_any()
            },
        ),
    ];
    view! {
        <Table
            name=name
            columns_choice=columns_choice
            row_header=row_header
            columns=columns
            rows=Signal::derive(move || lines.get())
            key=|line: &LogLineDto| line.number
            state=State::Ready
            sentences=sentences
        />
    }
}

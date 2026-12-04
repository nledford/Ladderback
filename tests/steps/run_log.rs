//! Steps for the `@e2e` rule of `features/execution/run_log.feature`: a
//! run's own log, kept by the daemon as its run writes to the daemon log, and
//! read over HTTP a page at a time (§16, decision 204).

use std::time::{Duration, Instant};

use cucumber::then;

use super::Agent;
use super::operations_steps::exchange;

/// How long the daemon's writer may take to keep a run's lines.
const KEPT_WITHIN: Duration = Duration::from_secs(30);

/// The page of the operation `id`'s log below `before`, as JSON.
fn log_page(agent: &Agent, id: &str, before: Option<u64>) -> serde_json::Value {
    let path = match before {
        Some(before) => format!("/api/v1/operations/{id}/log?before={before}"),
        None => format!("/api/v1/operations/{id}/log"),
    };
    let (status, body) = exchange(agent, "GET", &path, "");
    assert_eq!(status, 200, "the log of {id}: {body}");
    serde_json::from_str(&body).expect("the log page is JSON")
}

/// The numbers and messages of a page's lines, in the page's order.
fn lines(page: &serde_json::Value) -> Vec<(u64, String)> {
    page["lines"]
        .as_array()
        .expect("the page's lines")
        .iter()
        .map(|line| {
            (
                line["number"].as_u64().expect("a line's number"),
                line["message"]
                    .as_str()
                    .expect("a line's message")
                    .to_owned(),
            )
        })
        .collect()
}

/// The newest page of the operation `id`'s log once its newest line says
/// the run ended: the daemon's writer keeps a run's lines a moment after the
/// run writes them.
async fn page_once_ended(agent: &Agent, id: &str) -> serde_json::Value {
    let ended = format!("operation {id} ended: ");
    let started = Instant::now();
    loop {
        let page = log_page(agent, id, None);
        if lines(&page)
            .first()
            .is_some_and(|(_, message)| message.starts_with(&ended))
        {
            return page;
        }
        assert!(
            started.elapsed() < KEPT_WITHIN,
            "the run's log never said it ended: {page}"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// The most pages `whole_log` reads before it gives up: a log of 5,000
/// lines at the route's page size and some to spare.
const MOST_PAGES: usize = 100;

/// The messages of every line of the operation `id`'s log, read a page at a
/// time once the run has ended, newest first. Each page must start below
/// the last one's oldest line, and the log must end within `MOST_PAGES`.
async fn whole_log(agent: &Agent, id: &str) -> Vec<String> {
    let mut all = lines(&page_once_ended(agent, id).await);
    for _ in 0..MOST_PAGES {
        let Some(&(oldest, _)) = all.last() else {
            return Vec::new();
        };
        let older = lines(&log_page(agent, id, Some(oldest)));
        let Some(&(top, _)) = older.first() else {
            return all.into_iter().map(|(_, message)| message).collect();
        };
        assert!(
            top < oldest,
            "the page below line {oldest} starts at line {top}"
        );
        all.extend(older);
    }
    panic!("operation {id}'s log still had lines after {MOST_PAGES} pages");
}

#[then(expr = "the operation's log lists its lines newest first, the newest saying it ended")]
async fn lists_newest_first(agent: &mut Agent) {
    let id = agent.ops.the_operation();
    let page = page_once_ended(agent, &id).await;
    let numbers: Vec<u64> = lines(&page).iter().map(|(number, _)| *number).collect();
    assert!(numbers.len() > 1, "the run wrote more than its end: {page}");
    assert!(
        numbers.windows(2).all(|pair| pair[0] > pair[1]),
        "newest first: {numbers:?}"
    );
    assert_eq!(page["let-go"], 0, "nothing let go: {page}");
}

#[then(expr = "the operation's log holds a line saying {string}, with {string} in it")]
async fn holds_a_line(agent: &mut Agent, saying: String, with: String) {
    let id = agent.ops.the_operation();
    let log = whole_log(agent, &id).await;
    assert!(
        log.iter()
            .any(|message| message.contains(&saying) && message.contains(&with)),
        "a line saying {saying:?} with {with:?}: {log:#?}"
    );
}

#[then(expr = "no line of the operation's log holds {string}")]
async fn holds_no(agent: &mut Agent, text: String) {
    let id = agent.ops.the_operation();
    let log = whole_log(agent, &id).await;
    assert!(
        log.iter().all(|message| !message.contains(&text)),
        "the run's log leaks {text:?}: {log:#?}"
    );
}

#[then("the operation's older lines are read below the newest line's number")]
async fn reads_older(agent: &mut Agent) {
    let id = agent.ops.the_operation();
    let newest = lines(&log_page(agent, &id, None));
    let (top, _) = newest.first().expect("the run's newest line");
    let older = lines(&log_page(agent, &id, Some(*top)));
    let rest: Vec<(u64, String)> = newest.iter().skip(1).cloned().collect();
    assert_eq!(older, rest, "the lines below the newest");
}

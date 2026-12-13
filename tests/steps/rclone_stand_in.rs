//! A stand-in for `rclone` that serves the scenario's repository to the
//! workers and never answers the daemon, for the `@e2e` scenario of a
//! retention read through an `rclone` server that stops answering (#346).
//!
//! The daemon lists the repository through a worker, and evaluates retention
//! in process: the stand-in tells them apart by the environment. The daemon
//! starts it with the daemon's own environment, which holds
//! [`SILENT_ADDRESS`], while a worker starts it with the worker's scrubbed
//! one, which never does (I4, `crates/adapters/engine/src/environment.rs`).
//! So a worker's stand-in serves at a REST server over the repository's
//! folder, and the daemon's at an address that takes the connection and
//! never answers.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cucumber::{given, then, when};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::events_steps::serve_with_plan;
use super::{Agent, blocking};

/// The variable that names the silent address, in the daemon's environment
/// alone.
const SILENT_ADDRESS: &str = "LADDERBACK_E2E_SILENT_RCLONE";

/// The most of one request's head the server reads.
const MAX_HEAD: usize = 64 * 1024;

/// How long a stand-in has to be gone once the preview has answered.
const GONE_WITHIN: Duration = Duration::from_secs(5);

/// What the stand-in is started as: `sh` running the script, with the
/// scenario's scratch folder as its `$0`, which names it in `ps`, and the
/// path rustic appends as `$1`. It says where it serves, then lives until it
/// is killed, in a loop rather than an `exec`, so its command line keeps
/// that name. No `${`: the configuration reads it as a template.
fn stand_in(marker: &Path, served: &str) -> String {
    format!(
        "sh -c 'at=\"${SILENT_ADDRESS}\"; [ -n \"$at\" ] || at={served}; \
         echo \"Serving restic REST API on $at\" >&2; \
         while :; do sleep 1; done' '{}'",
        marker.display()
    )
}

/// The daemon serving a plan whose repository is an `rclone:` location
/// reached through the stand-in, with the repository's own `timeout`.
#[given(
    expr = "Ladderback is serving on loopback with the plan {string}, its repository behind an rclone server that never answers the daemon, with the timeout {string}"
)]
async fn serving_behind_silent_rclone(agent: &mut Agent, plan: String, timeout: String) {
    let folder = agent.scratch().join("rclone-served");
    let served = serve_folder(PathBuf::from(&folder)).await;
    let silent = serve_silence().await;
    agent
        .events
        .env
        .push((SILENT_ADDRESS.to_owned(), format!("http://{silent}/")));
    agent.backup.location = Some("rclone:demo-remote:repo".to_owned());
    agent.backup.options = [
        (
            "rclone-command".to_owned(),
            stand_in(&marker(agent), &format!("http://{served}/")),
        ),
        ("timeout".to_owned(), timeout),
    ]
    .into();
    serve_with_plan(agent, &plan).await;
    // The scenario's repository, made by the serving step, is what the
    // workers' stand-in serves.
    let repository = agent.backup.repository.clone().expect("a repository");
    blocking(move || std::os::unix::fs::symlink(repository, folder))
        .await
        .expect("the served folder links to the repository");
}

#[then("no stand-in for rclone is left running")]
async fn no_stand_in_left(agent: &mut Agent) {
    // A daemon that ignored the signal it was sent runs on, its rclone too.
    if agent.killed_daemon.skipped {
        return;
    }
    let marker = marker(agent).display().to_string();
    let since = Instant::now();
    loop {
        let marker = marker.clone();
        let running = blocking(move || running_with(&marker)).await;
        if running.is_empty() {
            return;
        }
        assert!(
            since.elapsed() < GONE_WITHIN,
            "a stand-in for rclone is still running: {running:?}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// How long a preview's or a tool call's `rclone` has to start.
const STARTED_WITHIN: Duration = Duration::from_secs(30);

/// What the wrapped stand-in is started as, named by `marker` in `ps` as
/// [`stand_in`] is. A worker's serves `served` as that one does. The
/// daemon's is a wrapper, as a script may be: it starts a child named
/// `<marker>-child`, which never says where it serves, and waits for it
/// rather than `exec`ing it, so killing the wrapper alone would leave the
/// child running (decision 206). No `${`: the configuration reads it as a
/// template.
fn wrapped_stand_in(marker: &Path, served: &str) -> String {
    format!(
        "sh -c 'if [ -n \"${SILENT_ADDRESS}\" ]; then \
         sh -c \"while :; do sleep 1; done\" \"$0-child\" & wait; \
         else echo \"Serving restic REST API on {served}\" >&2; \
         while :; do sleep 1; done; fi' '{}'",
        marker.display()
    )
}

/// The daemon serving a plan whose repository is an `rclone:` location
/// reached, by the daemon, through the wrapped stand-in.
#[given(
    expr = "Ladderback is serving on loopback with the plan {string}, its repository behind a wrapped rclone that never says where it serves to the daemon"
)]
async fn serving_behind_wrapped_rclone(agent: &mut Agent, plan: String) {
    let folder = agent.scratch().join("rclone-served");
    let served = serve_folder(PathBuf::from(&folder)).await;
    agent
        .events
        .env
        .push((SILENT_ADDRESS.to_owned(), "never".to_owned()));
    agent.backup.location = Some("rclone:demo-remote:repo".to_owned());
    agent.backup.options = [(
        "rclone-command".to_owned(),
        wrapped_stand_in(&marker(agent), &format!("http://{served}/")),
    )]
    .into();
    serve_with_plan(agent, &plan).await;
    let repository = agent.backup.repository.clone().expect("a repository");
    blocking(move || std::os::unix::fs::symlink(repository, folder))
        .await
        .expect("the served folder links to the repository");
}

/// Asks for a forget preview without waiting for its answer, which the
/// wrapped stand-in holds up until the start's deadline, minutes away.
#[when("the owner has begun previewing forgetting")]
fn begun_previewing_forgetting(agent: &mut Agent) {
    let addr = agent.events.addr();
    // Its answer, or the connection the stop closes, is never read.
    drop(std::thread::spawn(move || {
        let body = r#"{"kind":"forget"}"#;
        let request = format!(
            "POST /api/v1/repositories/demo/maintenance/preview HTTP/1.1\r\nHost: {addr}\r\n\
             Origin: http://{addr}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\n\r\n{body}",
            body.len()
        );
        if let Ok(mut stream) = testkit::net::connect(addr) {
            let _ = std::io::Write::write_all(&mut stream, request.as_bytes());
            let _ = std::io::Read::read_to_end(&mut stream, &mut Vec::new());
        }
    }));
}

/// Waits until the wrapped stand-in's child runs: the daemon's retention
/// read is mid-start.
#[when("the wrapped rclone's child is running")]
async fn wrapped_child_running(agent: &mut Agent) {
    let child = format!("{}-child", marker(agent).display());
    let since = Instant::now();
    loop {
        let child = child.clone();
        if !blocking(move || running_with(&child)).await.is_empty() {
            return;
        }
        assert!(
            since.elapsed() < STARTED_WITHIN,
            "the wrapped rclone's child never started; the daemon's log:\n{}",
            agent.events.whole_log_if_serving().unwrap_or_default()
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[then("the wrapped rclone's child is still running")]
async fn wrapped_child_still_running(agent: &mut Agent) {
    if agent.killed_daemon.skipped {
        return;
    }
    let child = format!("{}-child", marker(agent).display());
    assert!(
        !blocking(move || running_with(&child)).await.is_empty(),
        "the wrapped rclone's child stopped"
    );
}

/// What names this scenario's stand-ins in `ps`.
pub(super) fn marker(agent: &Agent) -> PathBuf {
    agent.scratch().join("rclone-stand-in")
}

/// The command lines of the running processes that hold `marker`.
fn running_with(marker: &str) -> Vec<String> {
    let mut ps = std::process::Command::new("ps");
    let _ = ps.args(["-A", "-o", "args="]);
    let output = spawn_gate::hold(|| ps.output()).expect("ps runs");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| line.contains(marker))
        .map(str::to_owned)
        .collect()
}

/// An address that takes connections and never answers on them. It serves
/// until the runner ends.
async fn serve_silence() -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = listener.local_addr().expect("an address");
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((stream, _)) = listener.accept().await {
            held.push(stream);
        }
    });
    address
}

/// A REST server that reads the repository in `folder` as rclone's
/// `serve restic` does: `HEAD` and `GET` of the config, of a type's listing
/// and of a file, a byte range of one included. It writes nothing, and
/// refuses any other request. It serves until the runner ends.
async fn serve_folder(folder: PathBuf) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = listener.local_addr().expect("an address");
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(answer(stream, folder.clone()));
        }
    });
    address
}

/// Answers the requests of one connection, one at a time.
async fn answer(mut stream: TcpStream, folder: PathBuf) {
    while let Some(head) = read_head(&mut stream).await {
        let (status, body) = respond(&head, &folder).await;
        let length = body.len();
        let mut reply =
            format!("HTTP/1.1 {status}\r\ncontent-length: {length}\r\n\r\n").into_bytes();
        if !head.starts_with("HEAD ") {
            reply.extend_from_slice(&body);
        }
        if stream.write_all(&reply).await.is_err() {
            return;
        }
    }
}

/// The status and body of the request whose head is `head`.
async fn respond(head: &str, folder: &Path) -> (&'static str, Vec<u8>) {
    let mut request = head.lines().next().unwrap_or_default().split(' ');
    let (Some(method), Some(path)) = (request.next(), request.next()) else {
        return ("400 Bad Request", Vec::new());
    };
    if method != "GET" && method != "HEAD" {
        return ("405 Method Not Allowed", Vec::new());
    }
    let path = path.trim_start_matches('/');
    if path.split('/').any(|part| part == "..") {
        return ("400 Bad Request", Vec::new());
    }
    match path.strip_suffix('/') {
        Some(kind) => ("200 OK", listing(&folder.join(kind)).await),
        None => {
            let file = match path.split_once('/') {
                // A pack's ID is a plain hex name; anything else (an empty
                // part, an absolute path that `join` would put in place of
                // the folder) is refused, so the stand-in serves only the
                // repository's own files.
                Some(("data", id))
                    if !id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit()) =>
                {
                    folder.join("data").join(id.get(..2).unwrap_or(id)).join(id)
                }
                Some(("data", _)) => return ("400 Bad Request", Vec::new()),
                _ => folder.join(path),
            };
            match tokio::fs::read(&file).await {
                Ok(bytes) => match range(head) {
                    Some((start, end)) => (
                        "206 Partial Content",
                        bytes.get(start..=end).unwrap_or_default().to_vec(),
                    ),
                    None => ("200 OK", bytes),
                },
                Err(_) => ("404 Not Found", Vec::new()),
            }
        }
    }
}

/// The files of a type's folder, its subfolders' included (`data`'s), as
/// version 2 of the REST protocol lists them: name and size.
async fn listing(folder: &Path) -> Vec<u8> {
    let mut entries = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(mut read) = tokio::fs::read_dir(&folder).await else {
            continue;
        };
        while let Ok(Some(entry)) = read.next_entry().await {
            let Ok(metadata) = entry.metadata().await else {
                continue;
            };
            if metadata.is_dir() {
                folders.push(entry.path());
            } else {
                entries.push(serde_json::json!({
                    "name": entry.file_name().to_string_lossy(),
                    "size": metadata.len(),
                }));
            }
        }
    }
    serde_json::to_vec(&entries).expect("a listing")
}

/// The byte range a `Range: bytes=<start>-<end>` header asks for.
fn range(head: &str) -> Option<(usize, usize)> {
    head.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if !name.eq_ignore_ascii_case("range") {
            return None;
        }
        let (start, end) = value.trim().strip_prefix("bytes=")?.split_once('-')?;
        Some((start.parse().ok()?, end.parse().ok()?))
    })
}

/// A request's head: its request line and headers, up to the blank line. A
/// request here has no body.
async fn read_head(stream: &mut TcpStream) -> Option<String> {
    let mut bytes = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        let read = stream.read(&mut byte).await.ok()?;
        if read == 0 || bytes.len() > MAX_HEAD {
            return None;
        }
        bytes.extend_from_slice(&byte);
        if bytes.ends_with(b"\r\n\r\n") {
            return String::from_utf8(bytes).ok();
        }
    }
}

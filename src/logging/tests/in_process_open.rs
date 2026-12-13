//! The daemon's log while the daemon opens a repository itself, to evaluate
//! retention: rustic, its backends and OpenDAL log through the logger the
//! daemon installs, and no record of theirs shows a credential of the
//! repository (I4, #330).

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use app::ports::{RecentLogStore, RepositoryAccess, Retention};
use app::recent_log::RecentLogRing;
use domain::planning::{KeepCount, RetentionPolicy};
use domain::secrets::SecretValue;
use engine::RusticRetention;
use env_logger::{Target, WriteStyle};
use rustic_backend::BackendOptions;
use rustic_core::{ConfigOptions, Credentials, KeyOptions, Repository, RepositoryOptions};

use super::Pipe;
use crate::logging::{logger, set};

const PASSWORD: &str = "demo-scratch-password";

/// The credential in the rclone location: S3's secret key, written in the
/// connection string, as rclone allows.
const CANARY: &str = "CANARY-rclone-secret-key";

/// A repository made in `dir` with rustic itself, holding no snapshot.
fn init(dir: &Path) {
    let backends = BackendOptions::default()
        .repository(dir.to_string_lossy().into_owned())
        .to_backends()
        .unwrap();
    Repository::new(&RepositoryOptions::default().no_cache(true), &backends)
        .unwrap()
        .init(
            &Credentials::password(PASSWORD),
            &KeyOptions::default(),
            &ConfigOptions::default(),
        )
        .unwrap();
}

/// What `rclone serve restic` serves, for the requests an open and a
/// snapshot listing make: the repository in `root` over rustic's REST
/// protocol (version 2 listings), one request per connection, whatever the
/// credentials.
fn rest_server(root: PathBuf) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            answer(&root, &stream);
        }
    });
    address
}

fn answer(root: &Path, stream: &TcpStream) {
    let mut reader = BufReader::new(stream);
    let mut request = String::new();
    if reader.read_line(&mut request).is_err() {
        return;
    }
    let mut header = String::new();
    while reader.read_line(&mut header).is_ok_and(|read| read > 2) {
        header.clear();
    }
    let mut parts = request.split_whitespace();
    let (Some(method), Some(path)) = (parts.next(), parts.next()) else {
        return;
    };
    let wanted = root.join(path.trim_start_matches('/'));
    let (status, body) = if path.ends_with('/') {
        ("200 OK", listing(&wanted).into_bytes())
    } else {
        match std::fs::read(&wanted) {
            Ok(bytes) => ("200 OK", bytes),
            Err(_) => ("404 Not Found", Vec::new()),
        }
    };
    let body = if method == "HEAD" { Vec::new() } else { body };
    let mut writer = stream;
    let _ = writer.write_all(
        format!(
            "HTTP/1.1 {status}\r\ncontent-type: application/vnd.x.restic.rest.v2\r\n\
             content-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
        )
        .as_bytes(),
    );
    let _ = writer.write_all(&body);
}

/// A folder's files as a version 2 listing: `[{"name": …, "size": …}]`.
fn listing(folder: &Path) -> String {
    let entries: Vec<String> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_file())
        .map(|entry| {
            format!(
                r#"{{"name":"{}","size":{}}}"#,
                entry.file_name().to_string_lossy(),
                entry.metadata().unwrap().len()
            )
        })
        .collect();
    format!("[{}]", entries.join(","))
}

/// An `rclone:` repository whose connection string holds `credential`, as
/// the daemon opens it for a forget, with the daemon's logger installed at
/// `filter` (`RUST_LOG`): the stand-in for `rclone` says what it was asked
/// to serve, as rclone does when it fails to (`Failed to create file system
/// for ":s3,…"`), then that it serves the scratch repository, the open goes
/// on to the end, and once the engine has stopped the server, a program that
/// left the server's process group says it again while the engine drops the
/// backends. Every record of it reaches the daemon's own logger,
/// whose text this returns once the open succeeded, with the text of the
/// recent log the logger kept, a line to each line.
async fn open_logged(filter: Option<&str>, credential: &str) -> (String, String) {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("repo");
    init(&root);
    let address = rest_server(root);
    let pipe = Pipe::default();
    let recent = Arc::new(RecentLogRing::new());
    set(logger(
        filter,
        Target::Pipe(Box::new(pipe.clone())),
        WriteStyle::Never,
    )
    .recording(recent.clone()));
    // The engine appends what follows `rclone:` as the last argument, as rustic
    // does; `exec` makes the shell the server the engine stops when it is done.
    // A program of a process group of its own, which the engine's kill of the
    // server's group (decision 206) doesn't reach, holds rclone's stderr, and
    // once the server is stopped (the write end of the FIFO, which only the
    // server holds, closes) says what was asked of it again: the engine logs
    // that while it drops the server, waiting for the thread that reads the
    // stderr (I4 holds until the open is gone).
    let fifo = scratch.path().join("stopped");
    let late = scratch.path().join("late.sh");
    std::fs::write(
        &late,
        "cat \"$1\" >/dev/null; echo \"rclone was stopped serving $2\" >&2\n",
    )
    .unwrap();
    let stand_in = format!(
        "sh -c 'mkfifo \"{fifo}\"; \
         perl -e \"setpgrp(0, 0); exec @ARGV\" sh \"{late}\" \"{fifo}\" \"$1\" & \
         echo \"rclone was asked to serve $1\" >&2; \
         echo \"Serving restic REST API on http://{address}/\" >&2; \
         exec sleep 600 3>\"{fifo}\"' sh",
        fifo = fifo.display(),
        late = late.display()
    );
    let access = RepositoryAccess {
        repository: format!(
            "rclone::s3,access_key_id=demo-key-id,secret_access_key={credential}:demo-bucket/repo"
        ),
        repo_hot: None,
        password: SecretValue::new(PASSWORD),
        id: None,
        entry: None,
        options: [("rclone-command".to_owned(), stand_in)].into(),
        options_hot: Default::default(),
        options_cold: Default::default(),
        secrets: Vec::new(),
    };
    let removed = RusticRetention::new(crate::tests::lifeline_guard())
        .removes(
            &access,
            &RetentionPolicy {
                keep_last: Some(KeepCount::new(1).unwrap()),
                ..RetentionPolicy::default()
            },
            &[],
        )
        .await;
    let log = pipe.text();
    assert_eq!(removed, Ok(Vec::new()), "the open succeeds: {log}");
    // The records that name the location were written, so what a test
    // asserts of the log is about them.
    for written in [
        "password is correct",
        "rclone was asked to serve",
        "rclone was stopped serving",
    ] {
        assert!(
            log.contains(written),
            "the open's records reached the daemon's log: {log}"
        );
    }
    // The line that says where the server serves is taken as its address,
    // not logged as its output, as rustic's backend leaves it.
    assert!(
        !log.contains("rclone output: Serving restic REST API"),
        "the serving line was logged: {log}"
    );
    let kept: Vec<String> = recent
        .newest_first()
        .iter()
        .map(|line| format!("{} {}", line.source(), line.message()))
        .collect();
    let kept = kept.join("\n");
    assert!(
        kept.contains("rclone was asked to serve"),
        "the open's records reached the recent log: {kept}"
    );
    (log, kept)
}

/// At the daemon's default level, none of the open's records shows the
/// credential, in the log or in the recent log the log keeps (#618).
#[tokio::test]
async fn an_open_by_the_daemon_never_logs_a_credential_of_an_rclone_location() {
    let (log, kept) = open_logged(None, CANARY).await;
    assert!(!log.contains(CANARY), "the daemon's log leaks: {log}");
    assert!(!kept.contains(CANARY), "the recent log leaks: {kept}");
}

/// At `debug`, a credential with a `"` is masked in every record of the
/// open, in a `{:?}` form that shows the quote as `\"` too.
#[tokio::test]
async fn at_debug_an_open_by_the_daemon_never_logs_a_credential_its_debug_form_escapes() {
    let (log, kept) = open_logged(Some("debug"), "CANARY-rclone\"quoted-key").await;
    assert!(
        log.contains("starting rclone"),
        "the open's debug records were written: {log}"
    );
    assert!(!log.contains("CANARY"), "the daemon's log leaks: {log}");
    assert!(!kept.contains("CANARY"), "the recent log leaks: {kept}");
}

/// At `debug`, the engine says it starts rclone without quoting the command
/// line, which can carry a credential the redactor doesn't know, as a token
/// typed into `rclone-command` (I4, #874); nor does anything the failed start
/// logs.
#[tokio::test]
async fn at_debug_an_rclone_command_s_text_is_never_logged() {
    let canary = "CANARY-typed-token";
    let scratch = tempfile::tempdir().unwrap();
    let pipe = Pipe::default();
    set(logger(
        Some("debug"),
        Target::Pipe(Box::new(pipe.clone())),
        WriteStyle::Never,
    ));
    let stand_in = format!(
        "{} serve restic --token={canary}",
        scratch.path().join("no-such-rclone").display()
    );
    let access = RepositoryAccess {
        repository: "rclone:demo-remote:repo".to_owned(),
        repo_hot: None,
        password: SecretValue::new(PASSWORD),
        id: None,
        entry: None,
        options: [("rclone-command".to_owned(), stand_in)].into(),
        options_hot: Default::default(),
        options_cold: Default::default(),
        secrets: Vec::new(),
    };
    let removed = RusticRetention::new(crate::tests::lifeline_guard())
        .removes(&access, &RetentionPolicy::default(), &[])
        .await;
    let log = pipe.text();
    assert!(removed.is_err(), "rclone can't start: {log}");
    assert!(
        log.contains("starting rclone"),
        "the record that says rclone starts was written: {log}"
    );
    assert!(!log.contains(canary), "the daemon's log leaks: {log}");
}

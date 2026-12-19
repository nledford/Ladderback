//! Release gate scenarios with a local stand-in for GitHub.
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use cucumber::{given, then, when};

use super::{Agent, blocking};

const GATE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/release-schedule.ts");

// The fake answers reads and records the wait. It rejects every mutation.
const GH: &str = r#"#!/bin/sh
case "$1 $2" in
  'api repos/example/repo/commits/main') echo abc123 ;;
  'pr list') cat "$GATE_STATE/pulls" ;;
  'run list') cat "$GATE_STATE/ci" ;;
  'run watch') echo watched > "$GATE_STATE/watched" ;;
  *) echo 'unexpected GitHub call' >&2; exit 1 ;;
esac
"#;

fn state(agent: &Agent, name: &str, contents: &str) {
    fs::write(agent.scratch.path().join(name), contents).expect("write release fixture");
}

#[given("main's push CI is running and will pass")]
fn running(agent: &mut Agent) {
    state(agent, "ci", r#"[{"databaseId":42,"conclusion":""}]"#);
}

#[given("main's push CI has passed")]
fn passed(agent: &mut Agent) {
    state(agent, "ci", r#"[{"databaseId":42,"conclusion":"success"}]"#);
}

#[given("main's push CI has failed")]
fn failed(agent: &mut Agent) {
    state(agent, "ci", r#"[{"databaseId":42,"conclusion":"failure"}]"#);
}

#[given("a same-repository release pull request into main is open")]
fn own_pr(agent: &mut Agent) {
    state(
        agent,
        "pulls",
        r#"[{"number":12,"headRefName":"release-plz-manual","isCrossRepository":false}]"#,
    );
}

#[given("a fork's release-named pull request into main is open")]
fn fork_pr(agent: &mut Agent) {
    state(
        agent,
        "pulls",
        r#"[{"number":13,"headRefName":"release-plz-fork","isCrossRepository":true}]"#,
    );
}

#[when("the scheduled release checks main")]
async fn check(agent: &mut Agent) {
    let dir = agent.scratch.path().to_path_buf();
    if !dir.join("pulls").exists() {
        state(agent, "pulls", "[]");
    }
    state(agent, "output", "");
    let fake = dir.join("gh");
    fs::write(&fake, GH).expect("write GitHub stand-in");
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755))
        .expect("make stand-in executable");
    let output = blocking(move || {
        let path = std::env::var_os("PATH").expect("PATH");
        let path =
            std::env::join_paths(std::iter::once(dir.clone()).chain(std::env::split_paths(&path)))
                .expect("stand-in PATH");
        Command::new("node")
            .arg(GATE)
            .env("PATH", path)
            .env("GATE_STATE", &dir)
            .env("GITHUB_REPOSITORY", "example/repo")
            .env("GITHUB_OUTPUT", dir.join("output"))
            .output()
            .expect("run release gate")
    })
    .await;
    assert!(
        output.status.success(),
        "release gate failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[then("the scheduled release may proceed for the checked head")]
fn allowed(agent: &mut Agent) {
    assert_eq!(
        fs::read_to_string(agent.scratch.path().join("output")).expect("gate output"),
        "head=abc123\n"
    );
}

#[then("the release waited for main's push CI")]
fn waited(agent: &mut Agent) {
    assert!(
        agent.scratch.path().join("watched").exists(),
        "CI was not watched"
    );
}

#[then("the reason identifies the existing release pull request")]
fn identifies_pr(agent: &mut Agent) {
    let output = fs::read_to_string(agent.scratch.path().join("output")).expect("gate output");
    assert!(
        output.contains("#12"),
        "the existing pull request was not identified: {output}"
    );
}

#[then("the release is skipped with a reason")]
fn skipped(agent: &mut Agent) {
    let output = fs::read_to_string(agent.scratch.path().join("output")).expect("gate output");
    assert!(
        output.lines().any(|line| line
            .strip_prefix("reason=")
            .is_some_and(|reason| !reason.is_empty())),
        "no skip reason: {output}"
    );
    assert!(
        !output.lines().any(|line| line.starts_with("head=")),
        "a skipped release must not use a head"
    );
}

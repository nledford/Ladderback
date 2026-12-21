//! Finds the build this program comes from (§16, decision 90) and hands it to
//! the program as `LADDERBACK_BUILT_COMMIT`, `LADDERBACK_BUILT_DIRTY` and
//! `LADDERBACK_BUILT_RELEASE` (`src/lib.rs`). A packager names the commit in
//! `LADDERBACK_BUILD_COMMIT`; otherwise `git` is asked about the workspace's
//! work tree. No `git`, or no work tree of the workspace's own, is a build
//! whose commit is unknown, never a failed build. What the answers mean is
//! `src/probe.rs`, which the crate's tests test.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[path = "src/probe.rs"]
mod probe;

/// The variable a packager names the commit in.
const NAMED: &str = "LADDERBACK_BUILD_COMMIT";

fn main() {
    // At least one path, always: with none, Cargo reruns the script whenever
    // any file of the package changes.
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/probe.rs");
    println!("cargo:rerun-if-env-changed={NAMED}");
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let named = env::var(NAMED).ok().filter(|named| !named.is_empty());
    if let Some(named) = named.as_deref().filter(|named| !probe::is_commit(named)) {
        println!(
            "cargo:warning={NAMED}={named:?} is not a commit hash (7 to 64 hex digits); it is ignored"
        );
    }
    let canonical = manifest.canonicalize().ok();
    let package = canonical.as_deref().unwrap_or(manifest);
    // The crate sits inside the workspace, whose folder is the work tree's
    // top, so the probe looks for the workspace from the crate's folder up.
    let workspace = probe::workspace_root(package, |folder| {
        fs::read_to_string(folder.join("Cargo.toml")).ok()
    });
    // No `.git` in the workspace folder (a folder, or a file in a linked work
    // tree) is a source archive's build: its commit is unknown, and `git`
    // failing there is no news (decision 90).
    let checkout = workspace.join(".git").exists();
    // A packager's commit wins: `git` isn't asked.
    let asked = if named.as_deref().is_some_and(probe::is_commit) {
        None
    } else {
        // Found before `git` answers, so a change made while it answers
        // lands in a file watched and the next build runs the script.
        let watch = Watch::of(&workspace);
        Answers::of(&workspace, checkout).map(|answers| (answers, watch))
    };
    let found = probe::found(
        env!("CARGO_PKG_VERSION"),
        &workspace,
        named.as_deref(),
        asked
            .as_ref()
            .map(|(answers, _)| answers.checkout())
            .as_ref(),
    );
    if let Some((_, watch)) = &asked {
        watch.instruct(found.release);
        // Warned only once the answers came: when they didn't, `git`'s
        // failure there was warned of already.
        if let Some(warning) = watch
            .unanswered
            .as_ref()
            .and_then(|error| probe::failure(checkout, "git rev-parse --git-path …", error))
        {
            println!("{warning}");
        }
    }
    // Nothing a commit or a pull changes is watched when `git` didn't answer
    // in full, so the script runs again on the next build to ask it again
    // (#1869).
    let probed = probe::Probed {
        checkout,
        packaged: named.as_deref().is_some_and(probe::is_commit),
        answered: asked.is_some(),
        watched: asked
            .as_ref()
            .is_some_and(|(_, watch)| watch.unanswered.is_none()),
    };
    let out_dir = env::var_os("OUT_DIR").map(PathBuf::from);
    if let Some(line) = out_dir
        .as_deref()
        .and_then(|out_dir| probe::ask_again(&probed, out_dir))
    {
        println!("{line}");
    }
    for line in probe::instructions(&found) {
        println!("{line}");
    }
}

/// What `git` answered about the work tree around the workspace, its top folder
/// canonical.
struct Answers {
    top: String,
    head: String,
    tags: String,
    changes: String,
}

impl Answers {
    /// `None` when `git` couldn't answer: it isn't installed, or `workspace` is
    /// in no work tree. Why is a warning in a `checkout` (`answer`).
    fn of(workspace: &Path, checkout: bool) -> Option<Self> {
        let answer = |args: &[&str]| answer(workspace, args, checkout);
        let top = answer(&["rev-parse", "--show-toplevel"])?;
        let top = Path::new(probe::line(&top)).canonicalize().ok()?;
        Some(Self {
            top: top.to_str()?.to_owned(),
            head: answer(&["rev-parse", "HEAD"])?,
            tags: answer(&["tag", "--points-at", "HEAD"])?,
            // `--no-optional-locks`: `status` would otherwise refresh the
            // index, a file this script watches, so it ran again every build.
            changes: answer(&[
                "--no-optional-locks",
                "status",
                "--porcelain",
                "--untracked-files=no",
            ])?,
        })
    }

    fn checkout(&self) -> probe::Checkout<'_> {
        probe::Checkout {
            top: &self.top,
            head: &self.head,
            tags: &self.tags,
            changes: &self.changes,
        }
    }
}

/// What has Cargo run the script again when the answers may have changed: a
/// commit, a checkout, the release tag, the index, or a change to a tracked
/// file (so `.dirty` is right; an untracked file doesn't count). Which files
/// in the git folder, and why no other ref's, is `probe::watched`.
struct Watch {
    /// `git symbolic-ref -q HEAD`: none when HEAD is detached.
    branch: Option<String>,
    /// Whether the release tag exists.
    tag: bool,
    /// The files either answer may watch that exist, each by the name
    /// `probe::watched` gives it and where it is.
    existing: Vec<(String, PathBuf)>,
    /// The tracked files that exist.
    tracked: Vec<PathBuf>,
    /// Why `git` didn't name the git files to watch, when it didn't: then
    /// none is watched.
    unanswered: Option<probe::GitError>,
}

impl Watch {
    /// The files around `workspace` that may be watched, as they are now.
    fn of(workspace: &Path) -> Self {
        let version = env!("CARGO_PKG_VERSION");
        let branch =
            git(workspace, &["symbolic-ref", "-q", "HEAD"]).map(|branch| branch.trim().to_owned());
        let tag = git(
            workspace,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &probe::release_ref(version),
            ],
        )
        .is_some();
        // Whether the build is the release is `git`'s answer, still to come.
        let mut names: Vec<String> = [false, true]
            .into_iter()
            .flat_map(|is_release| {
                probe::watched(
                    version,
                    branch.as_deref(),
                    probe::ReleaseTag::of(is_release, tag),
                )
            })
            .flatten()
            .collect();
        names.sort();
        names.dedup();
        let mut asked = vec!["rev-parse"];
        for name in &names {
            asked.push("--git-path");
            asked.push(name);
        }
        let (in_git, unanswered) = match git_run(workspace, &asked) {
            Ok(in_git) => (in_git, None),
            Err(error) => (String::new(), Some(error)),
        };
        // `--git-path` prints one line for each path asked, in order.
        let existing = names
            .into_iter()
            .zip(in_git.lines())
            .map(|(name, path)| (name, workspace.join(path)))
            .filter(|(_, path)| path.exists())
            .collect();
        let tracked = git(workspace, &["ls-files", "-z"])
            .unwrap_or_default()
            .split('\0')
            .filter(|path| !path.is_empty())
            .map(|path| workspace.join(path))
            .filter(|path| path.exists())
            .collect();
        Self {
            branch,
            tag,
            existing,
            tracked,
            unanswered,
        }
    }

    /// Has Cargo watch the files that bear on a build that `is_release` or
    /// isn't. Of each of `probe::watched`'s groups, the first file that
    /// existed is watched: Cargo reruns a script on every build while a path
    /// it watches is missing, and only once for one deleted since.
    fn instruct(&self, is_release: bool) {
        let groups = probe::watched(
            env!("CARGO_PKG_VERSION"),
            self.branch.as_deref(),
            probe::ReleaseTag::of(is_release, self.tag),
        );
        let path = |name: &str| {
            self.existing
                .iter()
                .find(|(known, _)| known == name)
                .map(|(_, path)| path)
        };
        let chosen = probe::chosen(&groups, |name| path(name).is_some());
        let in_git = chosen.into_iter().filter_map(path);
        for path in in_git.chain(&self.tracked) {
            // A path Cargo's instructions can't carry (not UTF-8, or a line
            // break in its name) is left unwatched.
            if let Some(path) = path.to_str().filter(|path| !path.contains('\n')) {
                println!("cargo:rerun-if-changed={path}");
            }
        }
    }
}

/// What `git` printed with `args` in `folder`, or, in a `checkout`, a warning
/// why it couldn't (`probe::failure`).
fn answer(folder: &Path, args: &[&str], checkout: bool) -> Option<String> {
    git_run(folder, args)
        .map_err(|error| {
            let command = format!("git {}", args.join(" "));
            if let Some(warning) = probe::failure(checkout, &command, &error) {
                println!("{warning}");
            }
        })
        .ok()
}

/// What `git` printed with `args` in `folder`, when it ran and succeeded, for
/// the questions whose failure is an answer too (no branch, no tag).
fn git(folder: &Path, args: &[&str]) -> Option<String> {
    git_run(folder, args).ok()
}

/// What `git` printed with `args` in `folder`. A name that isn't UTF-8 (a
/// tracked file's) is read with replacement characters, so it names no path
/// that exists, and the rest are still read.
fn git_run(folder: &Path, args: &[&str]) -> Result<String, probe::GitError> {
    let output = Command::new("git")
        .args(args)
        .current_dir(folder)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => probe::GitError::Missing,
            _ => probe::GitError::Unstarted(error.to_string()),
        })?;
    if !output.status.success() {
        return Err(probe::GitError::Failed(
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

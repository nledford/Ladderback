use std::env;
use std::path::Path;
use std::process::Command;

#[path = "../../src/build_info/probe.rs"]
#[expect(
    dead_code,
    reason = "the shared probe includes daemon-only checkout diagnostics"
)]
mod probe;

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8(output.stdout).ok())
        .flatten()
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../src/build_info/probe.rs");
    println!("cargo:rerun-if-env-changed=LADDERBACK_BUILD_COMMIT");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let named = env::var("LADDERBACK_BUILD_COMMIT")
        .ok()
        .filter(|commit| probe::is_commit(commit));
    let root = root.canonicalize().unwrap_or_else(|_| root.clone());
    let found = match named.as_deref() {
        Some(commit) => probe::found(env!("CARGO_PKG_VERSION"), &root, Some(commit), None),
        None => {
            let top = git(&root, &["rev-parse", "--show-toplevel"]);
            let head = git(&root, &["rev-parse", "HEAD"]);
            let tags = git(&root, &["tag", "--points-at", "HEAD"]);
            let changes = git(
                &root,
                &[
                    "--no-optional-locks",
                    "status",
                    "--porcelain",
                    "--untracked-files=no",
                ],
            );
            match (top, head, tags, changes) {
                (Some(top), Some(head), Some(tags), Some(changes)) => {
                    let top = probe::line(&top).to_owned();
                    let head = probe::line(&head).to_owned();
                    let checkout = probe::Checkout {
                        top: &top,
                        head: &head,
                        tags: &tags,
                        changes: &changes,
                    };
                    probe::found(env!("CARGO_PKG_VERSION"), &root, None, Some(&checkout))
                }
                _ => probe::found(env!("CARGO_PKG_VERSION"), &root, None, None),
            }
        }
    };
    for instruction in probe::instructions(&found) {
        println!("{instruction}");
    }
    let mut watched = false;
    if named.is_none() && found.commit.is_some() {
        let branch = git(&root, &["symbolic-ref", "-q", "HEAD"])
            .map(|branch| probe::line(&branch).to_owned());
        let tag = git(
            &root,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &probe::release_ref(env!("CARGO_PKG_VERSION")),
            ],
        )
        .is_some();
        let groups = probe::watched(
            env!("CARGO_PKG_VERSION"),
            branch.as_deref(),
            probe::ReleaseTag::of(found.release, tag),
        );
        let failed = std::cell::Cell::new(false);
        let exists = |name: &str| match git(&root, &["rev-parse", "--git-path", name]) {
            Some(path) => root.join(probe::line(&path)).exists(),
            None => {
                failed.set(true);
                false
            }
        };
        let chosen = probe::chosen(&groups, exists);
        watched = !chosen.is_empty() && !failed.get();
        for name in chosen {
            if let Some(path) = git(&root, &["rev-parse", "--git-path", name]) {
                println!(
                    "cargo:rerun-if-changed={}",
                    root.join(probe::line(&path)).display()
                );
            } else {
                watched = false;
            }
        }
        if let Some(files) = git(&root, &["ls-files", "-z"]) {
            for file in files.split('\0').filter(|file| !file.is_empty()) {
                let path = root.join(file);
                if path.exists() {
                    println!("cargo:rerun-if-changed={}", path.display());
                } else if let Some(parent) = path.ancestors().find(|parent| parent.exists()) {
                    println!("cargo:rerun-if-changed={}", parent.display());
                }
            }
        } else {
            watched = false;
        }
    }
    let probed = probe::Probed {
        checkout: root.join(".git").exists(),
        packaged: named.is_some(),
        answered: found.commit.is_some(),
        watched,
    };
    if let Some(line) = env::var_os("OUT_DIR")
        .as_deref()
        .and_then(|out| probe::ask_again(&probed, Path::new(out)))
    {
        println!("{line}");
    }
}

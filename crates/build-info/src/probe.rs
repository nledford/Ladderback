//! What the build script makes of what it found (decision 90). The build
//! script compiles this file too (`build.rs`), so it needs nothing but `std`;
//! the crate's tests test it.

use std::path::{Path, PathBuf};

/// What `git` answered about the work tree the build runs in.
pub struct Checkout<'a> {
    /// `git rev-parse --show-toplevel`: the work tree's top folder.
    pub top: &'a str,
    /// `git rev-parse HEAD`.
    pub head: &'a str,
    /// `git tag --points-at HEAD`: one tag a line.
    pub tags: &'a str,
    /// `git status --porcelain --untracked-files=no`: one changed file a
    /// line, none when the tracked files are as the commit has them.
    pub changes: &'a str,
}

/// The build, as the program is told it.
#[derive(Debug, PartialEq, Eq)]
pub struct Found {
    /// The full commit hash, lowercase.
    pub commit: Option<String>,
    /// Whether tracked files differed from the commit.
    pub dirty: bool,
    /// Whether the commit is the one the tag `v<version>` names.
    pub release: bool,
}

/// Whether `text` is a commit hash, whole or short: 7 to 64 hex digits.
pub fn is_commit(text: &str) -> bool {
    (7..=64).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// A one-line answer of `git` without the line break that ends it, and
/// nothing else: a folder's name may end in a space.
pub fn line(answer: &str) -> &str {
    answer.strip_suffix('\n').unwrap_or(answer)
}

/// The workspace root holding `package`: `package` itself or its nearest
/// ancestor whose manifest holds a `[workspace]` table (`manifest` returns a
/// folder's `Cargo.toml` text, when it has one).
pub fn workspace_root(package: &Path, manifest: impl Fn(&Path) -> Option<String>) -> PathBuf {
    package
        .ancestors()
        .find(|folder| manifest(folder).is_some_and(|text| text.lines().any(is_workspace_table)))
        .unwrap_or(package)
        .to_path_buf()
}

/// Whether `line` is a TOML table header for the workspace table, with any
/// whitespace around the key and either bare or quoted key form.
fn is_workspace_table(line: &str) -> bool {
    let Some(header) = line.split('#').next() else {
        return false;
    };
    let Some(inner) = header
        .trim()
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    else {
        return false;
    };
    matches!(inner.trim(), "workspace" | "\"workspace\"" | "'workspace'")
}

/// The build of `version` from the workspace `workspace`: the commit a
/// packager `named`, when it is one, built as between releases and without
/// changes; otherwise what `git` said of the `checkout`, when that is the
/// workspace's own work tree and not one around it (a source archive unpacked
/// inside another repository); otherwise nothing known.
pub fn found(
    version: &str,
    workspace: &Path,
    named: Option<&str>,
    checkout: Option<&Checkout<'_>>,
) -> Found {
    if let Some(named) = named.filter(|named| is_commit(named)) {
        return Found {
            commit: Some(named.to_ascii_lowercase()),
            dirty: false,
            release: false,
        };
    }
    let unknown = Found {
        commit: None,
        dirty: false,
        release: false,
    };
    let Some(checkout) = checkout else {
        return unknown;
    };
    let head = checkout.head.trim();
    if Path::new(line(checkout.top)) != workspace || !is_commit(head) {
        return unknown;
    }
    let tag = format!("v{version}");
    Found {
        commit: Some(head.to_ascii_lowercase()),
        dirty: !checkout.changes.trim().is_empty(),
        release: checkout.tags.lines().any(|line| line.trim() == tag),
    }
}

/// The build script's instructions that hand `found` to the program, as
/// `LADDERBACK_BUILT_COMMIT` (empty when unknown), `LADDERBACK_BUILT_DIRTY`
/// and `LADDERBACK_BUILT_RELEASE` (`true` or `false`).
pub fn instructions(found: &Found) -> [String; 3] {
    [
        format!(
            "cargo:rustc-env=LADDERBACK_BUILT_COMMIT={}",
            found.commit.as_deref().unwrap_or_default()
        ),
        format!("cargo:rustc-env=LADDERBACK_BUILT_DIRTY={}", found.dirty),
        format!("cargo:rustc-env=LADDERBACK_BUILT_RELEASE={}", found.release),
    ]
}

/// Where the tag `v<version>`, which makes a build the release, stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseTag {
    /// There is no such tag.
    Missing,
    /// It names the commit being built.
    AtHead,
    /// It names another commit.
    Elsewhere,
}

impl ReleaseTag {
    /// Where the tag stands, from whether the build `is_release` and whether
    /// `git` found the tag before it answered. A tag it found only while
    /// answering was made meanwhile: it counts as missing, so the folder it
    /// was made in is watched.
    pub fn of(is_release: bool, exists: bool) -> Self {
        if !exists {
            Self::Missing
        } else if is_release {
            Self::AtHead
        } else {
            Self::Elsewhere
        }
    }
}

/// The full name of the tag that makes a build of `version` the release.
pub fn release_ref(version: &str) -> String {
    format!("refs/tags/v{version}")
}

/// Of each of `groups` (`watched`), the first path that `exists`; a group
/// with none is left out.
pub fn chosen(groups: &[Vec<String>], exists: impl Fn(&str) -> bool) -> Vec<&str> {
    groups
        .iter()
        .filter_map(|group| group.iter().map(String::as_str).find(|path| exists(path)))
        .collect()
}

/// The files in the git folder whose change may change `git`'s answers about
/// a build of `version`, as `git rev-parse --git-path` takes them, for a work
/// tree on `branch` (`git symbolic-ref -q HEAD`, none when HEAD is detached)
/// whose release tag stands at `tag`. Of each group, the build script watches
/// the first path that exists: Cargo reruns a script on every build while a
/// path it watches is missing.
///
/// The work tree's own files come first: HEAD (a checkout), HEAD's log (a
/// commit, `git reset --soft`) and the index. The branch is watched by its
/// log, which a move of the branch from any work tree appends to, and by its
/// own file only when it keeps no log: packing refs deletes that file and
/// leaves the log alone. Of the files every work tree shares, only the
/// release tag's are watched, and only while the tag can change the answer
/// (#1103): the tags folder while there is no tag to make the build the
/// release, the tag where it lives (its own file, or `packed-refs` once
/// packed) while it names HEAD, and nothing while it names another commit.
/// HEAD moving onto that commit is watched anyway; the tag moved onto HEAD
/// (`git tag -f`, or deleted and made again) is seen only once HEAD, the
/// index or a tracked file next changes. Watching the tag's own file there
/// would rerun every build whenever packing refs packs it.
pub fn watched(version: &str, branch: Option<&str>, tag: ReleaseTag) -> Vec<Vec<String>> {
    let mut groups = vec![
        vec!["HEAD".to_owned()],
        vec!["logs/HEAD".to_owned()],
        vec!["index".to_owned()],
    ];
    if let Some(branch) = branch {
        groups.push(vec![format!("logs/{branch}"), branch.to_owned()]);
    }
    match tag {
        ReleaseTag::Missing => groups.push(vec!["refs/tags".to_owned()]),
        ReleaseTag::AtHead => groups.push(vec![release_ref(version), "packed-refs".to_owned()]),
        ReleaseTag::Elsewhere => {}
    }
    groups
}

/// What the build script learned of its own run of `git`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Probed {
    /// Whether the workspace folder holds `.git` (a folder, or a file in a
    /// linked work tree). Without it the build is from a source archive,
    /// whose commit is unknown and stays so: it never asks again or warns.
    pub checkout: bool,
    /// Whether a packager named the commit: `git` isn't asked.
    pub packaged: bool,
    /// Whether `git` answered about the checkout (`Answers`).
    pub answered: bool,
    /// Whether `git` named the git files to watch (`Watch`). A known commit
    /// whose files went unwatched would stick as an unknown one does.
    pub watched: bool,
}

/// The instruction that has Cargo run the script again on the next build,
/// when `probed` is a checkout's build that no packager named and `git`
/// didn't answer in full: no file is watched then that a commit or a pull
/// would change (#1869). The path, in the script's `out_dir`, never exists,
/// and Cargo reruns a script on every build while a path it watches is
/// missing.
pub fn ask_again(probed: &Probed, out_dir: &Path) -> Option<String> {
    if !probed.checkout || probed.packaged || (probed.answered && probed.watched) {
        return None;
    }
    let path = out_dir.join("git-did-not-answer-so-ask-again");
    // A path Cargo's instructions can't carry is left unwatched, as in
    // `build.rs`: the build then keeps its unknown commit.
    path.to_str()
        .filter(|path| !path.contains('\n'))
        .map(|path| format!("cargo:rerun-if-changed={path}"))
}

/// Why `git` gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitError {
    /// No `git` was found on `PATH`.
    Missing,
    /// `git` couldn't be started, for this reason.
    Unstarted(String),
    /// `git` ran and failed, printing this on standard error.
    Failed(String),
}

/// The warning that `git` couldn't run `command`, for a build in a
/// `checkout` (`Probed::checkout`); none for a source archive's. A failure
/// carries the first line `git` printed on standard error, cut to at most
/// `FAILURE_LIMIT` characters, its last then `…`.
pub fn failure(checkout: bool, command: &str, error: &GitError) -> Option<String> {
    if !checkout {
        return None;
    }
    let reason = match error {
        GitError::Missing => {
            return Some("cargo:warning=`git` was not found; the build's commit is unknown".into());
        }
        GitError::Unstarted(reason) => reason,
        GitError::Failed(stderr) => stderr,
    };
    let first = reason.lines().map(str::trim).find(|line| !line.is_empty());
    let Some(first) = first else {
        return Some(format!(
            "cargo:warning=`{command}` failed and printed no error"
        ));
    };
    let error = if first.chars().nth(FAILURE_LIMIT).is_some() {
        let mut cut: String = first.chars().take(FAILURE_LIMIT - 1).collect();
        cut.push('…');
        cut
    } else {
        first.to_owned()
    };
    Some(format!("cargo:warning=`{command}` failed: {error}"))
}

/// The most characters of `git`'s error a warning carries.
pub const FAILURE_LIMIT: usize = 200;

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "3f937cf0a1b2c3d4e5f60718293a4b5c6d7e8f90\n";
    const WORKSPACE: &str = "/home/demo/ladderback";

    fn checkout<'a>(tags: &'a str, changes: &'a str) -> Checkout<'a> {
        Checkout {
            top: "/home/demo/ladderback\n",
            head: HEAD,
            tags,
            changes,
        }
    }

    fn at(named: Option<&str>, checkout: Option<&Checkout<'_>>) -> Found {
        found("0.3.0", Path::new(WORKSPACE), named, checkout)
    }

    fn between_releases(commit: &str) -> Found {
        Found {
            commit: Some(commit.to_owned()),
            dirty: false,
            release: false,
        }
    }

    #[test]
    fn a_commit_is_seven_to_sixty_four_hex_digits() {
        assert!(is_commit("3f937cf"));
        assert!(is_commit(&"a".repeat(64)));
        assert!(is_commit("3F937CF"));
        assert!(!is_commit("3f937c"));
        assert!(!is_commit(&"a".repeat(65)));
        assert!(!is_commit("3f937cg"));
        assert!(!is_commit("3f937cf.dirty"));
        assert!(!is_commit(""));
    }

    #[test]
    fn a_clean_checkout_of_its_release_tag_is_the_release() {
        let tagged = checkout("v0.2.0\nv0.3.0\n", "");
        assert_eq!(
            at(None, Some(&tagged)),
            Found {
                commit: Some("3f937cf0a1b2c3d4e5f60718293a4b5c6d7e8f90".to_owned()),
                dirty: false,
                release: true,
            }
        );
    }

    #[test]
    fn a_tag_of_another_version_is_not_this_release() {
        for tags in ["v0.2.0\n", "0.3.0\n", "v0.3.0-rc.1\n", "v0.3.00\n", ""] {
            assert_eq!(
                at(None, Some(&checkout(tags, ""))),
                between_releases("3f937cf0a1b2c3d4e5f60718293a4b5c6d7e8f90"),
                "{tags:?}"
            );
        }
    }

    #[test]
    fn a_changed_tracked_file_marks_the_build_dirty() {
        let changed = checkout("v0.3.0\n", " M src/main.rs\n");
        assert_eq!(
            at(None, Some(&changed)),
            Found {
                commit: Some("3f937cf0a1b2c3d4e5f60718293a4b5c6d7e8f90".to_owned()),
                dirty: true,
                release: true,
            }
        );
    }

    #[test]
    fn a_crate_inside_its_workspace_uses_the_workspaces_work_tree() {
        let inside = checkout("v0.3.0\n", "");
        assert_eq!(
            at(None, Some(&inside)),
            Found {
                commit: Some("3f937cf0a1b2c3d4e5f60718293a4b5c6d7e8f90".to_owned()),
                dirty: false,
                release: true,
            }
        );
    }

    #[test]
    fn a_work_tree_around_the_workspace_is_not_its_checkout() {
        let around = Checkout {
            top: "/home/demo\n",
            ..checkout("v0.3.0\n", "")
        };
        assert_eq!(
            at(None, Some(&around)),
            Found {
                commit: None,
                dirty: false,
                release: false,
            }
        );
    }

    #[test]
    fn a_work_tree_whose_folder_ends_in_a_space_is_its_own() {
        let spaced = Checkout {
            top: "/home/demo/ladderback \n",
            ..checkout("", "")
        };
        assert_eq!(
            found(
                "0.3.0",
                Path::new("/home/demo/ladderback "),
                None,
                Some(&spaced)
            ),
            between_releases("3f937cf0a1b2c3d4e5f60718293a4b5c6d7e8f90")
        );
    }

    #[test]
    fn the_workspace_root_is_the_nearest_ancestor_that_is_a_workspace() {
        let manifest = |folder: &Path| match folder.to_str() {
            Some("/home/demo/ladderback") => Some("[workspace]\nmembers = []\n".to_owned()),
            Some("/home/demo/ladderback/crates/build-info") => {
                Some("[package]\nname = \"build-info\"\n".to_owned())
            }
            _ => None,
        };
        assert_eq!(
            workspace_root(
                Path::new("/home/demo/ladderback/crates/build-info"),
                manifest
            ),
            PathBuf::from("/home/demo/ladderback")
        );
    }

    #[test]
    fn a_workspace_table_may_space_or_quote_its_name() {
        for header in [
            "[workspace]",
            "[ workspace ]",
            "[\tworkspace\t]",
            "[\"workspace\"]",
            "[ 'workspace' ]",
            "[workspace] # comment",
        ] {
            let manifest = |folder: &Path| {
                (folder == Path::new("/home/demo/ladderback"))
                    .then(|| format!("{header}\nmembers = []\n"))
            };
            assert_eq!(
                workspace_root(
                    Path::new("/home/demo/ladderback/crates/build-info"),
                    manifest
                ),
                PathBuf::from("/home/demo/ladderback"),
                "{header:?}"
            );
        }
    }

    #[test]
    fn a_subtable_or_other_table_is_not_the_workspace_table() {
        for header in ["[workspace.package]", "[ package ]", "[workspaces]"] {
            let manifest = |folder: &Path| {
                (folder == Path::new("/home/demo/ladderback")).then(|| format!("{header}\n"))
            };
            assert_eq!(
                workspace_root(
                    Path::new("/home/demo/ladderback/crates/build-info"),
                    manifest
                ),
                PathBuf::from("/home/demo/ladderback/crates/build-info"),
                "{header:?}"
            );
        }
    }

    #[test]
    fn a_package_without_a_workspace_around_it_is_its_own_root() {
        let manifest = |folder: &Path| {
            (folder == Path::new("/home/demo/build-info"))
                .then(|| "[package]\nname = \"build-info\"\n".to_owned())
        };
        assert_eq!(
            workspace_root(Path::new("/home/demo/build-info"), manifest),
            PathBuf::from("/home/demo/build-info")
        );
    }

    #[test]
    fn a_head_that_is_not_a_commit_is_unknown() {
        let odd = Checkout {
            head: "HEAD\n",
            ..checkout("", " M src/main.rs\n")
        };
        assert_eq!(
            at(None, Some(&odd)),
            Found {
                commit: None,
                dirty: false,
                release: false,
            }
        );
    }

    #[test]
    fn without_git_nothing_is_known() {
        assert_eq!(
            at(None, None),
            Found {
                commit: None,
                dirty: false,
                release: false,
            }
        );
    }

    #[test]
    fn a_packagers_commit_wins_over_git_and_is_between_releases() {
        let tagged = checkout("v0.3.0\n", " M src/main.rs\n");
        assert_eq!(
            at(Some("ABCDEF1234"), Some(&tagged)),
            between_releases("abcdef1234")
        );
        assert_eq!(at(Some("abcdef1"), None), between_releases("abcdef1"));
    }

    #[test]
    fn a_packagers_value_that_is_not_a_commit_is_set_aside() {
        let tagged = checkout("v0.3.0\n", "");
        for named in ["", "main", "v0.3.0", "abc"] {
            assert_eq!(
                at(Some(named), Some(&tagged)),
                at(None, Some(&tagged)),
                "{named:?}"
            );
        }
    }

    #[test]
    fn the_instructions_hand_over_each_field() {
        let found = Found {
            commit: Some("abcdef1".to_owned()),
            dirty: true,
            release: false,
        };
        assert_eq!(
            instructions(&found),
            [
                "cargo:rustc-env=LADDERBACK_BUILT_COMMIT=abcdef1".to_owned(),
                "cargo:rustc-env=LADDERBACK_BUILT_DIRTY=true".to_owned(),
                "cargo:rustc-env=LADDERBACK_BUILT_RELEASE=false".to_owned(),
            ]
        );
        let unknown = Found {
            commit: None,
            dirty: false,
            release: true,
        };
        assert_eq!(
            instructions(&unknown),
            [
                "cargo:rustc-env=LADDERBACK_BUILT_COMMIT=".to_owned(),
                "cargo:rustc-env=LADDERBACK_BUILT_DIRTY=false".to_owned(),
                "cargo:rustc-env=LADDERBACK_BUILT_RELEASE=true".to_owned(),
            ]
        );
    }

    /// The groups every work tree watches: its HEAD, HEAD's log and its index.
    fn own() -> Vec<Vec<String>> {
        vec![
            vec!["HEAD".to_owned()],
            vec!["logs/HEAD".to_owned()],
            vec!["index".to_owned()],
        ]
    }

    #[test]
    fn the_release_tag_is_named_after_the_version() {
        assert_eq!(release_ref("0.3.0"), "refs/tags/v0.3.0");
    }

    #[test]
    fn the_release_tag_stands_at_head_when_the_build_is_the_release() {
        assert_eq!(ReleaseTag::of(true, true), ReleaseTag::AtHead);
        assert_eq!(ReleaseTag::of(false, true), ReleaseTag::Elsewhere);
        assert_eq!(ReleaseTag::of(false, false), ReleaseTag::Missing);
    }

    #[test]
    fn a_release_tag_made_after_the_files_were_chosen_counts_as_missing() {
        assert_eq!(ReleaseTag::of(true, false), ReleaseTag::Missing);
    }

    #[test]
    fn of_each_group_the_first_path_that_exists_is_watched() {
        let groups = vec![
            vec!["HEAD".to_owned()],
            vec!["index".to_owned()],
            vec![
                "logs/refs/heads/work".to_owned(),
                "refs/heads/work".to_owned(),
            ],
            vec!["refs/tags/v0.3.0".to_owned(), "packed-refs".to_owned()],
        ];
        let existing = ["HEAD", "refs/heads/work", "refs/tags/v0.3.0", "packed-refs"];
        assert_eq!(
            chosen(&groups, |path| existing.contains(&path)),
            ["HEAD", "refs/heads/work", "refs/tags/v0.3.0"]
        );
    }

    #[test]
    fn a_branch_is_watched_by_its_log_before_its_own_file() {
        let mut expected = own();
        expected.push(vec![
            "logs/refs/heads/work".to_owned(),
            "refs/heads/work".to_owned(),
        ]);
        assert_eq!(
            watched("0.3.0", Some("refs/heads/work"), ReleaseTag::Elsewhere),
            expected
        );
    }

    #[test]
    fn a_detached_head_watches_no_branch() {
        assert_eq!(watched("0.3.0", None, ReleaseTag::Elsewhere), own());
    }

    #[test]
    fn while_no_release_tag_exists_a_new_tag_is_watched_for() {
        let mut expected = own();
        expected.push(vec!["refs/tags".to_owned()]);
        assert_eq!(watched("0.3.0", None, ReleaseTag::Missing), expected);
    }

    #[test]
    fn a_release_tag_at_head_is_watched_where_it_lives() {
        let mut expected = own();
        expected.push(vec![
            "refs/tags/v0.3.0".to_owned(),
            "packed-refs".to_owned(),
        ]);
        assert_eq!(watched("0.3.0", None, ReleaseTag::AtHead), expected);
    }

    const OUT: &str = "/home/demo/target/debug/build/ladderback-0123/out";

    /// A checkout's build that no packager named, which `git` answered in
    /// full.
    const ANSWERED: Probed = Probed {
        checkout: true,
        packaged: false,
        answered: true,
        watched: true,
    };

    #[test]
    fn a_build_git_did_not_answer_asks_again_on_the_next_build() {
        let unanswered = Probed {
            answered: false,
            watched: false,
            ..ANSWERED
        };
        let line = ask_again(&unanswered, Path::new(OUT)).expect("an instruction");
        let path = line
            .strip_prefix("cargo:rerun-if-changed=")
            .expect("a watched path");
        assert!(path.starts_with(OUT), "{path}");
        assert!(!Path::new(path).exists(), "{path}");
    }

    #[test]
    fn a_known_commit_whose_files_went_unwatched_asks_again() {
        let unwatched = Probed {
            watched: false,
            ..ANSWERED
        };
        assert!(ask_again(&unwatched, Path::new(OUT)).is_some());
    }

    #[test]
    fn a_build_git_answered_or_a_packager_named_does_not_ask_again() {
        assert_eq!(ask_again(&ANSWERED, Path::new(OUT)), None);
        for answered in [false, true] {
            let packaged = Probed {
                packaged: true,
                answered,
                watched: answered,
                ..ANSWERED
            };
            assert_eq!(ask_again(&packaged, Path::new(OUT)), None, "{answered}");
        }
    }

    #[test]
    fn a_source_archive_never_asks_again() {
        let archive = Probed {
            checkout: false,
            answered: false,
            watched: false,
            ..ANSWERED
        };
        assert_eq!(ask_again(&archive, Path::new(OUT)), None);
    }

    #[test]
    fn an_out_dir_cargo_cannot_carry_asks_nothing() {
        let unanswered = Probed {
            answered: false,
            ..ANSWERED
        };
        assert_eq!(
            ask_again(&unanswered, Path::new("/home/demo/tar\nget/out")),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_out_dir_that_is_not_utf8_asks_nothing() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let unanswered = Probed {
            answered: false,
            ..ANSWERED
        };
        let out = Path::new(OsStr::from_bytes(b"/home/demo/\xff/out"));
        assert_eq!(ask_again(&unanswered, out), None);
    }

    fn failed(stderr: &str) -> GitError {
        GitError::Failed(stderr.to_owned())
    }

    #[test]
    fn a_git_failure_is_named_by_its_command_and_first_line() {
        assert_eq!(
            failure(
                true,
                "git rev-parse HEAD",
                &failed("fatal: detected dubious ownership in repository at '/srv'\nTo add an exception...\n")
            ),
            Some("cargo:warning=`git rev-parse HEAD` failed: fatal: detected dubious ownership in repository at '/srv'".to_owned())
        );
        assert_eq!(
            failure(true, "git status", &failed("")),
            Some("cargo:warning=`git status` failed and printed no error".to_owned())
        );
    }

    #[test]
    fn blank_lines_before_a_git_error_are_skipped_and_it_is_trimmed() {
        assert_eq!(
            failure(true, "git status", &failed("\n  \n  fatal: no  \nmore\n")),
            Some("cargo:warning=`git status` failed: fatal: no".to_owned())
        );
    }

    #[test]
    fn git_that_cannot_start_is_named_by_its_reason() {
        assert_eq!(
            failure(
                true,
                "git status",
                &GitError::Unstarted("Permission denied (os error 13)".to_owned())
            ),
            Some("cargo:warning=`git status` failed: Permission denied (os error 13)".to_owned())
        );
    }

    #[test]
    fn a_missing_git_is_one_short_warning() {
        assert_eq!(
            failure(true, "git status", &GitError::Missing),
            Some("cargo:warning=`git` was not found; the build's commit is unknown".to_owned())
        );
    }

    #[test]
    fn a_source_archive_never_warns() {
        for error in [GitError::Missing, failed("fatal: not a git repository")] {
            assert_eq!(failure(false, "git status", &error), None, "{error:?}");
        }
    }

    /// The error `failure` carries for `stderr`.
    fn carried(stderr: &str) -> String {
        failure(true, "git status", &failed(stderr))
            .expect("a warning")
            .strip_prefix("cargo:warning=`git status` failed: ")
            .expect("the error")
            .to_owned()
    }

    #[test]
    fn a_git_error_of_the_limit_is_kept_whole() {
        let whole = "é".repeat(FAILURE_LIMIT);
        assert_eq!(carried(&whole), whole);
    }

    #[test]
    fn a_long_git_error_is_cut_to_the_limit() {
        for length in [FAILURE_LIMIT + 1, FAILURE_LIMIT + 50] {
            let error = carried(&"é".repeat(length));
            assert_eq!(error.chars().count(), FAILURE_LIMIT, "{length}");
            assert_eq!(
                error,
                format!("{}…", "é".repeat(FAILURE_LIMIT - 1)),
                "{length}"
            );
        }
    }
}

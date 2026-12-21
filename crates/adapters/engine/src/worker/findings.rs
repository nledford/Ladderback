//! What a check sends of what it found (technical design §4.1; §16,
//! decision 51; #2180). rustic 0.14's `CheckError` tells the person to run a
//! command in seven of its findings: six end "To repair: 'rustic repair
//! index'", and `PackTimeNotSet` ends "Run prune to correct this!". I5
//! forbids both on a repository Ladderback maintains, so those seven are
//! worded by Ladderback instead ([`PackFinding`]): packs no index lists
//! become one counted note, and the rest travel as their facts. Every other
//! finding goes in rustic's words without any advice to run a command
//! ([`without_advice`]), which also cuts the advice an error of
//! rustic_core's carries inside one.
//!
//! `CheckError` lives in a `pub(crate)` module of rustic_core, so its
//! variants can't be named: a finding is told by its `Debug` form, which
//! names its variant and writes its fields, the pack's full ID among them.

use std::collections::BTreeSet;
use std::fmt::{Debug, Display};

use rustic_core::Id;

use api::{
    IndexFinding, IndexGap, PackFinding, PackMark, SHORT_PACK_ID, WarningCode, without_advice,
};

use super::convert::finding_code;
use super::index_scan::IndexScan;

/// How one of a check's findings is sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Finding {
    /// A pack no index lists, rustic's `PackNotReferenced` or
    /// `HotPackNotReferenced`: counted into the check's one note.
    Unindexed,
    /// A finding Ladderback words: a pack the index and the storage disagree
    /// about, rustic's `PackSizeMismatchIndex`, `HotPackSizeMismatchIndex`,
    /// `NoPack` or `NoHotPack`, or a pack marked without a time, rustic's
    /// `PackTimeNotSet`.
    Worded(PackFinding),
    /// Any other finding, in rustic's words without any advice to run a
    /// command.
    Passed(String),
    /// Data a snapshot uses that the index the check walked doesn't list
    /// (#2165).
    NotInIndex(Missing),
    /// rustic's `ErrorCheckingTrees` for any other cause: the walk through
    /// the snapshots' trees stopped there, in rustic's words without the
    /// advice.
    WalkStopped(String),
}

/// A piece of data a snapshot uses that the index the check walked doesn't
/// list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Missing {
    /// A tree, rustic's `SubTreeMissingInIndex`, by its full ID.
    Tree(Id),
    /// A file's data, rustic's `FileBlobNotInIndex`, by its full ID.
    Data(Id),
    /// The tree that stopped rustic's walk through the snapshots' trees,
    /// its `ErrorCheckingTrees` whose cause is a tree the index doesn't
    /// list, by the first [`SHORT_PACK_ID`] hex digits of its ID, rustic's
    /// only words for it.
    Stopped(String),
}

/// rustic 0.14's words for a tree the index doesn't list, as its `Debug`
/// form writes the error at the start of an `ErrorCheckingTrees`, its cause
/// the outermost error.
const TREE_NOT_IN_INDEX: &str = "ErrorCheckingTrees { source: RusticError { kind: Internal, guidance: \"Tree ID `{tree_id}` not found in index\", ";

/// How that error's `Debug` form writes its context, the tree's short ID,
/// and that it has no cause of its own.
const TREE_ID_CONTEXT: (&str, &str) = ("context: [(\"tree_id\", \"", "\")], source: None, ");

/// How `found`, one of rustic's check findings, is sent. A finding whose
/// fields don't read as rustic 0.14 writes them goes in rustic's words,
/// without the advice.
#[cfg(test)]
fn finding(found: &(impl Debug + Display)) -> Finding {
    finding_of(&format!("{found:?}"), found)
}

/// How `found`, whose `Debug` form is `debug`, is sent, as `finding` says.
fn finding_of(debug: &str, found: &impl Display) -> Finding {
    let worded = match variant(debug) {
        "SubTreeMissingInIndex" => {
            return blob_id(debug, "TreeId(").map_or_else(
                || Finding::Passed(without_advice(&found.to_string())),
                |id| Finding::NotInIndex(Missing::Tree(id)),
            );
        }
        "FileBlobNotInIndex" => {
            return blob_id(debug, "DataId(").map_or_else(
                || Finding::Passed(without_advice(&found.to_string())),
                |id| Finding::NotInIndex(Missing::Data(id)),
            );
        }
        "ErrorCheckingTrees" => {
            return tree_not_in_index(debug).map_or_else(
                || Finding::WalkStopped(without_advice(&found.to_string())),
                |short| Finding::NotInIndex(Missing::Stopped(short)),
            );
        }
        "PackNotReferenced" | "HotPackNotReferenced" => return Finding::Unindexed,
        "PackSizeMismatchIndex" => sized(debug, false),
        "HotPackSizeMismatchIndex" => sized(debug, true),
        "NoPack" => missing(debug, false),
        "NoHotPack" => missing(debug, true),
        "PackTimeNotSet" => pack(debug).map(|pack| PackFinding::TimeUnset { pack }),
        _ => None,
    };
    worded.map_or_else(
        || Finding::Passed(without_advice(&found.to_string())),
        Finding::Worded,
    )
}

/// The name of the variant a finding's `Debug` form starts with.
fn variant(debug: &str) -> &str {
    debug.split([' ', '{', '(']).next().unwrap_or_default()
}

/// The full ID of the blob a `SubTreeMissingInIndex` or `FileBlobNotInIndex`
/// names, from its `Debug` form, whose last field is `blob_id: TreeId(…)`
/// or `blob_id: DataId(…)`, `newtype` saying which. It is read from the
/// end, since the path before it is the snapshot's and may hold anything.
fn blob_id(debug: &str, newtype: &str) -> Option<Id> {
    let at = debug.rfind(" blob_id: ")?;
    let hex = debug
        .get(at.saturating_add(" blob_id: ".len())..)?
        .strip_prefix(newtype)?
        .strip_suffix(") }")?;
    full_id(hex)
}

/// The full ID of the cold half's pack a `NoPack` or `PackSizeMismatchIndex`
/// names, from its `Debug` form: a pack the storage doesn't hold as the
/// index lists it, so its data can't be read. The hot half's are left out:
/// the cold half holds the same data.
fn pack_gone(debug: &str) -> Option<Id> {
    match variant(debug) {
        "NoPack" | "PackSizeMismatchIndex" => full_id(pack_hex(debug)?),
        _ => None,
    }
}

/// The short ID of the tree an `ErrorCheckingTrees` names, when its cause is
/// exactly rustic 0.14's error for a tree the index doesn't list, and
/// nothing else: a tree that couldn't be read, decrypted or parsed is no
/// finding of the index.
fn tree_not_in_index(debug: &str) -> Option<String> {
    let rest = debug.strip_prefix(TREE_NOT_IN_INDEX)?;
    let (start, end) = TREE_ID_CONTEXT;
    let at = rest.find(" context: ")?;
    let context = rest.get(at.saturating_add(1)..)?.strip_prefix(start)?;
    let short = context.get(..SHORT_PACK_ID)?;
    let hex = short
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    (hex && context.get(SHORT_PACK_ID..)?.starts_with(end)).then(|| short.to_owned())
}

/// Whether `hex` is a full ID: 64 lowercase hex digits.
fn full_hex(hex: &str) -> bool {
    hex.len() == 64
        && hex
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// The ID `hex` writes, when it is a full ID.
fn full_id(hex: &str) -> Option<Id> {
    if full_hex(hex) {
        hex.parse().ok()
    } else {
        None
    }
}

/// A pack the storage holds at another size than the index lists, read
/// from its `Debug` form: `{ id: …, mark: …, index_size: …, size: … }`.
fn sized(debug: &str, hot: bool) -> Option<PackFinding> {
    Some(PackFinding::Mismatch {
        hot,
        mark: mark(debug)?,
        pack: pack(debug)?,
        listed: field(debug, "index_size")?.parse().ok()?,
        found: Some(field(debug, "size")?.parse().ok()?),
    })
}

/// A pack the index lists that the storage doesn't hold, read from its
/// `Debug` form: `{ id: …, mark: …, size: … }`.
fn missing(debug: &str, hot: bool) -> Option<PackFinding> {
    Some(PackFinding::Mismatch {
        hot,
        mark: mark(debug)?,
        pack: pack(debug)?,
        listed: field(debug, "size")?.parse().ok()?,
        found: None,
    })
}

/// How the index marks the pack, from rustic's `IndexMarkType` in a
/// finding's `Debug` form.
fn mark(debug: &str) -> Option<PackMark> {
    match field(debug, "mark")? {
        "None" => Some(PackMark::None),
        "Delete" => Some(PackMark::Delete),
        "Recover" => Some(PackMark::Recover),
        _ => None,
    }
}

/// The short form of the pack's ID in a finding's `Debug` form, where it is
/// the full ID, bare or as `PackId(…)`: its first [`SHORT_PACK_ID`] hex
/// digits.
fn pack(debug: &str) -> Option<String> {
    let hex = pack_hex(debug)?;
    if full_hex(hex) {
        hex.get(..SHORT_PACK_ID).map(str::to_owned)
    } else {
        None
    }
}

/// The pack's ID in a finding's `Debug` form, bare or as `PackId(…)`.
fn pack_hex(debug: &str) -> Option<&str> {
    let id = field(debug, "id")?;
    Some(
        id.strip_prefix("PackId(")
            .and_then(|inner| inner.strip_suffix(')'))
            .unwrap_or(id),
    )
}

/// The value of the field `name` in a derived `Debug` form: what follows
/// ` name: ` up to the next `,` or space.
fn field<'a>(debug: &'a str, name: &str) -> Option<&'a str> {
    let label = format!(" {name}: ");
    let at = debug.find(&label)?;
    let rest = debug.get(at.saturating_add(label.len())..)?;
    rest.split([',', ' ']).next()
}

/// What a check sends of its findings, and how it counts them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CheckReport {
    /// Each warning's code and detail, in the order sent: the errors first,
    /// each in the order rustic found it, then the note of packs no index
    /// lists, then the rest. An operation keeps only its first warnings
    /// (§4.1), and rustic finds the packs to tidy before the damage in the
    /// trees, so a check that found more than that would otherwise keep
    /// none of the errors it counts.
    pub(crate) sent: Vec<(WarningCode, String)>,
    /// The findings at rustic's error level.
    pub(crate) errors: u64,
    /// The findings at rustic's warning level, the packs no index lists
    /// counted once, as their one note.
    pub(crate) warnings: u64,
    /// The pieces of data snapshots use that no index file lists, each
    /// counted once.
    pub(crate) index_incomplete: u64,
    /// The pieces of data snapshots use that the index lists only in packs
    /// a prune marked, each counted once.
    pub(crate) awaiting_recovery: u64,
    /// Whether the walk through the snapshots' trees ran to its end: rustic
    /// stops it at its first `ErrorCheckingTrees`, leaving the trees after
    /// it unread, so a check whose walk stopped may have missed data.
    pub(crate) trees_walked: bool,
    /// The cold half's packs the index lists as live or marked for recovery
    /// that the storage doesn't hold as it lists them, each counted once
    /// (#2234).
    pub(crate) packs_missing: u64,
}

/// The data snapshots use that the index the check walked doesn't list,
/// counted by kind, each piece once, with rustic's words for the first of
/// each kind: never a message for every piece, however many rustic found.
struct Gaps {
    /// The marked packs prune keeps, from the scan, once something is
    /// missing.
    scan: IndexScan,
    /// The cold half's packs the storage doesn't hold as the index lists.
    gone: BTreeSet<Id>,
    /// The full IDs of the trees and the data counted.
    trees: BTreeSet<Id>,
    data: BTreeSet<Id>,
    /// The short IDs of the trees that stopped the walk counted.
    stopped: BTreeSet<String>,
    incomplete: Tally,
    awaiting: Tally,
}

/// How many pieces of data of one kind, and rustic's words for the first.
type Tally = (u64, Option<String>);

impl Gaps {
    fn new(scan: IndexScan, gone: BTreeSet<Id>) -> Gaps {
        Gaps {
            scan,
            gone,
            trees: BTreeSet::new(),
            data: BTreeSet::new(),
            stopped: BTreeSet::new(),
            incomplete: (0, None),
            awaiting: (0, None),
        }
    }

    /// Counts `missing`, which rustic found in `words`, unless it was
    /// counted already: rustic names a tree two folders hold, or a blob two
    /// files hold, once for each, and the tree that stopped its walk again,
    /// by its short ID, after its full ID. A short ID repeats only a tree's.
    /// It awaits recovery when a marked pack that prune keeps lists it and
    /// the storage still holds that pack; a pack `gone` brings nothing back.
    fn add(&mut self, missing: &Missing, words: impl FnOnce() -> String) {
        let new = match missing {
            Missing::Tree(id) => self.trees.insert(*id),
            Missing::Data(id) => self.data.insert(*id),
            Missing::Stopped(short) => {
                let lowest = format!("{short:0<64}").parse::<Id>().ok();
                let repeats = lowest.is_some_and(|lowest| {
                    self.trees
                        .range(lowest..)
                        .next()
                        .is_some_and(|tree| tree.to_string() == *short)
                });
                !repeats && self.stopped.insert(short.clone())
            }
        };
        if !new {
            return;
        }
        let held = |pack: &Id| !self.gone.contains(pack);
        let recoverable = match missing {
            Missing::Tree(id) | Missing::Data(id) => self.scan.holders(*id).any(held),
            Missing::Stopped(short) => self.scan.tree_holders(short).any(held),
        };
        let (count, first) = if recoverable {
            &mut self.awaiting
        } else {
            &mut self.incomplete
        };
        *count = count.saturating_add(1);
        if first.is_none() {
            *first = Some(words());
        }
    }
}

/// One warning for each kind found, the data no index file lists first.
fn summaries(incomplete: &Tally, awaiting: &Tally) -> Vec<(WarningCode, String)> {
    [
        (IndexGap::Incomplete, incomplete),
        (IndexGap::AwaitingRecovery, awaiting),
    ]
    .into_iter()
    .filter(|(_, (count, _))| *count > 0)
    .map(|(gap, (count, first))| {
        let found = IndexFinding {
            gap,
            count: *count,
            first: first.clone().unwrap_or_default(),
        };
        (found.code(), found.detail())
    })
    .collect()
}

/// What a check that found `findings`, each with its rustic level, sends
/// and counts. A finding is worded, or folded into the note, only at the
/// level rustic 0.14 reports it at, which its code says; at another level
/// it goes in rustic's words, without the advice, at the level reported,
/// so a level rustic raises is never lowered.
///
/// Data a snapshot uses that the index doesn't list is folded into one
/// warning for each kind, sent before everything else: `scan`, run only
/// when there is such data or a pack gone, tells data no index file lists
/// from data only marked packs hold (#2165), and a pack gone that the
/// index lists as live or marked for recovery from one every earliest
/// listing marks for deletion, which isn't counted missing (#2234). The
/// findings are read twice: first for the packs gone from storage and
/// whether any data is missing, then to send them. The error that stopped
/// the walk through the trees is sent as well, in rustic's words, since it
/// says the walk stopped.
pub(crate) fn check_report<L: Debug, F: Debug + Display>(
    findings: &[(L, F)],
    scan: impl FnOnce() -> IndexScan,
) -> CheckReport {
    let mut gone = BTreeSet::new();
    let mut any_missing = false;
    for (level, found) in findings {
        let debug = format!("{found:?}");
        gone.extend(pack_gone(&debug));
        any_missing |= finding_code(level) == WarningCode::CheckError
            && matches!(finding_of(&debug, found), Finding::NotInIndex(_));
    }
    let scan = if any_missing || !gone.is_empty() {
        scan()
    } else {
        IndexScan::default()
    };
    let packs_missing = gone.iter().filter(|pack| !scan.deletes(pack)).count();
    let mut gaps = Gaps::new(scan, gone);
    let mut errors = Vec::new();
    let mut rest = Vec::new();
    let mut unindexed = 0_u64;
    let mut trees_walked = true;
    for (level, found) in findings {
        let code = finding_code(level);
        let is_error = code == WarningCode::CheckError;
        let found_as = finding_of(&format!("{found:?}"), found);
        if matches!(
            found_as,
            Finding::NotInIndex(Missing::Stopped(_)) | Finding::WalkStopped(_)
        ) {
            trees_walked = false;
        }
        let sent = match found_as {
            Finding::Unindexed if !is_error => {
                unindexed = unindexed.saturating_add(1);
                continue;
            }
            Finding::NotInIndex(missing) if is_error => {
                gaps.add(&missing, || without_advice(&found.to_string()));
                if !matches!(missing, Missing::Stopped(_)) {
                    continue;
                }
                (code, without_advice(&found.to_string()))
            }
            Finding::WalkStopped(words) => (code, words),
            Finding::Worded(worded) if worded.is_error() == is_error => {
                (worded.code(), worded.detail())
            }
            Finding::Passed(words) => (code, words),
            Finding::Unindexed | Finding::Worded(_) | Finding::NotInIndex(_) => {
                (code, without_advice(&found.to_string()))
            }
        };
        if is_error {
            errors.push(sent);
        } else {
            rest.push(sent);
        }
    }
    let note = (unindexed > 0).then(|| {
        let note = PackFinding::Unindexed { count: unindexed };
        (note.code(), note.detail())
    });
    let count = |sent: &[(WarningCode, String)]| u64::try_from(sent.len()).unwrap_or(u64::MAX);
    let summaries = summaries(&gaps.incomplete, &gaps.awaiting);
    CheckReport {
        errors: count(&errors).saturating_add(count(&summaries)),
        warnings: count(&rest).saturating_add(u64::from(note.is_some())),
        sent: summaries
            .into_iter()
            .chain(errors)
            .chain(note)
            .chain(rest)
            .collect(),
        index_incomplete: gaps.incomplete.0,
        awaiting_recovery: gaps.awaiting.0,
        trees_walked,
        packs_missing: u64::try_from(packs_missing).unwrap_or(u64::MAX),
    }
}

#[cfg(test)]
mod tests {
    use std::fmt;

    use super::*;

    /// An ID as rustic writes it in `Debug`: its hex digits, bare.
    struct Hex(&'static str);

    impl Debug for Hex {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(self.0)
        }
    }

    #[derive(Debug)]
    #[expect(dead_code, reason = "only the Debug form is read")]
    struct PackId(Hex);

    /// rustic's `IndexMarkType`, and a mark it doesn't have.
    #[derive(Debug)]
    enum Mark {
        None,
        Delete,
        Recover,
        Marked,
    }

    /// A value whose `Debug` form is its text, bare.
    struct Bare(&'static str);

    impl Debug for Bare {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(self.0)
        }
    }

    /// Stands in for rustic's `CheckError`, which can't be named, with the
    /// same `Debug` form: the engine's tests pin it against rustic's own.
    #[derive(Debug)]
    #[expect(dead_code, reason = "only the Debug and Display forms are read")]
    enum StandIn {
        PackNotReferenced {
            id: Hex,
        },
        HotPackNotReferenced {
            id: PackId,
        },
        PackSizeMismatchIndex {
            id: Hex,
            mark: Mark,
            index_size: u32,
            size: u32,
        },
        HotPackSizeMismatchIndex {
            id: Hex,
            mark: Mark,
            index_size: u32,
            size: u32,
        },
        NoHotPack {
            id: PackId,
            mark: Mark,
            size: u32,
        },
        NoPack {
            id: PackId,
            mark: Mark,
            size: u32,
        },
        PackTimeNotSet {
            id: PackId,
        },
        HotDataPack {
            id: PackId,
        },
    }

    impl Display for StandIn {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                Self::PackTimeNotSet { .. } => {
                    f.write_str("pack 5ca1ab1e: No time is set! Run prune to correct this!")
                }
                _ => f.write_str("pack 5ca1ab1e. To repair: 'rustic repair index'."),
            }
        }
    }

    const FULL: &str = "5ca1ab1e00112233445566778899aabbccddeeff00112233445566778899aabb";

    fn pack() -> PackId {
        PackId(Hex(FULL))
    }

    fn mismatch(hot: bool, mark: PackMark, listed: u64, found: Option<u64>) -> Finding {
        Finding::Worded(PackFinding::Mismatch {
            hot,
            mark,
            pack: "5ca1ab1e".to_owned(),
            listed,
            found,
        })
    }

    #[test]
    fn packs_no_index_lists_are_counted_not_worded() {
        assert_eq!(
            finding(&StandIn::PackNotReferenced { id: Hex(FULL) }),
            Finding::Unindexed
        );
        assert_eq!(
            finding(&StandIn::HotPackNotReferenced { id: pack() }),
            Finding::Unindexed
        );
    }

    #[test]
    fn a_pack_the_index_and_the_storage_disagree_about_is_its_facts() {
        assert_eq!(
            finding(&StandIn::PackSizeMismatchIndex {
                id: Hex(FULL),
                mark: Mark::None,
                index_size: 4096,
                size: 5000,
            }),
            mismatch(false, PackMark::None, 4096, Some(5000))
        );
        assert_eq!(
            finding(&StandIn::HotPackSizeMismatchIndex {
                id: Hex(FULL),
                mark: Mark::Delete,
                index_size: 4096,
                size: 0,
            }),
            mismatch(true, PackMark::Delete, 4096, Some(0))
        );
        assert_eq!(
            finding(&StandIn::NoPack {
                id: pack(),
                mark: Mark::Recover,
                size: 4096,
            }),
            mismatch(false, PackMark::Recover, 4096, None)
        );
        assert_eq!(
            finding(&StandIn::NoHotPack {
                id: pack(),
                mark: Mark::Delete,
                size: 4096,
            }),
            mismatch(true, PackMark::Delete, 4096, None)
        );
    }

    /// rustic's `PackTimeNotSet` tells the person to run prune; it is
    /// worded by Ladderback, as its facts.
    #[test]
    fn a_pack_marked_without_a_time_is_its_facts() {
        assert_eq!(
            finding(&StandIn::PackTimeNotSet { id: pack() }),
            Finding::Worded(PackFinding::TimeUnset {
                pack: "5ca1ab1e".to_owned()
            })
        );
    }

    /// A finding of a kind Ladderback doesn't word goes in rustic's words,
    /// without the advice to run a command.
    #[test]
    fn another_finding_goes_in_rustics_words() {
        assert_eq!(
            finding(&StandIn::HotDataPack { id: pack() }),
            Finding::Passed("pack 5ca1ab1e.".to_owned())
        );
    }

    /// A finding whose fields don't read as rustic 0.14 writes them, as a
    /// newer rustic's might, isn't guessed at: it goes in rustic's words,
    /// without the advice.
    #[test]
    fn a_finding_whose_fields_dont_read_goes_in_rustics_words() {
        let passed = Finding::Passed("pack 5ca1ab1e.".to_owned());
        for id in [
            "5ca1ab1e",
            "5ca1ab1e00112233445566778899aabbccddeeff00112233445566778899aabbz",
            "5ca1ab1g00112233445566778899aabbccddeeff00112233445566778899aabb",
        ] {
            assert_eq!(
                finding(&StandIn::NoPack {
                    id: PackId(Hex(id)),
                    mark: Mark::None,
                    size: 4096,
                }),
                passed,
                "{id}"
            );
            assert_eq!(
                finding(&StandIn::PackTimeNotSet {
                    id: PackId(Hex(id))
                }),
                Finding::Passed("pack 5ca1ab1e: No time is set!".to_owned()),
                "{id}"
            );
        }
        let odd = [
            Odd::NoPack {
                id: pack(),
                mark: Mark::None,
                size: Bare("unknown"),
            },
            Odd::NoPack {
                id: pack(),
                mark: Mark::Marked,
                size: Bare("4096"),
            },
            Odd::NoPack {
                id: pack(),
                mark: Mark::None,
                size: Bare("-1"),
            },
            Odd::PackSizeMismatchIndex {
                id: pack(),
                mark: Mark::None,
                size: 4096,
            },
            Odd::NoPackAtAll,
        ];
        for odd in odd {
            assert_eq!(finding(&odd), passed, "{odd:?}");
        }
    }

    /// A finding with fields rustic 0.14 doesn't write: what a newer
    /// rustic, or a hostile `Debug`, might give.
    #[derive(Debug)]
    #[expect(dead_code, reason = "only the Debug and Display forms are read")]
    enum Odd {
        NoPack { id: PackId, mark: Mark, size: Bare },
        PackSizeMismatchIndex { id: PackId, mark: Mark, size: u32 },
        NoPackAtAll,
    }

    impl Display for Odd {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("pack 5ca1ab1e. To repair: 'rustic repair index'.")
        }
    }

    #[derive(Debug)]
    enum Level {
        Warn,
        Error,
    }

    /// A finding as rustic would report it, with its own words.
    #[derive(Debug)]
    #[expect(dead_code, reason = "only the Debug and Display forms are read")]
    enum Found {
        PackNotReferenced { id: Hex },
        NoPack { id: PackId, mark: Mark, size: u32 },
        Other(&'static str),
    }

    impl Display for Found {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                Self::Other(words) => f.write_str(words),
                _ => f.write_str("the engine's words. To repair: 'rustic repair index'."),
            }
        }
    }

    #[test]
    fn a_check_sends_its_errors_first_then_one_note_of_unindexed_packs_then_the_rest() {
        let found = [
            (Level::Warn, Found::Other("a")),
            (Level::Warn, Found::PackNotReferenced { id: Hex(FULL) }),
            (
                Level::Error,
                Found::NoPack {
                    id: pack(),
                    mark: Mark::None,
                    size: 4096,
                },
            ),
            (Level::Warn, Found::PackNotReferenced { id: Hex(FULL) }),
            (Level::Error, Found::Other("b")),
            (Level::Warn, Found::PackNotReferenced { id: Hex(FULL) }),
            (Level::Warn, Found::Other("c")),
        ];
        assert_eq!(
            check_report(&found, IndexScan::default),
            CheckReport {
                index_incomplete: 0,
                awaiting_recovery: 0,
                trees_walked: true,
                packs_missing: 1,
                sent: vec![
                    (
                        WarningCode::CheckIndexMismatch,
                        "missing none 5ca1ab1e 4096".to_owned()
                    ),
                    (WarningCode::CheckError, "b".to_owned()),
                    (WarningCode::CheckPacksUnindexed, "3".to_owned()),
                    (WarningCode::CheckWarning, "a".to_owned()),
                    (WarningCode::CheckWarning, "c".to_owned()),
                ],
                errors: 2,
                warnings: 3,
            }
        );
    }

    /// A finding at another level than rustic 0.14 reports it at is never
    /// folded into the note nor worded under a code of the other level: it
    /// goes in rustic's words, without the advice, at the level reported.
    #[test]
    fn a_finding_at_another_level_keeps_its_level_in_rustics_words() {
        let found = [
            (Level::Error, Found::PackNotReferenced { id: Hex(FULL) }),
            (
                Level::Warn,
                Found::NoPack {
                    id: pack(),
                    mark: Mark::None,
                    size: 4096,
                },
            ),
        ];
        assert_eq!(
            check_report(&found, IndexScan::default),
            CheckReport {
                index_incomplete: 0,
                awaiting_recovery: 0,
                trees_walked: true,
                packs_missing: 1,
                sent: vec![
                    (WarningCode::CheckError, "the engine's words.".to_owned()),
                    (WarningCode::CheckWarning, "the engine's words.".to_owned()),
                ],
                errors: 1,
                warnings: 1,
            }
        );
    }

    #[test]
    fn a_check_without_unindexed_packs_sends_no_note_of_them() {
        let found = [(Level::Warn, Found::Other("a"))];
        assert_eq!(
            check_report(&found, IndexScan::default),
            CheckReport {
                index_incomplete: 0,
                awaiting_recovery: 0,
                trees_walked: true,
                packs_missing: 0,
                sent: vec![(WarningCode::CheckWarning, "a".to_owned())],
                errors: 0,
                warnings: 1,
            }
        );
    }

    /// rustic's ID newtypes, as `Debug` writes them: `TreeId(<hex>)`.
    #[derive(Debug)]
    #[expect(dead_code, reason = "only the Debug form is read")]
    struct TreeId(Hex);

    #[derive(Debug)]
    #[expect(dead_code, reason = "only the Debug form is read")]
    struct DataId(Hex);

    /// Stands in for rustic's `CheckError` findings about the trees, with
    /// the same `Debug` form; the engine's tests pin it against rustic's own.
    #[derive(Debug)]
    #[expect(dead_code, reason = "only the Debug and Display forms are read")]
    enum Walked {
        SubTreeMissingInIndex {
            dir: std::path::PathBuf,
            blob_id: TreeId,
        },
        FileBlobNotInIndex {
            file: std::path::PathBuf,
            blob_id: DataId,
        },
        ErrorCheckingTrees {
            source: Box<rustic_core::RusticError>,
        },
        NoPack {
            id: PackId,
            mark: Mark,
            size: u32,
        },
        NoHotPack {
            id: PackId,
            mark: Mark,
            size: u32,
        },
        PackSizeMismatchIndex {
            id: Hex,
            mark: Mark,
            index_size: u32,
            size: u32,
        },
        Other(&'static str),
    }

    impl Display for Walked {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                Self::SubTreeMissingInIndex { dir, .. } => {
                    write!(f, "dir {dir:?} subtree blob 5ca1ab1e is missing in index")
                }
                Self::FileBlobNotInIndex { file, .. } => {
                    write!(f, "file {file:?} blob 0dd0dd0d is missing in index")
                }
                Self::ErrorCheckingTrees { source } => {
                    write!(f, "error checking trees : {source}")
                }
                Self::NoPack { .. }
                | Self::NoHotPack { .. }
                | Self::PackSizeMismatchIndex { .. } => f.write_str("pack 5ca1ab1e."),
                Self::Other(words) => f.write_str(words),
            }
        }
    }

    /// The marked pack the scans in these tests list the data in.
    const PACK: &str = "fa11fa1100112233445566778899aabbccddeeff00112233445566778899aabb";
    const OTHER_PACK: &str = "0f0f0f0f00112233445566778899aabbccddeeff00112233445566778899aabb";

    fn id(hex: &str) -> Id {
        hex.parse().unwrap()
    }

    /// The storage doesn't hold the cold half's `pack`.
    fn pack_gone(pack: &'static str) -> Walked {
        Walked::NoPack {
            id: PackId(Hex(pack)),
            mark: Mark::Delete,
            size: 4096,
        }
    }

    /// A scan that must not be read: nothing missing asks for it.
    fn unscanned() -> IndexScan {
        panic!("the index files were scanned")
    }

    const TREE: &str = "5ca1ab1e00112233445566778899aabbccddeeff00112233445566778899aabb";
    const DATA: &str = "0dd0dd0d00112233445566778899aabbccddeeff00112233445566778899aabb";

    fn subtree(dir: &str, id: &'static str) -> Walked {
        Walked::SubTreeMissingInIndex {
            dir: dir.into(),
            blob_id: TreeId(Hex(id)),
        }
    }

    fn blob(file: &str, id: &'static str) -> Walked {
        Walked::FileBlobNotInIndex {
            file: file.into(),
            blob_id: DataId(Hex(id)),
        }
    }

    /// rustic 0.14's error for a tree the index doesn't list, as
    /// `Tree::from_backend` makes it.
    fn tree_not_in_index(short: &str) -> rustic_core::RusticError {
        *rustic_core::RusticError::new(
            rustic_core::ErrorKind::Internal,
            "Tree ID `{tree_id}` not found in index",
        )
        .attach_context("tree_id", short)
    }

    fn stopped(error: rustic_core::RusticError) -> Walked {
        Walked::ErrorCheckingTrees {
            source: Box::new(error),
        }
    }

    #[test]
    fn data_the_walked_index_doesnt_list_is_told_by_its_full_id() {
        assert_eq!(
            finding(&subtree("/home/demo/x", TREE)),
            Finding::NotInIndex(Missing::Tree(id(TREE)))
        );
        assert_eq!(
            finding(&blob("/home/demo/c.bin", DATA)),
            Finding::NotInIndex(Missing::Data(id(DATA)))
        );
        // The path is the snapshot's and may hold anything; the ID is read
        // from the end.
        assert_eq!(
            finding(&blob("/home/demo/ blob_id: DataId(feed) }", DATA)),
            Finding::NotInIndex(Missing::Data(id(DATA)))
        );
    }

    #[test]
    fn data_whose_id_doesnt_read_goes_in_rustics_words() {
        for id in [
            "5ca1ab1e",
            "5CA1AB1E00112233445566778899AABBCCDDEEFF00112233445566778899AABB",
            "5ca1ab1g00112233445566778899aabbccddeeff00112233445566778899aabb",
        ] {
            assert_eq!(
                finding(&subtree("x", id)),
                Finding::Passed("dir \"x\" subtree blob 5ca1ab1e is missing in index".to_owned()),
                "{id}"
            );
        }
        // Each finding names the newtype of its own kind of blob.
        assert_eq!(
            finding(&Walked::SubTreeMissingInIndex {
                dir: "x".into(),
                blob_id: TreeId(Hex(DATA)),
            }),
            Finding::NotInIndex(Missing::Tree(id(DATA)))
        );
        #[derive(Debug)]
        #[expect(dead_code, reason = "only the Debug and Display forms are read")]
        enum Crossed {
            SubTreeMissingInIndex { dir: String, blob_id: DataId },
            FileBlobNotInIndex { file: String, blob_id: TreeId },
        }
        impl Display for Crossed {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("crossed")
            }
        }
        for crossed in [
            Crossed::SubTreeMissingInIndex {
                dir: "x".to_owned(),
                blob_id: DataId(Hex(DATA)),
            },
            Crossed::FileBlobNotInIndex {
                file: "x".to_owned(),
                blob_id: TreeId(Hex(DATA)),
            },
        ] {
            assert_eq!(
                finding(&crossed),
                Finding::Passed("crossed".to_owned()),
                "{crossed:?}"
            );
        }
    }

    /// A tree the index doesn't list stops rustic's walk through the trees,
    /// and its error names the tree by the first 8 hex digits of its ID.
    #[test]
    fn a_tree_the_index_doesnt_list_that_stopped_the_walk_is_told_by_its_short_id() {
        assert_eq!(
            finding(&stopped(tree_not_in_index("5ca1ab1e"))),
            Finding::NotInIndex(Missing::Stopped("5ca1ab1e".to_owned()))
        );
    }

    /// A tree that couldn't be read, decrypted or parsed, or an error that
    /// only wraps the one above, stops the walk too but is no finding of the
    /// index.
    #[test]
    fn another_error_that_stopped_the_walk_is_no_finding_of_the_index() {
        let other = [
            *rustic_core::RusticError::new(
                rustic_core::ErrorKind::Internal,
                "Failed to deserialize tree from JSON.",
            )
            .attach_context("tree_id", "5ca1ab1e"),
            *rustic_core::RusticError::with_source(
                rustic_core::ErrorKind::Internal,
                "Tree ID `{tree_id}` not found in index",
                tree_not_in_index("5ca1ab1e"),
            )
            .attach_context("tree_id", "5ca1ab1e"),
            *tree_not_in_index("5ca1ab1e").attach_context("count", "1"),
            tree_not_in_index("5ca1ab1"),
            tree_not_in_index("5ca1ab1e0"),
            tree_not_in_index("5CA1AB1E"),
            *rustic_core::RusticError::new(
                rustic_core::ErrorKind::Backend,
                "Tree ID `{tree_id}` not found in index",
            )
            .attach_context("tree_id", "5ca1ab1e"),
        ];
        for error in other {
            let found = stopped(error);
            assert!(
                matches!(finding(&found), Finding::WalkStopped(_)),
                "{found:?}"
            );
        }
    }

    /// The damage a lost index file leaves: a folder's tree and a file's
    /// data, each named twice, and the tree again when it stops the walk.
    fn damage() -> Vec<(Level, Walked)> {
        vec![
            (Level::Error, subtree("x", TREE)),
            (Level::Error, blob("c.bin", DATA)),
            (Level::Error, subtree("copy/x", TREE)),
            (Level::Error, blob("copy/c.bin", DATA)),
            (Level::Error, stopped(tree_not_in_index("5ca1ab1e"))),
        ]
    }

    /// Data no index file lists is one warning counting each piece once,
    /// sent before every other finding, with rustic's words for the first;
    /// the error that stopped the walk follows, and the walk is not whole.
    #[test]
    fn data_no_index_file_lists_is_one_warning_sent_first_counting_each_piece_once() {
        let mut found = vec![
            (Level::Warn, Walked::Other("a")),
            (Level::Error, Walked::Other("b")),
        ];
        found.extend(damage());
        let report = check_report(&found, IndexScan::default);
        assert_eq!(report.index_incomplete, 2);
        assert_eq!(report.awaiting_recovery, 0);
        assert!(!report.trees_walked);
        assert_eq!(
            report.sent.first(),
            Some(&(
                WarningCode::RepositoryIndexIncomplete,
                "2: dir \"x\" subtree blob 5ca1ab1e is missing in index".to_owned()
            ))
        );
        assert_eq!(
            report
                .sent
                .iter()
                .map(|(code, _)| *code)
                .collect::<Vec<_>>(),
            [
                WarningCode::RepositoryIndexIncomplete,
                WarningCode::CheckError,
                WarningCode::CheckError,
                WarningCode::CheckWarning,
            ]
        );
        assert_eq!(
            report.sent.get(2).map(|(_, words)| words.as_str()),
            Some("error checking trees : Tree ID `5ca1ab1e` not found in index")
        );
        assert_eq!((report.errors, report.warnings), (3, 1));
    }

    /// Data only marked packs hold waits for a prune to bring it back: its
    /// own warning, after the data no index file lists, by its full ID or
    /// the short one that stopped the walk.
    #[test]
    fn data_only_marked_packs_hold_is_told_apart() {
        let walked =
            |found: Vec<(Level, Walked)>, scan: IndexScan| check_report(&found, move || scan);
        let report = walked(damage(), IndexScan::marking(&[(DATA, PACK, false)]));
        assert_eq!((report.index_incomplete, report.awaiting_recovery), (1, 1));
        assert_eq!(
            report.sent.get(..2),
            Some(
                [
                    (
                        WarningCode::RepositoryIndexIncomplete,
                        "1: dir \"x\" subtree blob 5ca1ab1e is missing in index".to_owned()
                    ),
                    (
                        WarningCode::RepositoryDataAwaitingRecovery,
                        "1: file \"c.bin\" blob 0dd0dd0d is missing in index".to_owned()
                    ),
                ]
                .as_slice()
            )
        );
        // A root tree only a marked pack holds stops the walk at once, and
        // is named by its short ID alone.
        let root = walked(
            vec![(Level::Error, stopped(tree_not_in_index("5ca1ab1e")))],
            IndexScan::marking(&[(TREE, PACK, true)]),
        );
        assert_eq!((root.index_incomplete, root.awaiting_recovery), (0, 1));
        assert!(!root.trees_walked);
        let lost = walked(
            vec![(Level::Error, stopped(tree_not_in_index("5ca1ab1e")))],
            IndexScan::marking(&[(DATA, PACK, false)]),
        );
        assert_eq!((lost.index_incomplete, lost.awaiting_recovery), (1, 0));
    }

    /// The short ID of the tree that stopped the walk is a tree's: a marked
    /// file's data whose ID starts alike doesn't make it awaiting recovery,
    /// and a file's data counted by its full ID isn't the same piece
    /// (#2165, reviews Claude L1 and Kimi 3).
    #[test]
    fn the_tree_that_stopped_the_walk_is_matched_against_trees_only() {
        let found = [
            (Level::Error, blob("c.bin", DATA)),
            (Level::Error, stopped(tree_not_in_index("0dd0dd0d"))),
        ];
        let report = check_report(&found, || IndexScan::marking(&[(DATA, PACK, false)]));
        assert_eq!((report.index_incomplete, report.awaiting_recovery), (1, 1));
        let report = check_report(&found, IndexScan::default);
        assert_eq!((report.index_incomplete, report.awaiting_recovery), (2, 0));
    }

    /// However many pieces of data are missing, rustic's words are kept
    /// for the first of each kind alone (#2165, review Kimi, second review).
    #[test]
    fn missing_data_keeps_one_message_for_each_kind_however_many() {
        let scan = IndexScan::marking(&[(DATA, PACK, false)]);
        let mut gaps = Gaps::new(scan, BTreeSet::new());
        let mut worded = 0;
        for n in 0..10_000_u32 {
            let hex = format!("{n:064x}");
            gaps.add(&Missing::Data(id(&hex)), || {
                worded += 1;
                format!("piece {n}")
            });
        }
        gaps.add(&Missing::Data(id(DATA)), || {
            worded += 1;
            "marked".to_owned()
        });
        assert_eq!(worded, 2);
        assert_eq!(gaps.incomplete, (10_000, Some("piece 0".to_owned())));
        assert_eq!(gaps.awaiting, (1, Some("marked".to_owned())));
    }

    /// Two trees whose IDs share their first 8 digits are two pieces of
    /// data; the short ID of the tree that stopped the walk repeats a tree
    /// counted by its full ID, never a file's data (#2165, review Kimi 3).
    #[test]
    fn trees_that_share_a_short_id_count_apart() {
        const TWIN: &str = "5ca1ab1effffffffffffffffffffffffffffffffffffffffffffffffffffffff";
        let found = [
            (Level::Error, subtree("x", TREE)),
            (Level::Error, subtree("y", TWIN)),
            (Level::Error, stopped(tree_not_in_index("5ca1ab1e"))),
        ];
        let report = check_report(&found, IndexScan::default);
        assert_eq!(report.index_incomplete, 2);
        let found = [
            (Level::Error, blob("c.bin", DATA)),
            (Level::Error, stopped(tree_not_in_index("0dd0dd0d"))),
            (Level::Error, stopped(tree_not_in_index("0dd0dd0d"))),
        ];
        let report = check_report(&found, IndexScan::default);
        assert_eq!(report.index_incomplete, 2);
    }

    /// Data only marked packs hold awaits recovery only while the storage
    /// holds one of those packs: a marked pack gone from the cold half, or
    /// of another size than the index lists, brings nothing back, so its
    /// data is lost. The hot half's are left out: the cold half holds the
    /// same data (#2165, review Claude M1).
    #[test]
    fn data_only_marked_packs_the_storage_lost_hold_is_no_index_listing() {
        let marked = || IndexScan::marking(&[(DATA, PACK, false), (TREE, PACK, true)]);
        let missing = || {
            vec![
                (Level::Error, blob("c.bin", DATA)),
                (Level::Error, stopped(tree_not_in_index("5ca1ab1e"))),
            ]
        };
        let counts = |found: Vec<(Level, Walked)>, scan: IndexScan| {
            let report = check_report(&found, move || scan);
            (report.index_incomplete, report.awaiting_recovery)
        };
        assert_eq!(counts(missing(), marked()), (0, 2));
        for gone in [
            pack_gone(PACK),
            Walked::PackSizeMismatchIndex {
                id: Hex(PACK),
                mark: Mark::Recover,
                index_size: 4096,
                size: 100,
            },
        ] {
            let mut found = vec![(Level::Error, gone)];
            found.extend(missing());
            assert_eq!(counts(found, marked()), (2, 0));
        }
        // Found after the data, as rustic never does, it still counts.
        let mut found = missing();
        found.push((Level::Error, pack_gone(PACK)));
        assert_eq!(counts(found, marked()), (2, 0));
        let hot = vec![(
            Level::Error,
            Walked::NoHotPack {
                id: PackId(Hex(PACK)),
                mark: Mark::Delete,
                size: 4096,
            },
        )];
        assert_eq!(
            counts(hot.into_iter().chain(missing()).collect(), marked()),
            (0, 2)
        );
        // Another marked pack the storage holds still lists it.
        let both = IndexScan::marking(&[(DATA, PACK, false), (DATA, OTHER_PACK, false)]);
        let found = vec![
            (Level::Error, pack_gone(PACK)),
            (Level::Error, blob("c.bin", DATA)),
        ];
        assert_eq!(counts(found, both), (0, 1));
        let found = vec![
            (Level::Error, pack_gone(OTHER_PACK)),
            (Level::Error, pack_gone(PACK)),
            (Level::Error, blob("c.bin", DATA)),
        ];
        assert_eq!(
            counts(
                found,
                IndexScan::marking(&[(DATA, PACK, false), (DATA, OTHER_PACK, false)])
            ),
            (1, 0)
        );
    }

    /// The cold half's packs the storage doesn't hold, or holds at another
    /// size, are counted, each once, at whatever level rustic found them;
    /// the hot half's aren't, as the cold half holds the same data (#2234).
    #[test]
    fn the_cold_halfs_packs_gone_or_of_another_size_are_counted_once_each() {
        let found = [
            (Level::Error, pack_gone(PACK)),
            (Level::Warn, pack_gone(PACK)),
            (
                Level::Error,
                Walked::PackSizeMismatchIndex {
                    id: Hex(OTHER_PACK),
                    mark: Mark::None,
                    index_size: 4096,
                    size: 100,
                },
            ),
            (
                Level::Error,
                Walked::NoHotPack {
                    id: PackId(Hex(TREE)),
                    mark: Mark::None,
                    size: 4096,
                },
            ),
        ];
        let report = check_report(&found, IndexScan::default);
        assert_eq!(report.packs_missing, 2);
        // Their data is still listed: none of it is missing from the index.
        assert_eq!((report.index_incomplete, report.awaiting_recovery), (0, 0));
    }

    /// A pack gone that prune deletes, as the listing prune keeps marks it,
    /// isn't counted; the mark rustic's finding names is never read, since
    /// it may be another listing's (#2234).
    #[test]
    fn a_pack_gone_that_prune_deletes_isnt_counted() {
        let found = [
            (Level::Error, pack_gone(PACK)),
            (Level::Error, pack_gone(OTHER_PACK)),
        ];
        let report = check_report(&found, || IndexScan::default().deleting(&[PACK]));
        assert_eq!(report.packs_missing, 1);
    }

    /// A healthy check, and one whose findings miss no data and no pack,
    /// never read the index files a second time.
    #[test]
    fn a_check_that_finds_no_data_missing_doesnt_scan_the_index() {
        let found = [
            (Level::Warn, Walked::Other("a")),
            (
                Level::Error,
                Walked::NoHotPack {
                    id: PackId(Hex(PACK)),
                    mark: Mark::None,
                    size: 4096,
                },
            ),
            (
                Level::Warn,
                Walked::SubTreeMissingInIndex {
                    dir: "x".into(),
                    blob_id: TreeId(Hex(TREE)),
                },
            ),
        ];
        let report = check_report(&found, unscanned);
        assert_eq!(
            (
                report.index_incomplete,
                report.awaiting_recovery,
                report.packs_missing
            ),
            (0, 0, 0)
        );
        assert_eq!(
            check_report::<Level, Walked>(&[], unscanned),
            CheckReport {
                trees_walked: true,
                ..CheckReport::default()
            }
        );
    }

    /// A check whose walk stopped for another reason found no data missing,
    /// but its walk isn't whole; a check with neither walked every tree.
    #[test]
    fn a_walk_stopped_for_another_reason_is_not_whole() {
        let other = rustic_core::RusticError::new(
            rustic_core::ErrorKind::Internal,
            "Failed to deserialize tree from JSON.",
        );
        let found = [(Level::Error, stopped(*other))];
        let report = check_report(&found, IndexScan::default);
        assert_eq!((report.index_incomplete, report.awaiting_recovery), (0, 0));
        assert!(!report.trees_walked);
        assert_eq!(report.errors, 1);
        let whole = check_report(&[(Level::Warn, Walked::Other("a"))], unscanned);
        assert!(whole.trees_walked);
    }

    /// Data missing from the index at a level rustic 0.14 doesn't report it
    /// at goes in rustic's words, at that level, and isn't counted.
    #[test]
    fn data_missing_at_another_level_keeps_its_level_in_rustics_words() {
        let words = "dir \"x\" subtree blob 5ca1ab1e is missing in index";
        let found = [(Level::Warn, subtree("x", TREE))];
        let report = check_report(&found, IndexScan::default);
        assert_eq!((report.index_incomplete, report.awaiting_recovery), (0, 0));
        assert_eq!(report.sent, [(WarningCode::CheckWarning, words.to_owned())]);
        assert!(report.trees_walked);
    }
}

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

use std::fmt::{Debug, Display};

use api::{PackFinding, PackMark, SHORT_PACK_ID, WarningCode, without_advice};

use super::convert::finding_code;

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
}

/// How `found`, one of rustic's check findings, is sent. A finding whose
/// fields don't read as rustic 0.14 writes them goes in rustic's words,
/// without the advice.
pub(crate) fn finding(found: &(impl Debug + Display)) -> Finding {
    let debug = format!("{found:?}");
    let variant = debug.split([' ', '{', '(']).next().unwrap_or_default();
    let worded = match variant {
        "PackNotReferenced" | "HotPackNotReferenced" => return Finding::Unindexed,
        "PackSizeMismatchIndex" => sized(&debug, false),
        "HotPackSizeMismatchIndex" => sized(&debug, true),
        "NoPack" => missing(&debug, false),
        "NoHotPack" => missing(&debug, true),
        "PackTimeNotSet" => pack(&debug).map(|pack| PackFinding::TimeUnset { pack }),
        _ => None,
    };
    worded.map_or_else(
        || Finding::Passed(without_advice(&found.to_string())),
        Finding::Worded,
    )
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
    let id = field(debug, "id")?;
    let hex = id
        .strip_prefix("PackId(")
        .and_then(|inner| inner.strip_suffix(')'))
        .unwrap_or(id);
    let full = hex.len() == 64
        && hex
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if full {
        hex.get(..SHORT_PACK_ID).map(str::to_owned)
    } else {
        None
    }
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
}

/// What a check that found `findings`, each with its rustic level, sends
/// and counts. A finding is worded, or folded into the note, only at the
/// level rustic 0.14 reports it at, which its code says; at another level
/// it goes in rustic's words, without the advice, at the level reported,
/// so a level rustic raises is never lowered.
pub(crate) fn check_report<L: Debug, F: Debug + Display>(findings: &[(L, F)]) -> CheckReport {
    let mut errors = Vec::new();
    let mut rest = Vec::new();
    let mut unindexed = 0_u64;
    for (level, found) in findings {
        let code = finding_code(level);
        let is_error = code == WarningCode::CheckError;
        let sent = match finding(found) {
            Finding::Unindexed if !is_error => {
                unindexed = unindexed.saturating_add(1);
                continue;
            }
            Finding::Worded(worded) if worded.is_error() == is_error => {
                (worded.code(), worded.detail())
            }
            Finding::Passed(words) => (code, words),
            Finding::Unindexed | Finding::Worded(_) => (code, without_advice(&found.to_string())),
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
    CheckReport {
        errors: count(&errors),
        warnings: count(&rest).saturating_add(u64::from(note.is_some())),
        sent: errors.into_iter().chain(note).chain(rest).collect(),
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
            check_report(&found),
            CheckReport {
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
            check_report(&found),
            CheckReport {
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
            check_report(&found),
            CheckReport {
                sent: vec![(WarningCode::CheckWarning, "a".to_owned())],
                errors: 0,
                warnings: 1,
            }
        );
    }
}

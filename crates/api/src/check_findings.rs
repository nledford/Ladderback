//! What a check found, worded by Ladderback rather than by rustic (#2180;
//! §16, decision 51). rustic ends some findings with advice to run a command,
//! `rustic repair index` or `prune`, that I5 forbids on a repository
//! Ladderback maintains. The findings Ladderback words itself travel as their
//! facts in the warning's detail ([`PackFinding`]); the words of any other
//! finding are kept without the advice ([`without_advice`]), when the worker
//! sends them and again wherever a stored one is read.

use std::borrow::Cow;

use crate::{MsgArg, WarningCode};

/// How many hex digits of a pack's ID its short form has, as rustic writes
/// an ID in its messages.
pub const SHORT_PACK_ID: usize = 8;

/// How the index marks a pack, as rustic's prune leaves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackMark {
    /// Not marked: the pack is live.
    None,
    /// Marked for deletion by a prune: it holds no data a snapshot needs,
    /// unless a backup that overlapped the prune used it.
    Delete,
    /// Marked for recovery: a snapshot needs data in it again.
    Recover,
}

impl PackMark {
    /// The mark as a finding's detail and its message's `mark` read it.
    fn word(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Delete => "delete",
            Self::Recover => "recover",
        }
    }

    fn parse(word: &str) -> Option<Self> {
        match word {
            "none" => Some(Self::None),
            "delete" => Some(Self::Delete),
            "recover" => Some(Self::Recover),
            _ => None,
        }
    }
}

/// A check's finding that Ladderback words itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackFinding {
    /// `count` packs no index lists, at rustic's warning level: a backup
    /// that is still running adds them to the index when it ends, and a
    /// prune tidies away those a backup that stopped left. One per check
    /// ([`WarningCode::CheckPacksUnindexed`]).
    Unindexed { count: u64 },
    /// A pack the index lists, marked `mark`, at `listed` bytes, that the
    /// storage holds at `found` bytes, or doesn't hold when `found` is
    /// `None` ([`WarningCode::CheckIndexMismatch`]), at rustic's error level.
    /// `hot` when it is the hot half of a hot/cold repository that
    /// disagrees; `pack` is the pack's ID in its short form,
    /// [`SHORT_PACK_ID`] lowercase hex digits.
    Mismatch {
        hot: bool,
        mark: PackMark,
        pack: String,
        listed: u64,
        found: Option<u64>,
    },
    /// A pack the index marks without the time it was marked, at rustic's
    /// error level: the next prune sets the time
    /// ([`WarningCode::CheckPackTimeUnset`]).
    TimeUnset { pack: String },
}

impl PackFinding {
    /// The warning code the finding travels under.
    pub fn code(&self) -> WarningCode {
        match self {
            Self::Unindexed { .. } => WarningCode::CheckPacksUnindexed,
            Self::Mismatch { .. } => WarningCode::CheckIndexMismatch,
            Self::TimeUnset { .. } => WarningCode::CheckPackTimeUnset,
        }
    }

    /// Whether rustic reports the finding at its error level: the level the
    /// finding's code is counted and listed at.
    pub fn is_error(&self) -> bool {
        !matches!(self, Self::Unindexed { .. })
    }

    /// What a mismatch is, as its message's `what` reads it.
    fn what(hot: bool, found: Option<u64>) -> &'static str {
        match (hot, found) {
            (false, Some(_)) => "size",
            (true, Some(_)) => "hot-size",
            (false, None) => "missing",
            (true, None) => "hot-missing",
        }
    }

    /// The warning's detail: the facts the message reads, which
    /// [`PackFinding::parse`] reads back. `<count>` for packs no index lists;
    /// `<what> <mark> <pack> <listed>[ <found>]` for a mismatch, where `what`
    /// and `mark` are the arguments of the same names; `<pack>` for a pack
    /// marked without a time.
    pub fn detail(&self) -> String {
        match self {
            Self::Unindexed { count } => count.to_string(),
            Self::Mismatch {
                hot,
                mark,
                pack,
                listed,
                found,
            } => {
                let what = Self::what(*hot, *found);
                let mark = mark.word();
                match found {
                    Some(found) => format!("{what} {mark} {pack} {listed} {found}"),
                    None => format!("{what} {mark} {pack} {listed}"),
                }
            }
            Self::TimeUnset { pack } => pack.clone(),
        }
    }

    /// The finding a warning of `code` carries in `detail`, as
    /// [`PackFinding::detail`] writes it; `None` for another code or a
    /// detail that isn't one, such as one a secret's mask changed.
    pub fn parse(code: WarningCode, detail: &str) -> Option<PackFinding> {
        let mut words = detail.split(' ');
        let finding = match code {
            WarningCode::CheckPacksUnindexed => Self::Unindexed {
                count: number(words.next()?)?,
            },
            WarningCode::CheckIndexMismatch => {
                let (hot, sized) = match words.next()? {
                    "size" => (false, true),
                    "hot-size" => (true, true),
                    "missing" => (false, false),
                    "hot-missing" => (true, false),
                    _ => return None,
                };
                let mark = PackMark::parse(words.next()?)?;
                let pack = short_pack_id(words.next()?)?;
                let listed = number(words.next()?)?;
                let found = if sized {
                    Some(number(words.next()?)?)
                } else {
                    None
                };
                Self::Mismatch {
                    hot,
                    mark,
                    pack,
                    listed,
                    found,
                }
            }
            WarningCode::CheckPackTimeUnset => Self::TimeUnset {
                pack: short_pack_id(words.next()?)?,
            },
            _ => return None,
        };
        words.next().is_none().then_some(finding)
    }

    /// The arguments of the finding's message, named as
    /// [`WarningCode::args`] declares them. Sizes are exact counts of bytes,
    /// so two sizes that differ never read the same.
    pub fn args(&self) -> Vec<(&'static str, MsgArg)> {
        match self {
            Self::Unindexed { count } => vec![("count", MsgArg::Count(*count))],
            Self::Mismatch {
                hot,
                mark,
                pack,
                listed,
                found,
            } => vec![
                ("what", MsgArg::Text(Self::what(*hot, *found).to_owned())),
                ("mark", MsgArg::Text(mark.word().to_owned())),
                ("pack", MsgArg::Text(pack.clone())),
                ("listed", MsgArg::Count(*listed)),
                ("found", MsgArg::Count(found.unwrap_or(0))),
            ],
            Self::TimeUnset { pack } => vec![("pack", MsgArg::Text(pack.clone()))],
        }
    }
}

/// Which kind of data that snapshots use a check's index doesn't list
/// (#2165; §16, decision 51).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexGap {
    /// No index file lists it: the repository's index is incomplete, and
    /// the snapshots that use it may not restore whole.
    Incomplete,
    /// The index lists it only in packs a prune marked, because a backup
    /// overlapped that prune: a later prune brings it back.
    AwaitingRecovery,
}

/// One kind of data that snapshots use and that a check's index doesn't
/// list, folded into one warning per check: how many pieces of data, trees
/// and file data, and the first in rustic's words, without the advice
/// ([`without_advice`]). Those words can name a file; the count can't.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexFinding {
    pub gap: IndexGap,
    pub count: u64,
    /// The first piece of data found, in rustic's words; empty when they
    /// aren't shown, as to a program without Snapshot contents.
    pub first: String,
}

impl IndexFinding {
    /// The warning code the finding travels under.
    pub fn code(&self) -> WarningCode {
        match self.gap {
            IndexGap::Incomplete => WarningCode::RepositoryIndexIncomplete,
            IndexGap::AwaitingRecovery => WarningCode::RepositoryDataAwaitingRecovery,
        }
    }

    /// The warning's detail, which [`IndexFinding::parse`] reads back:
    /// `<count>: <first>`, or `<count>:` when there are no words.
    pub fn detail(&self) -> String {
        if self.first.is_empty() {
            format!("{}:", self.count)
        } else {
            format!("{}: {}", self.count, self.first)
        }
    }

    /// The finding a warning of `code` carries in `detail`, as
    /// [`IndexFinding::detail`] writes it; `None` for another code or a
    /// detail whose count doesn't read, such as one a secret's mask changed.
    pub fn parse(code: WarningCode, detail: &str) -> Option<IndexFinding> {
        let gap = match code {
            WarningCode::RepositoryIndexIncomplete => IndexGap::Incomplete,
            WarningCode::RepositoryDataAwaitingRecovery => IndexGap::AwaitingRecovery,
            _ => return None,
        };
        let (count, words) = detail.split_once(':')?;
        let first = if words.is_empty() {
            ""
        } else {
            words.strip_prefix(' ')?
        };
        Some(IndexFinding {
            gap,
            count: number(count)?,
            first: first.to_owned(),
        })
    }

    /// The arguments of the finding's message, named as
    /// [`WarningCode::args`] declares them.
    pub fn args(&self) -> Vec<(&'static str, MsgArg)> {
        vec![("count", MsgArg::Count(self.count))]
    }
}

/// `text` when it is a pack ID's short form: [`SHORT_PACK_ID`] lowercase hex
/// digits.
fn short_pack_id(text: &str) -> Option<String> {
    let hex = text.len() == SHORT_PACK_ID
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    hex.then(|| text.to_owned())
}

/// A decimal count or size, digits only: `u64`'s own parse takes a leading
/// `+`, which [`PackFinding::detail`] never writes.
fn number(text: &str) -> Option<u64> {
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// How rustic_core begins an error of its own written out whole, inside a
/// finding's words.
const RUSTIC_ERROR: &str = "`rustic_core` experienced an error related to `";

/// What, in lowercase, marks a sentence of rustic's words as advice to run a
/// command, or as rustic's own boilerplate, which names it.
const ADVICE: [&str; 9] = [
    "rustic",
    "restic",
    "to repair",
    "repair index",
    "run prune",
    "run `",
    "run '",
    "please run",
    "try to run",
];

/// rustic's words for a finding without any advice to run a command: what
/// follows "To repair:" is cut, an error of rustic_core's written out whole
/// keeps only its message, and any sentence that names rustic or restic, or
/// says to run something, is left out. What is left is joined into one line.
/// A finding whose every sentence is advice comes out empty, and a message
/// that shows a detail then shows none.
pub fn without_advice(text: &str) -> String {
    let text = text
        .find("To repair:")
        .map_or(text, |at| text.get(..at).unwrap_or(text));
    let text = rustic_message(text);
    sentences(&text)
        .filter(|sentence| {
            let lower = sentence.to_lowercase();
            !ADVICE.iter().any(|advice| lower.contains(advice))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `text` with an error of rustic_core's written out whole, which runs to
/// its context, its causes and where to report it, cut to its message.
fn rustic_message(text: &str) -> Cow<'_, str> {
    let Some(at) = text.find(RUSTIC_ERROR) else {
        return Cow::Borrowed(text);
    };
    let before = text.get(..at).unwrap_or_default();
    let message = text
        .get(at..)
        .and_then(|rest| rest.split_once("\nMessage:\n"))
        .map_or("", |(_, rest)| {
            rest.split("\n\n").next().unwrap_or_default()
        });
    Cow::Owned(format!("{before}{message}"))
}

/// The sentences of `text`: each line, cut after a `.`, `!` or `?` that ends
/// a sentence, trimmed, the empty ones left out.
fn sentences(text: &str) -> impl Iterator<Item = &str> {
    text.lines().flat_map(|line| {
        let mut sentences = Vec::new();
        let mut start = 0;
        let mut chars = line.char_indices().peekable();
        while let Some((at, ch)) = chars.next() {
            let ends = matches!(ch, '.' | '!' | '?')
                && chars.peek().is_none_or(|(_, next)| next.is_whitespace());
            if ends {
                let end = at.saturating_add(ch.len_utf8());
                sentences.extend(line.get(start..end));
                start = end;
            }
        }
        sentences.extend(line.get(start..));
        sentences
            .into_iter()
            .map(str::trim)
            .filter(|sentence| !sentence.is_empty())
    })
}

#[cfg(test)]
mod tests;

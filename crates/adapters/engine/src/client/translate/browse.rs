//! Browse and find result translation.

use app::ports::FolderAnswer;
use domain::browse::{Entry, EntryName, FolderPage, FolderPath, PAGE_ENTRIES};
use domain::find::{MAX_MATCHES, MAX_SNAPSHOTS, Match, SearchAnswer, Searched, Seen};

use crate::job::{FindResult, FolderResult};

/// A browse's answer as the daemon takes it: each name parsed as an entry
/// name, and a page of no more than a page's entries (an input-derived
/// size, §13.5). Anything else is the worker's fault, said in the detail.
pub(super) fn folder_answer(found: FolderResult) -> Result<FolderAnswer, String> {
    let (entries, total, next) = match found {
        FolderResult::SnapshotUnknown => return Ok(FolderAnswer::SnapshotUnknown),
        FolderResult::FolderUnknown => return Ok(FolderAnswer::FolderUnknown),
        FolderResult::Page {
            entries,
            total,
            next,
        } => (entries, total, next),
    };
    if entries.len() > PAGE_ENTRIES {
        return Err(format!(
            "the worker sent a page of {} entries, more than {PAGE_ENTRIES}",
            entries.len()
        ));
    }
    let entries = entries
        .into_iter()
        .map(|entry| {
            Ok(Entry {
                name: EntryName::parse(&entry.name)
                    .map_err(|error| format!("the worker sent a page in which {error}"))?,
                display: entry.display,
                kind: entry.kind,
                size: entry.size,
                modified: entry.modified,
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(FolderAnswer::Page(FolderPage {
        entries,
        total,
        next,
    }))
}

/// A search's answer as the daemon takes it: no more snapshots or matches
/// than a search returns, and each match at a path a browse can open.
pub(super) fn search_answer(found: FindResult) -> Result<SearchAnswer, String> {
    let most_snapshots = usize::try_from(MAX_SNAPSHOTS).unwrap_or(usize::MAX);
    if found.searched.len() > most_snapshots {
        return Err(format!(
            "the worker searched {} snapshots, more than {MAX_SNAPSHOTS}",
            found.searched.len()
        ));
    }
    // A match is one however many snapshots hold it.
    if found.matches.len() > usize::try_from(MAX_MATCHES).unwrap_or(usize::MAX) {
        return Err(format!(
            "the worker sent {} matches, more than {MAX_MATCHES}",
            found.matches.len()
        ));
    }
    let matches = found
        .matches
        .into_iter()
        .map(|found| {
            let path = found
                .path
                .iter()
                .try_fold(FolderPath::top(), |path, name| {
                    path.join(EntryName::parse(name)?)
                })
                .map_err(|error| format!("the worker sent a match whose {error}"))?;
            if path.names().is_empty() || found.seen.is_empty() {
                return Err("the worker sent a match at no path, or in no snapshot".to_owned());
            }
            Ok(Match {
                path,
                display: found.display,
                kind: found.kind,
                seen: found
                    .seen
                    .into_iter()
                    .map(|seen| Seen {
                        snapshot: seen.snapshot,
                        size: seen.size,
                        modified: seen.modified,
                    })
                    .collect(),
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(SearchAnswer {
        searched: found
            .searched
            .into_iter()
            .map(|searched| Searched {
                snapshot: searched.snapshot,
                time: searched.time,
            })
            .collect(),
        left_out: found.left_out,
        matches,
        stopped: found.stopped,
    })
}

//! A report of a machine's repositories, and the hub's grants that answer
//! it, in pages (#2213): each page is one signed message of the session,
//! at most [`MAX_FRAME_BYTES`] as a frame, and a report or an answer comes
//! in at most [`MAX_REPORT_PAGES`]. A side sends pages only to a peer whose
//! signed `reads` names `paged-reports`, and applies them only once every
//! page is in.

use std::collections::BTreeSet;

use api::sync::{AgentFrame, FloorPayload, HubFrame, MAX_FRAME_BYTES, RepoPayload, ReposPayload};
use domain::Timestamp;
use domain::fleet::{SIGNATURE_BYTES, grants_kind, repos_kind};
use domain::maintenance::{MAX_REPORT_PAGES, RepoGrants};
use domain::planning::Maintenance;

use super::{WireRefused, encoded, grants_payload};

/// Which page of a report, or of an answer, a message is: its `page` of
/// `pages`, counted from 1, at most [`MAX_REPORT_PAGES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageOf {
    page: u8,
    pages: u8,
}

impl PageOf {
    /// The whole report or answer, as one that names no page is.
    pub const WHOLE: Self = Self { page: 1, pages: 1 };

    /// Page `page` of `pages`; none when it isn't one.
    pub fn new(page: usize, pages: usize) -> Option<Self> {
        (page >= 1 && page <= pages && pages <= MAX_REPORT_PAGES).then_some(Self {
            page: u8::try_from(page).ok()?,
            pages: u8::try_from(pages).ok()?,
        })
    }

    /// The page a payload's `page` and `pages` name: the whole when it
    /// names neither, refused when it names one alone or a page that isn't
    /// one.
    pub(super) fn read(page: Option<u64>, pages: Option<u64>) -> Result<Self, WireRefused> {
        match (page, pages) {
            (None, None) => Ok(Self::WHOLE),
            (Some(page), Some(pages)) => Self::new(
                usize::try_from(page).map_err(|_| WireRefused)?,
                usize::try_from(pages).map_err(|_| WireRefused)?,
            )
            .ok_or(WireRefused),
            _ => Err(WireRefused),
        }
    }

    /// Its page, counted from 1, as the wire carries it.
    pub fn page(self) -> u64 {
        u64::from(self.page)
    }

    /// How many pages there are, as the wire carries it.
    pub fn pages(self) -> u64 {
        u64::from(self.pages)
    }

    /// Whether it is the first page.
    pub const fn is_first(self) -> bool {
        self.page == 1
    }

    /// Whether it is the last page.
    pub const fn is_last(self) -> bool {
        self.page == self.pages
    }

    /// Whether it is the page that comes next after `before`, of as many.
    pub fn follows(self, before: Self) -> bool {
        self.pages == before.pages && Some(self.page) == before.page.checked_add(1)
    }
}

/// The last page of the most there are, whose numbers take the most
/// bytes.
const LARGEST: PageOf = PageOf {
    page: MAX_PAGES,
    pages: MAX_PAGES,
};

/// [`MAX_REPORT_PAGES`] as a page number, which the assertion below holds
/// within `u8`.
const MAX_PAGES: u8 = MAX_REPORT_PAGES as u8;
const _: () = assert!(MAX_REPORT_PAGES <= u8::MAX as usize);

/// Whether a `ReposSnapshot` page fits one frame with its entries, each
/// told at its largest: `true` for a claim or an entry that carries a
/// floor, with the largest floor and proof, `false` for another, with
/// none; each flag counted `false`, one byte longer than `true`. A repository ID is always 64 hex digits, so the rule counts the
/// same bytes for any IDs. A machine fills its pages by it and a hub
/// refuses a page that breaks it. The hub answers only claims, each with
/// an entry smaller than a claim's at its largest, so its answer fits as
/// many pages.
pub fn page_fits(entries: impl IntoIterator<Item = bool>) -> bool {
    let entry = |floor: bool| RepoPayload {
        repo_id: "f".repeat(64),
        requested_maintenance: Maintenance::Local.as_str().to_owned(),
        others_snapshots: false,
        floor: floor.then(|| FloorPayload {
            epoch: i64::MAX.unsigned_abs(),
            expires_at: Timestamp::MAX.as_second().unsigned_abs(),
            signature: encoded(&[0; SIGNATURE_BYTES]),
            held: false,
        }),
    };
    let payload = ReposPayload {
        repos: entries.into_iter().map(entry).collect(),
        page: Some(LARGEST.page()),
        pages: Some(LARGEST.pages()),
    };
    let frame = AgentFrame::Signed {
        kind: repos_kind().as_str().to_owned(),
        seq: u64::MAX,
        payload: encoded(&payload.to_bytes()),
        signature: encoded(&[0; SIGNATURE_BYTES]),
    };
    frame.to_text().len() <= MAX_FRAME_BYTES
}

/// Whether an entry asking `request` counts at its largest in [`page_fits`]: a claim, or an
/// entry that carries a floor.
pub fn weighs_most(request: Maintenance, floor: bool) -> bool {
    request == Maintenance::Local || floor
}

/// The payloads of `grants` in pages, each filled in order, its grants,
/// then its refusals, then its deferrals, while its frame fits
/// [`MAX_FRAME_BYTES`], each with `grants`' generation and signing time;
/// none when they need more than [`MAX_REPORT_PAGES`], which an answer to a
/// report whose pages [`page_fits`] never does.
pub fn grant_pages(grants: &RepoGrants) -> Option<Vec<Vec<u8>>> {
    let empty = RepoGrants {
        generation: grants.generation,
        signed_at: grants.signed_at,
        grants: Vec::new(),
        refused: Vec::new(),
        deferred: Vec::new(),
    };
    let mut pages = vec![empty.clone()];
    packed(&mut pages, &grants.grants, |page| &mut page.grants, &empty)?;
    packed(
        &mut pages,
        &grants.refused,
        |page| &mut page.refused,
        &empty,
    )?;
    packed(
        &mut pages,
        &grants.deferred,
        |page| &mut page.deferred,
        &empty,
    )?;
    let count = pages.len();
    pages
        .iter()
        .enumerate()
        .map(|(at, page)| {
            let page_of = PageOf::new(at.checked_add(1)?, count)?;
            Some(grants_payload(page, Some(page_of)))
        })
        .collect()
}

/// Adds each of `items` to the list `list` picks of the last of `pages`
/// while its frame fits, and to a new page, like `empty`, when it doesn't;
/// none past [`MAX_REPORT_PAGES`].
fn packed<T: Clone>(
    pages: &mut Vec<RepoGrants>,
    items: &[T],
    list: fn(&mut RepoGrants) -> &mut Vec<T>,
    empty: &RepoGrants,
) -> Option<()> {
    for item in items {
        let page = pages.last_mut()?;
        list(page).push(item.clone());
        if answer_fits(page) {
            continue;
        }
        list(page).pop();
        if pages.len() >= MAX_REPORT_PAGES {
            return None;
        }
        let mut next = empty.clone();
        list(&mut next).push(item.clone());
        pages.push(next);
    }
    Some(())
}

/// Whether `page`'s `RepoGrants` fits one frame at the most a signed
/// message's fields can take.
fn answer_fits(page: &RepoGrants) -> bool {
    let frame = HubFrame::Signed {
        kind: grants_kind().as_str().to_owned(),
        seq: u64::MAX,
        expires_at: u64::MAX,
        payload: encoded(&grants_payload(page, Some(LARGEST))),
        signature: encoded(&[0; SIGNATURE_BYTES]),
    };
    frame.to_text().len() <= MAX_FRAME_BYTES
}

/// `before`, the pages of an answer so far, with `page`, the next: none
/// when the two don't share one generation and signing time, or name a
/// repository twice between them.
pub fn joined(mut before: RepoGrants, page: RepoGrants) -> Option<RepoGrants> {
    if before.generation != page.generation || before.signed_at != page.signed_at {
        return None;
    }
    before.grants.extend(page.grants);
    before.refused.extend(page.refused);
    before.deferred.extend(page.deferred);
    named_once(&before).then_some(before)
}

/// Whether `grants` names each repository once, among its grants, its
/// refusals and its deferrals together.
pub(super) fn named_once(grants: &RepoGrants) -> bool {
    let mut seen = BTreeSet::new();
    grants
        .grants
        .iter()
        .map(|grant| &grant.repository)
        .chain(grants.refused.iter().map(|refusal| &refusal.repository))
        .chain(grants.deferred.iter())
        .all(|repository| seen.insert(repository))
}

#[cfg(test)]
mod tests;

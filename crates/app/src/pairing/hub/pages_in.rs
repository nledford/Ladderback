//! The pages of a machine's report the hub has taken so far on one
//! connection (#2213): nothing in them is decided until the last is in,
//! so a connection that ends between pages changes no lease (I1).

use std::collections::BTreeSet;

use domain::RepositoryId;
use domain::fleet::WireName;
use domain::maintenance::{RepositoryReport, RepositoryReports};

use super::{HubKeys, HubPairing, HubPairingError, MessageRefused, Syncing};
use crate::pairing::wire::{PageOf, page_fits, read_repos, weighs_most};

/// A report's pages taken so far: every repository they named, and the
/// last page's place.
#[derive(Debug)]
pub(super) struct PagesIn {
    reports: Vec<RepositoryReport>,
    last: PageOf,
}

impl HubPairing {
    /// Takes a page of the report of `syncing`'s agent, held in `payload`,
    /// and, once it is the last, decides every page together and answers
    /// as [`grant`](Self::grant) does; before the last, answers nothing.
    /// A page out of order, of another count than the first, naming a
    /// repository an earlier page named, or holding more than a page can
    /// as the agent fills one, refuses the whole report, as does a page
    /// that doesn't read, and any page from an agent whose `Hello` lists no
    /// `paged-reports`: its answer would be one message, larger than a
    /// frame for a report of many pages. A hub that keeps no owners counts
    /// the message and answers nothing.
    pub(super) async fn take_repos(
        &self,
        keys: &HubKeys,
        syncing: &mut Syncing,
        payload: &[u8],
    ) -> Result<Result<Vec<(WireName, Vec<u8>)>, MessageRefused>, HubPairingError> {
        let Some(owners) = &self.owners else {
            return Ok(Ok(Vec::new()));
        };
        let Ok((page, paged)) = read_repos(payload) else {
            return Ok(Err(MessageRefused::Unexpected));
        };
        let dense = paged.is_some()
            && !page_fits(
                page.iter()
                    .map(|report| weighs_most(report.request, report.floor.is_some())),
            );
        let unread = paged.is_some() && !syncing.paged;
        let page_of = paged.unwrap_or(PageOf::WHOLE);
        let reports = match syncing.report.take() {
            _ if dense || unread => return Ok(Err(MessageRefused::NotTaken)),
            None if page_of.is_first() => page,
            Some(mut before) if page_of.follows(before.last) => {
                before.reports.extend(page);
                before.reports
            }
            _ => return Ok(Err(MessageRefused::NotTaken)),
        };
        let mut named = BTreeSet::<&RepositoryId>::new();
        if !reports
            .iter()
            .all(|report| named.insert(&report.repository))
        {
            return Ok(Err(MessageRefused::NotTaken));
        }
        if !page_of.is_last() {
            syncing.report = Some(PagesIn {
                reports,
                last: page_of,
            });
            return Ok(Ok(Vec::new()));
        }
        let reports = RepositoryReports::new(reports);
        self.grant(owners, keys, syncing.agent_id, &reports, syncing.paged)
            .await
    }
}

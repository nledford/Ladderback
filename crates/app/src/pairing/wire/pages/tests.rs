use domain::RepositoryId;
use domain::fleet::{Hostname, Signature};
use domain::maintenance::{Grant, LeaseEpoch, MAX_HELD_BY_BYTES, Refusal};
use domain::planning::Maintenance;

use super::*;
use crate::pairing::wire::{read_grants, read_repos};

fn id(n: usize) -> RepositoryId {
    RepositoryId::parse(&format!("{n:064x}")).unwrap()
}

/// The most entries one page of a report takes, each a claim at its
/// largest when `claims`, or with no floor and asking no lease: no more
/// than a frame's bytes over 8, as every entry takes more. A page that
/// holds that many measures no frame (a broken encoding, #2534), and the
/// tests that fill pages with it would pack thousands of entries, each
/// measured again with every one before it, for minutes: it fails here.
fn most_on_a_page(claims: bool) -> usize {
    let bound = api::sync::MAX_FRAME_BYTES / 8;
    let most = (0..=bound)
        .take_while(|count| page_fits(std::iter::repeat_n(claims, *count)))
        .last()
        .unwrap();
    assert!(
        most < bound,
        "a page holds {most} entries, a frame's bytes over 8: page_fits measures no frame"
    );
    most
}

fn per_page() -> usize {
    most_on_a_page(true)
}

/// The last whole second there is.
fn last_second() -> Timestamp {
    Timestamp::from_second(Timestamp::MAX.as_second()).unwrap()
}

/// A signature as long as any.
fn largest_signature() -> Signature {
    let mut bytes = [0; SIGNATURE_BYTES];
    bytes[..domain::fleet::KEY_BYTES].fill(0x7f);
    Signature::from_bytes(bytes).unwrap()
}

/// An answer at the largest each entry can be: `grants` grants with the
/// largest epoch and expiry, then `refused` refusals naming the longest
/// holder in quotes, which encode twice as long, then `deferred`.
fn largest_answer(grants: usize, refused: usize, deferred: usize) -> RepoGrants {
    let holder = Hostname::parse(&"\"".repeat(MAX_HELD_BY_BYTES)).ok();
    RepoGrants {
        generation: i64::MAX.unsigned_abs(),
        signed_at: last_second(),
        grants: (0..grants)
            .map(|n| Grant {
                repository: id(n),
                epoch: LeaseEpoch::new(i64::MAX.unsigned_abs()).unwrap(),
                expires_at: last_second(),
                signature: largest_signature(),
            })
            .collect(),
        refused: (grants..grants + refused)
            .map(|n| Refusal {
                repository: id(n),
                held_by: holder.clone(),
            })
            .collect(),
        deferred: (grants + refused..grants + refused + deferred)
            .map(id)
            .collect(),
    }
}

/// A page is a page of at most [`MAX_REPORT_PAGES`]; a payload naming
/// neither field is the whole, and one naming one alone, page 0, a page
/// past the count or a count past the most refuses it.
#[test]
fn a_page_is_one_of_at_most_8() {
    assert_eq!(PageOf::read(None, None), Ok(PageOf::WHOLE));
    assert_eq!(
        PageOf::read(Some(8), Some(8)),
        PageOf::new(8, 8).ok_or(WireRefused)
    );
    assert!(PageOf::new(8, 8).is_some_and(PageOf::is_last));
    for (page, pages) in [
        (Some(1), None),
        (None, Some(1)),
        (Some(0), Some(2)),
        (Some(3), Some(2)),
        (Some(1), Some(9)),
        (Some(u64::MAX), Some(u64::MAX)),
    ] {
        assert_eq!(
            PageOf::read(page, pages),
            Err(WireRefused),
            "{page:?} of {pages:?}"
        );
    }
}

/// A page follows only the one before it, of as many pages.
#[test]
fn a_page_follows_only_the_one_before_it() {
    let page = |n, of| PageOf::new(n, of).unwrap();
    assert!(page(2, 3).follows(page(1, 3)));
    assert!(!page(3, 3).follows(page(1, 3)));
    assert!(!page(1, 3).follows(page(1, 3)));
    assert!(!page(2, 4).follows(page(1, 3)));
    assert!(page(1, 3).is_first() && !page(2, 3).is_first());
}

/// A page holds today's 9 claims at their largest, and over twice as many
/// repositories that ask no lease and carry no floor; a claim weighs most,
/// as does any entry with a floor.
#[test]
fn a_page_holds_9_claims_and_more_of_what_asks_no_lease() {
    let claims = most_on_a_page(true);
    assert!(claims >= MAX_REPORTED_REPOSITORIES_TODAY, "{claims}");
    let light = most_on_a_page(false);
    assert!(light > 2 * claims, "{light}");
    assert!(weighs_most(Maintenance::Local, false));
    assert!(weighs_most(Maintenance::Hub, true));
    assert!(!weighs_most(Maintenance::None, false));
}

const MAX_REPORTED_REPOSITORIES_TODAY: usize = super::super::MAX_REPORTED_REPOSITORIES;

/// The answer to a report of 8 full pages, every entry granted, refused
/// naming the longest holder, or deferred, at its largest, fits 8 pages,
/// each within 4096 bytes, and the pages joined in order are the answer.
#[test]
fn the_answer_to_8_full_pages_fits_8_pages_and_joins_back_whole() {
    let total = per_page() * MAX_REPORT_PAGES;
    for (grants, refused) in [(total, 0), (0, total), (total / 3, total / 3)] {
        let answer = largest_answer(grants, refused, total - grants - refused);
        let pages = grant_pages(&answer).expect("the answer fits the most pages");
        assert!(pages.len() <= MAX_REPORT_PAGES, "{}", pages.len());
        let mut whole: Option<RepoGrants> = None;
        for (at, bytes) in pages.iter().enumerate() {
            let frame = HubFrame::Signed {
                kind: grants_kind().as_str().to_owned(),
                seq: u64::MAX,
                expires_at: u64::MAX,
                payload: encoded(bytes),
                signature: encoded(&[0; SIGNATURE_BYTES]),
            };
            assert!(frame.to_text().len() <= MAX_FRAME_BYTES);
            let (page, page_of) = read_grants(bytes).unwrap();
            assert_eq!(page_of, PageOf::new(at + 1, pages.len()).unwrap());
            whole = Some(match whole {
                None => page,
                Some(before) => joined(before, page).unwrap(),
            });
        }
        assert_eq!(whole, Some(answer));
    }
}

/// An answer that needs more than 8 pages is none, and one of nothing is
/// one empty page.
#[test]
fn an_answer_past_8_pages_is_none_and_one_of_nothing_is_one_page() {
    let past = per_page() * MAX_REPORT_PAGES * 4;
    assert_eq!(grant_pages(&largest_answer(past, 0, 0)), None);
    let empty = largest_answer(0, 0, 0);
    let pages = grant_pages(&empty).unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(read_grants(&pages[0]), Ok((empty, PageOf::WHOLE)));
}

/// Pages of another generation or signing time, or naming a repository an
/// earlier page named, don't join.
#[test]
fn pages_of_another_answer_or_naming_one_twice_dont_join() {
    let first = largest_answer(1, 0, 0);
    let later = RepoGrants {
        generation: first.generation - 1,
        ..largest_answer(0, 0, 0)
    };
    assert_eq!(joined(first.clone(), later), None);
    let sooner = RepoGrants {
        signed_at: Timestamp::from_second(0).unwrap(),
        ..largest_answer(0, 0, 0)
    };
    assert_eq!(joined(first.clone(), sooner), None);
    let again = RepoGrants {
        deferred: vec![id(0)],
        ..largest_answer(0, 0, 0)
    };
    assert_eq!(joined(first.clone(), again), None);
    let next = RepoGrants {
        deferred: vec![id(1)],
        ..largest_answer(0, 0, 0)
    };
    assert!(joined(first, next).is_some());
}

/// A report's page or an answer's page that names its page alone, or a
/// count past the most, is refused as it is read, never taken for the
/// whole; one that names neither is the whole.
#[test]
fn a_page_alone_or_past_the_most_is_refused_as_it_is_read() {
    use api::sync::{GrantsPayload, ReposPayload};

    let report = |page, pages| {
        ReposPayload {
            repos: Vec::new(),
            page,
            pages,
        }
        .to_bytes()
    };
    let answer = |page, pages| {
        GrantsPayload {
            generation: 1,
            signed_at: 1_000,
            grants: Vec::new(),
            refused: Vec::new(),
            deferred: Vec::new(),
            page,
            pages,
        }
        .to_bytes()
    };
    for (page, pages) in [(Some(1), Some(9)), (Some(1), None)] {
        assert_eq!(
            read_repos(&report(page, pages)),
            Err(WireRefused),
            "{page:?} of {pages:?}"
        );
        assert_eq!(
            read_grants(&answer(page, pages)).map(|(_, page)| page),
            Err(WireRefused),
            "{page:?} of {pages:?}"
        );
    }
    assert_eq!(read_repos(&report(None, None)), Ok((Vec::new(), None)));
    assert_eq!(
        read_grants(&answer(None, None)).map(|(_, page)| page),
        Ok(PageOf::WHOLE)
    );
}

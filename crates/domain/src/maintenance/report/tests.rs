use std::collections::BTreeMap;

use super::*;
use crate::RepositoryAlias;
use crate::planning::{AgentSettings, GroupBy, Hooks, RepositoryConfig, RepositorySettings};
use crate::secrets::SecretRef;

fn numbered(n: u8) -> RepositoryId {
    RepositoryId::parse(&format!("{n:064x}")).unwrap()
}

/// The entry of the repository numbered `n`, or of none recorded yet, that
/// asks for `maintenance`.
fn entry(n: u8, id: Option<RepositoryId>, maintenance: Maintenance) -> RepositoryConfig {
    RepositoryConfig {
        locations: Default::default(),
        id,
        settings: RepositorySettings {
            repository: format!("/srv/{n}"),
            repo_hot: None,
            password: SecretRef::Env("DEMO_PASSWORD".to_owned()),
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
        },
        maintenance,
        group_by: GroupBy::default(),
        hooks: Hooks::default(),
        schedules: Default::default(),
    }
}

/// A configuration of the repositories numbered as given, each asking for
/// its maintenance, under aliases that sort the other way from their IDs.
fn config(entries: impl IntoIterator<Item = (u8, Maintenance)>) -> AgentConfig {
    let repositories = entries
        .into_iter()
        .map(|(n, maintenance)| {
            let alias = RepositoryAlias::parse(&format!("r{:03}", 255 - n)).unwrap();
            (alias, entry(n, Some(numbered(n)), maintenance))
        })
        .collect();
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        repositories,
        vec![],
    )
    .unwrap()
}

/// The plan of one page of at most `most` repositories, as a report to a
/// hub that doesn't read pages names.
fn one_page(config: &AgentConfig, most: usize) -> ReportPlan {
    ReportPlan::of(config, 1, |page| page.len() <= most)
}

/// The repositories a machine maintains itself come first, then those it
/// gives to the hub, then those nobody maintains, each by ID, whatever
/// order its aliases come in.
#[test]
fn local_claims_come_first_then_hub_then_none_each_by_id() {
    let plan = one_page(
        &config([
            (5, Maintenance::None),
            (4, Maintenance::Local),
            (1, Maintenance::Hub),
            (3, Maintenance::Local),
            (0, Maintenance::None),
            (2, Maintenance::Hub),
        ]),
        9,
    );
    assert_eq!(
        plan.pages(),
        [vec![
            (numbered(3), Maintenance::Local),
            (numbered(4), Maintenance::Local),
            (numbered(1), Maintenance::Hub),
            (numbered(2), Maintenance::Hub),
            (numbered(0), Maintenance::None),
            (numbered(5), Maintenance::None),
        ]]
    );
    assert!((0..6).all(|n| !plan.leaves_out(&numbered(n))));
}

/// Past the most a report names, the rest are left out: a `hub` or `none`
/// repository with a lower ID never displaces a claim.
#[test]
fn a_non_claim_never_displaces_a_claim() {
    let plan = one_page(
        &config(
            (0..3)
                .map(|n| (n, Maintenance::Hub))
                .chain((3..13).map(|n| (n, Maintenance::Local))),
        ),
        9,
    );
    assert_eq!(
        plan.pages().concat(),
        (3..12)
            .map(|n| (numbered(n), Maintenance::Local))
            .collect::<Vec<_>>()
    );
    assert!(plan.leaves_out(&numbered(12)));
    assert!((0..3).all(|n| plan.leaves_out(&numbered(n))));
    assert!((3..12).all(|n| !plan.leaves_out(&numbered(n))));
}

/// Exactly the most a report names fits, and one more is left out.
#[test]
fn the_most_fit_and_one_more_is_left_out() {
    let local = |count: u8| one_page(&config((0..count).map(|n| (n, Maintenance::Local))), 3);
    assert_eq!(local(3).pages().concat().len(), 3);
    assert!(!local(3).leaves_out(&numbered(2)));
    assert_eq!(local(4).pages().concat().len(), 3);
    assert!(local(4).leaves_out(&numbered(3)));
}

/// Each page is filled while it fits, a new page starts with the first
/// repository that doesn't fit the last, and past the most pages every
/// repository from the first that fits none is left out, in order (#2213).
#[test]
fn pages_fill_in_order_up_to_the_most_pages() {
    let local = |count: u8| {
        ReportPlan::of(
            &config((0..count).map(|n| (n, Maintenance::Local))),
            3,
            |page| page.len() <= 2,
        )
    };
    let named = |plan: &ReportPlan| -> Vec<Vec<u8>> {
        plan.pages()
            .iter()
            .map(|page| {
                page.iter()
                    .map(|(id, _)| (0..=u8::MAX).find(|n| numbered(*n) == *id).unwrap())
                    .collect()
            })
            .collect()
    };
    assert_eq!(named(&local(3)), [vec![0, 1], vec![2]]);
    assert_eq!(named(&local(6)), [vec![0, 1], vec![2, 3], vec![4, 5]]);
    let over = local(8);
    assert_eq!(named(&over), [vec![0, 1], vec![2, 3], vec![4, 5]]);
    assert!(over.leaves_out(&numbered(6)) && over.leaves_out(&numbered(7)));
    assert!((0..6).all(|n| !over.leaves_out(&numbered(n))));
}

/// What fits is up to the rule: a repository too large for any page is
/// left out with every one after it, even one that would fit, so a
/// non-claim never takes a claim's place.
#[test]
fn a_repository_that_fits_no_page_leaves_out_every_one_after_it() {
    let plan = ReportPlan::of(
        &config([
            (0, Maintenance::Local),
            (1, Maintenance::Local),
            (2, Maintenance::Hub),
        ]),
        8,
        |page| page.iter().all(|(id, _)| *id != numbered(1)),
    );
    assert_eq!(plan.pages(), [vec![(numbered(0), Maintenance::Local)]]);
    assert!(plan.leaves_out(&numbered(1)) && plan.leaves_out(&numbered(2)));
}

/// A report of nothing is still one page, which goes out empty; with no
/// page at all, there is nothing to send.
#[test]
fn a_report_of_nothing_is_one_empty_page() {
    let empty = config([]);
    assert_eq!(
        ReportPlan::of(&empty, MAX_REPORT_PAGES, |_| true).pages(),
        [Vec::new()]
    );
    assert!(ReportPlan::of(&empty, 0, |_| true).pages().is_empty());
}

/// An entry that records no ID yet is neither named nor left out, and a
/// repository the configuration doesn't keep is never left out.
#[test]
fn only_a_kept_repository_with_an_id_is_left_out() {
    let mut repositories = BTreeMap::from([(
        RepositoryAlias::parse("unopened").unwrap(),
        entry(9, None, Maintenance::Local),
    )]);
    repositories.insert(
        RepositoryAlias::parse("photos").unwrap(),
        entry(1, Some(numbered(1)), Maintenance::Local),
    );
    let config = AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        repositories,
        vec![],
    )
    .unwrap();
    assert_eq!(
        one_page(&config, 9).pages(),
        [vec![(numbered(1), Maintenance::Local)]]
    );
    let none = one_page(&config, 0);
    assert_eq!(none.pages(), [Vec::new()]);
    assert!(none.leaves_out(&numbered(1)));
    assert!(!none.leaves_out(&numbered(2)));
}

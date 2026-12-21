//! Whether a repository holds another agent's tagged snapshots (technical
//! design §7.3; §16, decisions 62 and 156): what a paired agent tells its
//! hub of each repository it uses, so the hub grants `agent:<id>` only for
//! a repository no other agent backs up to (I1). The agent learns it from
//! its listings of the repository and keeps only the newest such
//! snapshot's time, so it judges the 30 days at each report without
//! listing the repository again, for as long as the listing stands.

use super::other_hosts::OTHER_AGENT_RECENCY;
use super::{OwnerTag, owner_tag};
use crate::execution::plan_tags::{MACHINE_TAG_PREFIX, carries_earlier_machine_tag};
use crate::{AgentId, SignedDuration, Timestamp};

/// How long a listing's answer stands (decision 156): a repository last
/// listed longer ago is listed again before the agent's next sync, and
/// until it is, the agent says it holds another agent's snapshots.
pub const LISTING_LASTS: SignedDuration = SignedDuration::from_hours(24);

/// Whether a listing made at `listed` still stands at `now`: at most
/// [`LISTING_LASTS`] apart, either way, so a clock set back counts as time
/// passed.
pub fn listing_stands(listed: Timestamp, now: Timestamp) -> bool {
    now.duration_since(listed).abs() <= LISTING_LASTS
}

/// How long a paired machine waits after the first failed listing of a
/// repository before it lists the repository again (#2217): each failure
/// after it doubles the wait, up to [`LISTING_RETRY_MOST`].
pub const LISTING_RETRY_FIRST: SignedDuration = SignedDuration::from_mins(5);

/// The longest a paired machine waits between two failed listings of a
/// repository (#2217).
pub const LISTING_RETRY_MOST: SignedDuration = SignedDuration::from_hours(6);

/// A streak of failed listings of one repository, until a listing of it
/// succeeds (decision 210, #2217): since its first failure, when its last
/// failed, and how long the machine waits from then before listing the
/// repository again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FailedListings {
    since: Timestamp,
    last: Timestamp,
    wait: SignedDuration,
}

impl FailedListings {
    /// The streak a listing failing `at` starts: the next waits
    /// [`LISTING_RETRY_FIRST`].
    pub fn first(at: Timestamp) -> Self {
        Self {
            since: at,
            last: at,
            wait: LISTING_RETRY_FIRST,
        }
    }

    /// The streak once another listing failed `at`: the next waits twice as
    /// long as this one did, at most [`LISTING_RETRY_MOST`].
    #[must_use]
    pub fn again(self, at: Timestamp) -> Self {
        Self {
            since: self.since,
            last: at,
            wait: self.wait.saturating_mul(2).min(LISTING_RETRY_MOST),
        }
    }

    /// When the first listing of the streak failed.
    pub fn since(&self) -> Timestamp {
        self.since
    }

    /// Whether the machine lists the repository again at `now`: once the
    /// wait has passed since the last failure, either way on the clock, so
    /// a clock set back counts as time passed: it never holds a repository
    /// back longer than the wait and twice the time it went back.
    pub fn retry_due(&self, now: Timestamp) -> bool {
        now.duration_since(self.last).abs() >= self.wait
    }
}

/// The newest snapshot another agent tagged, among one listing of a
/// repository: none when the listing held no such snapshot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OtherAgentsSnapshots {
    newest: Option<Timestamp>,
}

impl OtherAgentsSnapshots {
    /// Among `snapshots`, each its time and its tags, as the agent `agent`
    /// listed them. A snapshot is another agent's when its
    /// `ladderback-machine:` tags name another agent, or disagree, which
    /// `agent`'s tag alone no longer proves was made here, or when it still
    /// carries an earlier build's `ladderback-agent:` tag, which names no
    /// machine this build reads (decision 163). One they name `agent` in,
    /// as the history of an earlier installation once adopted into a plan
    /// of this agent, and one no agent tagged, aren't.
    pub fn of<'a>(
        agent: &AgentId,
        snapshots: impl IntoIterator<Item = (Timestamp, &'a [String])>,
    ) -> Self {
        let own = agent.as_uuid().hyphenated().to_string();
        let newest = snapshots
            .into_iter()
            .filter(|(_, tags)| {
                carries_earlier_machine_tag(tags)
                    || match owner_tag(tags, MACHINE_TAG_PREFIX) {
                        OwnerTag::One(tagger) => tagger != own,
                        OwnerTag::Disagree => true,
                        OwnerTag::Absent => false,
                    }
            })
            .map(|(time, _)| time)
            .max();
        Self { newest }
    }

    /// Whether one of them is recent at `now`: made in the
    /// `OTHER_AGENT_RECENCY` up to `now`, or later, by a clock ahead of
    /// this one.
    pub fn recent_at(&self, now: Timestamp) -> bool {
        self.newest.is_some_and(|time| recent(time, now))
    }
}

/// Whether a snapshot another agent tagged at `time` is recent at `now`
/// (decision 62): in the [`OTHER_AGENT_RECENCY`] up to `now`, inclusive, or
/// after it. A `now` too near the start of time to go back from counts
/// every snapshot before it.
pub(super) fn recent(time: Timestamp, now: Timestamp) -> bool {
    let since = now
        .checked_sub(OTHER_AGENT_RECENCY)
        .unwrap_or(Timestamp::MIN);
    time >= since
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::plan_tags::PLAN_TAG_PREFIX;
    use crate::{SignedDuration, Uuid};

    fn agent() -> AgentId {
        AgentId::from_uuid(Uuid::from_u128(1))
    }

    fn another_agent() -> AgentId {
        AgentId::from_uuid(Uuid::from_u128(2))
    }

    fn now() -> Timestamp {
        Timestamp::from_second(1_800_000_000).expect("a time")
    }

    fn days(count: i64) -> SignedDuration {
        SignedDuration::from_hours(count * 24)
    }

    /// The tags `agent`'s plan `home` gives its snapshots.
    fn tags_of(agent: &AgentId) -> Vec<String> {
        vec![
            format!("{PLAN_TAG_PREFIX}home"),
            format!("{MACHINE_TAG_PREFIX}{}", agent.as_uuid().hyphenated()),
        ]
    }

    /// Whether `listing`, each snapshot's time and tags, held another
    /// agent's recent snapshot for [`agent`] at [`now`].
    fn recent(listing: &[(Timestamp, Vec<String>)]) -> bool {
        OtherAgentsSnapshots::of(
            &agent(),
            listing.iter().map(|(time, tags)| (*time, tags.as_slice())),
        )
        .recent_at(now())
    }

    #[test]
    fn another_agents_snapshot_is_recent_for_exactly_30_days_and_while_it_lies_ahead() {
        let nanosecond = SignedDuration::from_nanos(1);
        for (made, counts) in [
            (now() - days(1), true),
            (now() - days(30), true),
            (now() - days(30) - nanosecond, false),
            (now() - days(400), false),
            (now() + days(2), true),
        ] {
            assert_eq!(
                recent(&[(made, tags_of(&another_agent()))]),
                counts,
                "{made}"
            );
        }
    }

    #[test]
    fn a_snapshot_this_agent_tagged_or_no_agent_tagged_is_no_other_agents() {
        assert!(!recent(&[(now(), tags_of(&agent()))]));
        assert!(!recent(&[(now(), vec!["daily".to_owned()])]));
        assert!(!recent(&[(now(), Vec::new())]));
        assert!(!recent(&[]));
    }

    #[test]
    fn a_snapshot_whose_agent_tags_disagree_is_another_agents_even_naming_this_one() {
        let mut tags = tags_of(&agent());
        tags.push(format!(
            "{MACHINE_TAG_PREFIX}{}",
            another_agent().as_uuid().hyphenated()
        ));
        assert!(recent(&[(now() - days(3), tags)]));
    }

    /// A snapshot an earlier build tagged `ladderback-agent:` names no
    /// machine this build reads, so the hub hears the repository is shared
    /// until it is retagged, whichever machine it names: read only to fail
    /// closed, never as this agent's (I1; §16, decision 163).
    #[test]
    fn a_snapshot_an_earlier_build_tagged_is_another_agents_whichever_it_names() {
        for named in [agent(), another_agent()] {
            let tags = vec![
                format!("{PLAN_TAG_PREFIX}home"),
                format!("ladderback-agent:{}", named.as_uuid().hyphenated()),
            ];
            assert!(recent(&[(now() - days(3), tags.clone())]), "{named:?}");
            assert!(!recent(&[(now() - days(31), tags)]), "{named:?}");
        }
    }

    #[test]
    fn the_newest_of_another_agents_snapshots_decides_whatever_the_listings_order() {
        let old = (now() - days(90), tags_of(&another_agent()));
        let new = (now() - days(3), tags_of(&another_agent()));
        let own = (now(), tags_of(&agent()));
        assert!(recent(&[old.clone(), new.clone(), own.clone()]));
        assert!(recent(&[new, old.clone(), own.clone()]));
        assert!(!recent(&[old, own]));
    }

    #[test]
    fn a_listing_is_judged_at_each_now_it_is_asked_at() {
        let listed = OtherAgentsSnapshots::of(
            &agent(),
            [(now() - days(29), tags_of(&another_agent()).as_slice())],
        );
        assert!(listed.recent_at(now()));
        assert!(listed.recent_at(now() + days(1)));
        assert!(!listed.recent_at(now() + days(2)));
    }

    #[test]
    fn a_now_near_the_start_of_time_counts_every_earlier_snapshot() {
        let listed = OtherAgentsSnapshots::of(
            &agent(),
            [(Timestamp::MIN, tags_of(&another_agent()).as_slice())],
        );
        assert!(listed.recent_at(Timestamp::MIN));
    }
}

#[cfg(test)]
mod failed_listings {
    use super::*;

    fn at() -> Timestamp {
        Timestamp::from_second(1_800_000_000).expect("a time")
    }

    fn minutes(count: i64) -> SignedDuration {
        SignedDuration::from_mins(count)
    }

    /// The wait after each failure of a streak whose listings fail one
    /// another as soon as each is due.
    fn waits(failures: usize) -> Vec<SignedDuration> {
        let mut now = at();
        let mut streak = FailedListings::first(now);
        let mut waits = Vec::new();
        for _ in 0..failures {
            let wait = (0_i64..=24 * 60)
                .map(minutes)
                .find(|wait| streak.retry_due(now + *wait))
                .expect("a retry comes");
            waits.push(wait);
            now += wait;
            streak = streak.again(now);
        }
        waits
    }

    #[test]
    fn the_wait_is_5_minutes_then_doubles_after_each_failure_up_to_6_hours() {
        assert_eq!(LISTING_RETRY_FIRST, minutes(5));
        assert_eq!(LISTING_RETRY_MOST, SignedDuration::from_hours(6));
        assert_eq!(
            waits(10),
            [5, 10, 20, 40, 80, 160, 320, 360, 360, 360].map(minutes)
        );
    }

    #[test]
    fn a_retry_is_due_exactly_when_the_wait_has_passed_since_the_last_failure() {
        let nanosecond = SignedDuration::from_nanos(1);
        let streak = FailedListings::first(at());
        assert!(!streak.retry_due(at()));
        assert!(!streak.retry_due(at() + minutes(5) - nanosecond));
        assert!(streak.retry_due(at() + minutes(5)));
        let again = streak.again(at() + minutes(7));
        assert!(!again.retry_due(at() + minutes(17) - nanosecond));
        assert!(again.retry_due(at() + minutes(17)));
    }

    /// A clock set back counts as time passed, so a repository is never
    /// held back for good by a clock that went back.
    #[test]
    fn a_clock_set_back_counts_as_time_passed() {
        let nanosecond = SignedDuration::from_nanos(1);
        let streak = FailedListings::first(at());
        assert!(!streak.retry_due(at() - minutes(5) + nanosecond));
        assert!(streak.retry_due(at() - minutes(5)));
        assert!(streak.retry_due(at() - SignedDuration::from_hours(24 * 400)));
    }

    #[test]
    fn a_streak_is_dated_from_its_first_failure() {
        let streak = FailedListings::first(at())
            .again(at() + minutes(5))
            .again(at() + minutes(15));
        assert_eq!(streak.since(), at());
    }
}

#[cfg(test)]
mod standing {
    use super::*;

    #[test]
    fn a_listing_stands_for_exactly_a_day_either_way_on_the_clock() {
        let listed = Timestamp::from_second(1_800_000_000).expect("a time");
        let day = SignedDuration::from_hours(24);
        let nanosecond = SignedDuration::from_nanos(1);
        for (now, stands) in [
            (listed, true),
            (listed + day, true),
            (listed + day + nanosecond, false),
            (listed - day, true),
            (listed - day - nanosecond, false),
        ] {
            assert_eq!(listing_stands(listed, now), stands, "{now}");
        }
    }
}

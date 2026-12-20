//! The tray following the daemon (decision 242; #1352; decision 244; decision
//! 251): the tray's state, read on start, again on every operation event or
//! status hint, and at least every [`STATUS_READ_EVERY`] as a safety net,
//! while the daemon doesn't answer, why. Its builds are compared before the
//! status is read, so a daemon whose status this build can't read is a
//! different build, not an error. A stream that drops is followed again after
//! a capped backoff, and the status read again then, so a missed event can't
//! leave the state wrong past one read. A timed read that follows a stream
//! which held warns, one fact at a time, when a status fact outside the
//! time-driven ones changed with no event announcing it within
//! [`HINT_GRACE`] (decision 251).

use std::collections::BTreeMap;
use std::sync::Arc;

use api::{StatusFact, Topic};
use domain::desktop::builds::{Build, skew};
use domain::desktop::not_answering::{
    CantRead, LOCK_READ_EVERY, LockHolder, ProcessId, STREAM_HELD, reconnect_after,
};
use domain::desktop::tray_state::{
    DaemonStatus, Live, PlanReading, Progress, STATUS_READ_EVERY, TrayState,
};
use domain::execution::plan_state::PlanState;
use domain::{OperationId, SignedDuration, Timestamp};
use futures::future::{self, Either, FutureExt};
use futures::stream::{BoxStream, StreamExt};

use crate::ports::{Clock, DaemonEvent, DaemonFeed, DataFolderHolder, FeedError};

/// How long after a timed read that found a change the tray waits for the
/// hint announcing it before it warns that none came (decision 251, rule 8):
/// the daemon holds a hint up to
/// [`HINT_COALESCE_EVERY`](crate::event_bus::HINT_COALESCE_EVERY), and a read
/// of the status can itself find a hand edit of the configuration and
/// announce it, so a timed read can land between a change and its hint. Ten
/// times that wait leaves room for the hint's trip over the socket.
pub const HINT_GRACE: SignedDuration = SignedDuration::from_secs(1);

/// Follows the daemon and works out the tray's state.
///
/// [`next`](Self::next) is cancel-safe: a shell may drop its future, as a
/// `select!` against the menu's channel does, and call it again, losing no
/// event and no part of a wait. To cut a wait for the next try short (after
/// Start Ladderback), it drops that future, calls
/// [`try_now`](Self::try_now) and then `next` again.
pub struct FollowDaemon {
    feed: Arc<dyn DaemonFeed>,
    holder: Arc<dyn DataFolderHolder>,
    clock: Arc<dyn Clock>,
    /// The tray's own build.
    build: Build,
    /// The daemon, while it is followed.
    followed: Option<Followed>,
    /// The progress each running operation reported last.
    progress: BTreeMap<OperationId, Progress>,
    /// The wait before the last try to reach the daemon, none after a
    /// stream that held.
    wait: Option<SignedDuration>,
    /// When, in monotonic time, the next try to reach the daemon is due,
    /// once a wait for it began: kept until that try ends, so a wait
    /// dropped and begun again neither starts over nor doubles.
    try_at: Option<SignedDuration>,
    /// The data folder's lock as last read, whether the daemon answered
    /// since or not: it is read at most once in [`LOCK_READ_EVERY`].
    lock: Option<LockReading>,
    /// The reading the state shows while the daemon doesn't answer; none
    /// while it is followed or can't be read for another reason.
    shown: Option<LockReading>,
}

/// The data folder's lock as read, with the service's process, and when,
/// in monotonic time, it was read.
#[derive(Clone, Copy)]
struct LockReading {
    read_at: SignedDuration,
    holder: LockHolder,
    service: Option<ProcessId>,
}

/// A daemon followed: its events, and the status last read.
struct Followed {
    events: BoxStream<'static, DaemonEvent>,
    status: DaemonStatus,
    /// When, in monotonic time, it began to be followed.
    since: SignedDuration,
    /// When, in monotonic time, its status was last read.
    read_at: SignedDuration,
    /// Whether its stream told of anything.
    heard: bool,
    /// Why its status is to be read again before anything else: a read
    /// begun and dropped, and whether an event or the timer began it.
    stale: Option<ReadCause>,
    /// The facts a timed read found changed with no event announcing them,
    /// warned of at [`HINT_GRACE`] after that read unless a hint comes
    /// first.
    unannounced: Option<Unannounced>,
}

/// The facts a timed read found changed with no event announcing them, and
/// when, in monotonic time, the tray warns of them if no hint came.
struct Unannounced {
    facts: Vec<StatusFact>,
    warn_at: SignedDuration,
}

/// Why the tray is reading the daemon's status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadCause {
    /// An event asked for it; the event announced whatever changed.
    Event,
    /// The timer the status gave, or [`STATUS_READ_EVERY`], asked for it.
    Timed,
}

impl Followed {
    /// Whether the status last read shows `operation` running.
    fn runs(&self, operation: OperationId) -> bool {
        self.status
            .operations
            .iter()
            .any(|live| live.operation == operation && live.live == Live::Running)
    }

    /// When its status is to be read again with no event: the time the
    /// status said it changes on its own, or [`STATUS_READ_EVERY`] after it
    /// was last read, whichever comes first. The second is counted from the
    /// last read in monotonic time, so a wait dropped and begun again
    /// doesn't put it back.
    fn read_again_at(&self, clock: &dyn Clock) -> Option<Timestamp> {
        let since_read = clock.monotonic().saturating_sub(self.read_at);
        let timed = clock
            .now()
            .checked_add(STATUS_READ_EVERY.saturating_sub(since_read))
            .ok();
        self.status.review_at.into_iter().chain(timed).min()
    }

    /// Whether its stream held, at monotonic `now`: it told of something,
    /// or lived [`STREAM_HELD`].
    fn held(&self, now: SignedDuration) -> bool {
        self.heard || now.saturating_sub(self.since) >= STREAM_HELD
    }
}

/// What woke the tray while it followed the daemon.
enum Woke {
    /// An event, or `None` when the stream ended.
    Event(Option<DaemonEvent>),
    /// The time to warn of the facts a timed read found changed came with
    /// no hint.
    Unannounced,
    /// The time the status said it changes on its own, [`STATUS_READ_EVERY`]
    /// after it was last read, or a read of it begun and dropped.
    Reread(ReadCause),
}

impl FollowDaemon {
    /// Follows the daemon through `feed`, telling why it doesn't answer by
    /// `holder`, for a tray of `build`.
    pub fn new(
        feed: Arc<dyn DaemonFeed>,
        holder: Arc<dyn DataFolderHolder>,
        clock: Arc<dyn Clock>,
        build: Build,
    ) -> Self {
        Self {
            feed,
            holder,
            clock,
            build,
            followed: None,
            progress: BTreeMap::new(),
            wait: None,
            try_at: None,
            lock: None,
            shown: None,
        }
    }

    /// Reaches the daemon and reads it: the tray's state now.
    pub async fn start(&mut self) -> TrayState {
        self.connect().await
    }

    /// Cuts the wait for the next try to reach the daemon short: the next
    /// [`next`](Self::next) tries at once. While the daemon is followed,
    /// there is no wait to cut.
    pub fn try_now(&mut self) {
        if self.followed.is_none() {
            self.try_at = Some(self.clock.monotonic());
        }
    }

    /// Waits for what comes next (an event, the time the state changes on
    /// its own, or the next try to reach the daemon) and returns the state
    /// after it. Cancel-safe: see [`FollowDaemon`].
    pub async fn next(&mut self) -> TrayState {
        loop {
            let woke = {
                let Some(followed) = self.followed.as_mut() else {
                    return self.reconnect().await;
                };
                if let Some(cause) = followed.stale {
                    Woke::Reread(cause)
                } else {
                    let review = match followed.read_again_at(self.clock.as_ref()) {
                        Some(at) => self.clock.sleep_until(at).left_future(),
                        None => future::pending().right_future(),
                    };
                    let warn = match followed.unannounced.as_ref() {
                        Some(unannounced) => self
                            .clock
                            .sleep(unannounced.warn_at.saturating_sub(self.clock.monotonic()))
                            .left_future(),
                        None => future::pending().right_future(),
                    };
                    match future::select(followed.events.next(), future::select(review, warn)).await
                    {
                        Either::Left((event, _)) => Woke::Event(event),
                        Either::Right((Either::Left(((), _)), _)) => Woke::Reread(ReadCause::Timed),
                        Either::Right((Either::Right(((), _)), _)) => Woke::Unannounced,
                    }
                }
            };
            return match woke {
                Woke::Unannounced => {
                    if let Some(unannounced) = self
                        .followed
                        .as_mut()
                        .and_then(|followed| followed.unannounced.take())
                    {
                        warn_unannounced(&unannounced.facts);
                    }
                    continue;
                }
                Woke::Event(None) => self.dropped().await,
                Woke::Event(Some(event)) => {
                    if let Some(followed) = self.followed.as_mut() {
                        followed.heard = true;
                        if event == DaemonEvent::Changed {
                            followed.unannounced = None;
                        }
                    }
                    if let DaemonEvent::Progress {
                        operation,
                        progress,
                    } = event
                    {
                        self.progress.insert(operation, progress);
                        if let Some(followed) = self.followed.as_ref()
                            && followed.runs(operation)
                        {
                            return TrayState::of(&followed.status, &self.progress);
                        }
                    }
                    self.reread(ReadCause::Event).await
                }
                Woke::Reread(cause) => self.reread(cause).await,
            };
        }
    }

    /// Tries to reach the daemon again once its wait is over, and while it
    /// waits, works out a state that changes on its own when it does.
    async fn reconnect(&mut self) -> TrayState {
        let now = self.clock.monotonic();
        let try_at = match self.try_at {
            Some(at) => at,
            None => {
                let wait = reconnect_after(self.wait);
                self.wait = Some(wait);
                let at = now.saturating_add(wait);
                self.try_at = Some(at);
                at
            }
        };
        let until_try = try_at.saturating_sub(now);
        if let Some(reading) = self.shown {
            let review = self.why(reading).review_at();
            if let Some(review) = review
                && self.clock.now().duration_until(review) < until_try
            {
                self.clock.sleep_until(review).await;
                return TrayState::cant_read(self.why(reading));
            }
        }
        self.clock.sleep(until_try).await;
        let state = self.connect().await;
        self.try_at = None;
        state
    }

    /// Reads the daemon's build, and when this tray reads it, follows its
    /// events and reads its status: following first, so no change between
    /// the two goes unheard.
    async fn connect(&mut self) -> TrayState {
        let build = match self.feed.build().await {
            Ok(build) => build,
            Err(error) => return self.unanswered(error).await,
        };
        if let Some(older) = skew(&self.build, &build) {
            self.shown = None;
            return TrayState::cant_read(CantRead::DifferentBuild { older });
        }
        let events = match self.feed.follow().await {
            Ok(events) => events,
            Err(error) => return self.unanswered(error).await,
        };
        match self.feed.status().await {
            Ok(status) => {
                self.shown = None;
                let now = self.clock.monotonic();
                let followed = Followed {
                    events,
                    status: self.floored(status),
                    since: now,
                    read_at: now,
                    heard: false,
                    stale: None,
                    unannounced: None,
                };
                let state = state_of(&followed, &mut self.progress);
                self.followed = Some(followed);
                state
            }
            Err(error) => self.unanswered(error).await,
        }
    }

    /// Reads the status again, still following the daemon, for `cause`.
    async fn reread(&mut self, cause: ReadCause) -> TrayState {
        if let Some(followed) = self.followed.as_mut() {
            followed.stale = Some(cause);
        }
        match self.feed.status().await {
            Ok(status) => self.show(status, cause),
            Err(error) => {
                self.stop_following();
                self.unanswered(error).await
            }
        }
    }

    /// The daemon's stream ended: it is tried again after its wait.
    async fn dropped(&mut self) -> TrayState {
        self.stop_following();
        self.reconnect().await
    }

    /// Stops following the daemon; the backoff starts over after a stream
    /// that held.
    fn stop_following(&mut self) {
        if let Some(followed) = self.followed.take()
            && followed.held(self.clock.monotonic())
        {
            self.wait = None;
        }
    }

    /// Keeps `status` as the one last read of the daemon followed, and
    /// works out the state from it. A timed read that follows a stream which
    /// held finds each fact outside the time-driven arm that changed with no
    /// event announcing it, and the tray warns of them [`HINT_GRACE`] later
    /// unless a hint comes first (decision 251).
    fn show(&mut self, status: DaemonStatus, cause: ReadCause) -> TrayState {
        let status = self.floored(status);
        let Some(followed) = self.followed.as_mut() else {
            return TrayState::of(&status, &self.progress);
        };
        let now = self.clock.monotonic();
        if cause == ReadCause::Timed && followed.held(now) {
            let facts = unannounced(&followed.status, &status);
            if !facts.is_empty() {
                let warn_at = now.saturating_add(HINT_GRACE);
                match followed.unannounced.as_mut() {
                    Some(earlier) => earlier.facts.extend(
                        facts
                            .into_iter()
                            .filter(|fact| !earlier.facts.contains(fact))
                            .collect::<Vec<_>>(),
                    ),
                    None => followed.unannounced = Some(Unannounced { facts, warn_at }),
                }
            }
        }
        followed.status = status;
        followed.read_at = now;
        followed.stale = None;
        state_of(followed, &mut self.progress)
    }

    /// `status`, a time to read it again at or before now taken as none:
    /// the daemon never sends one, and reading again at once would only
    /// find it again.
    fn floored(&self, mut status: DaemonStatus) -> DaemonStatus {
        if status.review_at.is_some_and(|at| at <= self.clock.now()) {
            status.review_at = None;
        }
        status
    }

    /// The state of a daemon that refused, didn't answer, or answered what
    /// can't be read.
    async fn unanswered(&mut self, error: FeedError) -> TrayState {
        self.shown = None;
        let why = match error {
            FeedError::NoAccess => CantRead::NoAccess,
            FeedError::Unreadable => CantRead::AnswerUnreadable,
            FeedError::NotAnswering => {
                let reading = self.read_lock().await;
                self.shown = Some(reading);
                self.why(reading)
            }
        };
        TrayState::cant_read(why)
    }

    /// Why the daemon doesn't answer now, by `reading`.
    fn why(&self, reading: LockReading) -> CantRead {
        CantRead::of(reading.holder, reading.service, self.clock.now())
    }

    /// The data folder's lock, read at most once in [`LOCK_READ_EVERY`],
    /// whether the daemon answered since or not: a read takes the lock for
    /// a moment, which refuses a daemon starting then. The service's
    /// process is asked for only when a process holds the lock.
    async fn read_lock(&mut self) -> LockReading {
        let now = self.clock.monotonic();
        if let Some(reading) = self.lock
            && now.saturating_sub(reading.read_at) < LOCK_READ_EVERY
        {
            return reading;
        }
        let holder = self.holder.holder().await;
        let service = match holder {
            LockHolder::Held { .. } => self.holder.service_process().await,
            LockHolder::Free | LockHolder::Unreadable => None,
        };
        let reading = LockReading {
            read_at: now,
            holder,
            service,
        };
        self.lock = Some(reading);
        reading
    }
}

/// The state of the daemon `followed`, keeping the `progress` of only the
/// operations its status shows running. Dropping the rest only bounds the
/// map: an operation's ID is never used again, so the progress of one that
/// ended is never shown whether it is kept or not.
fn state_of(followed: &Followed, progress: &mut BTreeMap<OperationId, Progress>) -> TrayState {
    progress.retain(|operation, _| followed.runs(*operation));
    TrayState::of(&followed.status, progress)
}

/// Each status fact the tray reads that differs between `before` and
/// `after`, by how decision 251 announces it, after a timed read no event
/// asked for. This destructures the status and each fact in it without
/// `..`, so a fact added to what the tray reads doesn't compile until it is
/// mapped. The time-driven facts are left out: a plan turning Overdue and
/// `review_at` change with time alone, and the client reads them again when
/// the status says.
fn unannounced(before: &DaemonStatus, after: &DaemonStatus) -> Vec<StatusFact> {
    let DaemonStatus {
        plans,
        operations,
        unreadable_repositories,
        repository_attention,
        skipped_maintenance,
        full_disk_access,
        review_at: _,
    } = after;
    let mut facts = Vec::new();
    if plans_changed(&before.plans, plans) {
        facts.push(StatusFact::Topic(Topic::Plans));
    }
    if before.operations != *operations {
        facts.push(StatusFact::Operation);
    }
    if before.unreadable_repositories != *unreadable_repositories {
        facts.push(StatusFact::Topic(Topic::UnreadableRepositories));
    }
    if before.repository_attention != *repository_attention {
        facts.push(StatusFact::Topic(Topic::RepositoryAttention));
    }
    if before.skipped_maintenance != *skipped_maintenance {
        facts.push(StatusFact::Topic(Topic::MaintainedRepositories));
    }
    if before.full_disk_access != *full_disk_access {
        facts.push(StatusFact::Topic(Topic::FullDiskAccess));
    }
    facts
}

/// Warns, one fact at a time, of `facts`, changed with no event announcing
/// them (decision 251, rule 8).
fn warn_unannounced(facts: &[StatusFact]) {
    for fact in facts {
        log::warn!(
            "the daemon's status changed in {} with no event announcing it; the tray read it on its timed read",
            fact_name(*fact)
        );
    }
}

/// The name a warning gives `fact`: its topic's, or the operations an
/// operation event announces.
fn fact_name(fact: StatusFact) -> &'static str {
    match fact {
        StatusFact::Operation | StatusFact::Topic(Topic::Operations) => "operations",
        StatusFact::Topic(Topic::Plans) => "plans",
        StatusFact::Topic(Topic::UnreadableRepositories) => "unreadable-repositories",
        StatusFact::Topic(Topic::FullDiskAccess) => "full-disk-access",
        StatusFact::Topic(Topic::MaintainedRepositories) => "maintained-repositories",
        StatusFact::Topic(Topic::RepositoryAttention) => "repository-attention",
        StatusFact::Topic(Topic::UntoldFailures) => "untold-failures",
        StatusFact::Topic(Topic::Unknown) => "an unknown topic",
        StatusFact::TimeDriven => "a time-driven fact",
    }
}

/// Whether `before` and `after` show a different plan, plan order or plan
/// state, except a plan turning Overdue, which time alone does.
fn plans_changed(before: &[PlanReading], after: &[PlanReading]) -> bool {
    before.len() != after.len()
        || before.iter().zip(after).any(|(before, after)| {
            let PlanReading { plan, state } = after;
            before.plan != *plan || (before.state != *state && *state != Some(PlanState::Overdue))
        })
}

#[cfg(test)]
mod tests;

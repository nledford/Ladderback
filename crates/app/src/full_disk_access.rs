//! Full Disk Access on macOS (technical design §3.1, §16 decision 115): the
//! agent runs its Full Disk Access probe when it starts, before each backup
//! and when a person asks it to check again, and keeps what the last probe
//! found, which the start page reads. A backup takes the probe's answer from
//! just before it ([`crate::execution::RunOperation::with_full_disk_access`]),
//! so a grant given since the start counts from the next backup on.

use std::sync::{Arc, Mutex, PoisonError};

use api::{Topic, UiEvent};
use domain::execution::full_disk_access::FullDiskAccess;

use crate::ports::{EventBus, FullDiskAccessProbe};

/// What the agent's log says of Full Disk Access when it starts: one line,
/// and only for a grant found missing. An unknown answer says nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartNote {
    FullDiskAccessMissing,
}

/// The agent's Full Disk Access probe, and what it found last.
pub struct FullDiskAccessCheck {
    probe: Arc<dyn FullDiskAccessProbe>,
    found: Mutex<Option<FullDiskAccess>>,
    /// Where a change of what the probe found is announced (decision 251).
    events: Option<Arc<dyn EventBus>>,
}

impl FullDiskAccessCheck {
    pub fn new(probe: Arc<dyn FullDiskAccessProbe>) -> Self {
        Self {
            probe,
            found: Mutex::new(None),
            events: None,
        }
    }

    /// Announces each change of what the probe found on `events`.
    pub fn with_events(mut self, events: Arc<dyn EventBus>) -> Self {
        self.events = Some(events);
        self
    }

    /// Runs the probe as the agent starts, and keeps what it found: the line
    /// the log then says, if any. It announces no hint: no page can read the
    /// status before the daemon serves, so starting is not a change to tell.
    pub async fn at_start(&self) -> Option<StartNote> {
        match self.probe_now().await.0 {
            FullDiskAccess::Missing => Some(StartNote::FullDiskAccessMissing),
            FullDiskAccess::Granted | FullDiskAccess::Unknown => None,
        }
    }

    /// Runs the probe now, before a backup or when a person asks to check
    /// again, and keeps what it found.
    pub async fn check(&self) -> FullDiskAccess {
        let (found, changed) = self.probe_now().await;
        if changed && let Some(events) = &self.events {
            events
                .publish(UiEvent::Changed {
                    topics: vec![Topic::FullDiskAccess],
                })
                .await;
        }
        found
    }

    /// Runs the probe, keeps what it found, and says whether that differs
    /// from what the last probe found.
    async fn probe_now(&self) -> (FullDiskAccess, bool) {
        let found = self.probe.probe().await;
        let mut last = self.found.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = *last != Some(found);
        *last = Some(found);
        (found, changed)
    }

    /// What the last probe found; `None` before the first.
    pub fn found(&self) -> Option<FullDiskAccess> {
        *self.found.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use futures::{FutureExt, StreamExt};

    use super::*;
    use crate::fakes::{FakeFullDiskAccessProbe, InMemoryEventBus};

    #[tokio::test]
    async fn the_start_probe_keeps_its_answer_without_a_hint() {
        let probe = Arc::new(FakeFullDiskAccessProbe::new(FullDiskAccess::Missing));
        let events = Arc::new(InMemoryEventBus::new());
        let mut heard = events.subscribe().await;
        let check = FullDiskAccessCheck::new(Arc::clone(&probe) as Arc<dyn FullDiskAccessProbe>)
            .with_events(events);

        assert_eq!(
            check.at_start().await,
            Some(StartNote::FullDiskAccessMissing)
        );
        assert_eq!(check.found(), Some(FullDiskAccess::Missing));
        assert_eq!(heard.next().now_or_never().flatten(), None);
    }

    #[tokio::test]
    async fn a_changed_probe_answer_names_full_disk_access_once() {
        let probe = Arc::new(FakeFullDiskAccessProbe::new(FullDiskAccess::Missing));
        let events = Arc::new(InMemoryEventBus::new());
        let mut heard = events.subscribe().await;
        let check = FullDiskAccessCheck::new(Arc::clone(&probe) as Arc<dyn FullDiskAccessProbe>)
            .with_events(events);

        assert_eq!(check.check().await, FullDiskAccess::Missing);
        assert_eq!(
            heard.next().now_or_never().flatten(),
            Some(UiEvent::Changed {
                topics: vec![Topic::FullDiskAccess],
            })
        );
        assert_eq!(check.check().await, FullDiskAccess::Missing);
        assert!(
            heard.next().now_or_never().flatten().is_none(),
            "an unchanged answer says nothing"
        );
        probe.set(FullDiskAccess::Granted);
        assert_eq!(check.check().await, FullDiskAccess::Granted);
        assert_eq!(
            heard.next().now_or_never().flatten(),
            Some(UiEvent::Changed {
                topics: vec![Topic::FullDiskAccess],
            })
        );
        assert_eq!(check.found(), Some(FullDiskAccess::Granted));
    }
}

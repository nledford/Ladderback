//! A [`Notifier`] that records what it delivers, and fails a delivery to a
//! URL told to fail as told.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;

use crate::ports::{Notification, Notifier, NotifyError};

/// Records each notification it accepts. A URL that isn't `http` or `https`
/// is [`NotifyError::InvalidAddress`], as the real adapter has it.
#[derive(Debug, Default)]
pub struct RecordingNotifier {
    delivered: Mutex<Vec<Notification>>,
    failing: Mutex<HashMap<String, NotifyError>>,
    /// Each delivery waits for this lock, so a test that holds it keeps
    /// the channel from answering, as a slow one.
    gate: Arc<futures::lock::Mutex<()>>,
    /// How many deliveries wait for the gate now.
    waiting: AtomicUsize,
}

impl RecordingNotifier {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every delivery to `url` from now on fails with `error`.
    pub fn fail_at(&self, url: &str, error: NotifyError) {
        self.failing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(url.to_owned(), error);
    }

    /// Deliveries to `url` from now on are taken again, as by a channel
    /// that is back.
    pub fn answer_at(&self, url: &str) {
        self.failing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(url);
    }

    /// The lock each delivery waits for: holding it keeps every delivery
    /// waiting until it is let go.
    pub fn gate(&self) -> Arc<futures::lock::Mutex<()>> {
        Arc::clone(&self.gate)
    }

    /// How many deliveries wait for the gate now, so a test that holds it
    /// knows a delivery has begun.
    pub fn waiting(&self) -> usize {
        self.waiting.load(Ordering::SeqCst)
    }

    /// What was delivered, in order.
    pub fn delivered(&self) -> Vec<Notification> {
        self.delivered
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[async_trait]
impl Notifier for RecordingNotifier {
    async fn deliver(&self, notification: &Notification) -> Result<(), NotifyError> {
        let url = notification.destination.url.expose();
        if !is_http(url) {
            return Err(NotifyError::InvalidAddress);
        }
        let waiting = Waiting::begin(&self.waiting);
        drop(self.gate.lock().await);
        drop(waiting);
        let failing = self
            .failing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(url)
            .copied();
        if let Some(error) = failing {
            return Err(error);
        }
        self.delivered
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(notification.clone());
        Ok(())
    }
}

/// Whether `url` is `http` or `https` with a host.
fn is_http(url: &str) -> bool {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"));
    rest.and_then(|rest| rest.split(['/', '?', '#']).next())
        .is_some_and(|host| !host.is_empty())
}

/// One delivery counted as waiting for the gate until it is dropped, so a
/// delivery canceled while it waits is counted no more.
struct Waiting<'a>(&'a AtomicUsize);

impl<'a> Waiting<'a> {
    fn begin(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::SeqCst);
        Self(count)
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use domain::Timestamp;
    use domain::notifications::{ChannelKind, Event, EventKind};
    use domain::secrets::SecretValue;
    use futures::poll;

    use super::*;
    use crate::ports::{Destination, Message};

    /// A delivery waiting at the held gate counts as waiting, and one
    /// canceled there, as a sync dropping a slow telling, counts no more.
    #[tokio::test]
    async fn a_canceled_delivery_waits_no_more() {
        let notifier = RecordingNotifier::new();
        let notification = Notification {
            destination: Destination {
                kind: ChannelKind::Webhook,
                url: SecretValue::new("https://hooks.example/demo".to_owned()),
                auth: None,
            },
            event: Event {
                kind: EventKind::HubForked,
                operation: None,
                plan: None,
                repository: None,
                at: Timestamp::UNIX_EPOCH,
                codes: Vec::new(),
                attempt: None,
                machine: None,
                holder: None,
                kit_view: None,
                fork: None,
            },
            message: Message::Default,
            locale: None,
        };
        let gate = notifier.gate();
        let held = gate.lock().await;
        let mut delivery = Box::pin(notifier.deliver(&notification));
        assert!(poll!(&mut delivery).is_pending());
        assert_eq!(notifier.waiting(), 1);
        drop(delivery);
        assert_eq!(notifier.waiting(), 0);
        drop(held);
        assert!(notifier.delivered().is_empty());
    }
}

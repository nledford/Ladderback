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
        self.waiting.fetch_add(1, Ordering::SeqCst);
        drop(self.gate.lock().await);
        self.waiting.fetch_sub(1, Ordering::SeqCst);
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

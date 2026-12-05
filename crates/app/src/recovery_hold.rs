//! The hub's recovery hold as it runs (technical design §7.3, I1; §16,
//! decision 185): read from `hub-recovery-hold` once, at the daemon's
//! start, then counted on the hub's monotonic clock, so a clock set back or
//! forward changes nothing and time asleep doesn't count, which only makes
//! the hold longer. The daemon writes the time run back at least every
//! [`COUNT_EVERY`] and when it stops, so a crash loses at most that much of
//! it, which again only makes the hold longer. A missing file is no hold.
//! A file that is there but can't be read, or isn't a hold, holds every
//! grant, says why in the log, and is left as it is: only a person can
//! mend it, and the hub reads it again only when it restarts. Nothing ends
//! the hold early (decision 185, Q10).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use domain::SignedDuration;
use domain::fleet::{KeyFile, RecoveryHold};

use crate::ports::{Clock, Identity, IdentityError};

/// How often the daemon writes the time the hold has run.
pub const COUNT_EVERY: SignedDuration = SignedDuration::from_hours(1);

/// How the hold stands now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldStanding {
    /// There is no hold, or it has run its time: the hub grants as usual.
    None,
    /// The hold runs, `left` still to go.
    Running { left: SignedDuration },
    /// The hold's file can't be read: it holds every grant until a person
    /// mends the file and restarts the hub.
    Unreadable,
}

/// The hold since the daemon's start.
pub struct CountedHold {
    identity: Arc<dyn Identity>,
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
    /// Taken by each write of the time run, so two never cross.
    writing: futures::lock::Mutex<()>,
}

#[derive(Clone, Copy, Debug)]
enum State {
    None,
    /// `hold` as last read or written, which has run on since the hub's
    /// monotonic time `since`.
    Counting {
        hold: RecoveryHold,
        since: SignedDuration,
    },
    Unreadable,
}

impl CountedHold {
    /// The hold `identity` keeps, read now, counted from now on `clock`.
    pub async fn read(identity: Arc<dyn Identity>, clock: Arc<dyn Clock>) -> Self {
        let state = match identity.recovery_hold().await {
            Ok(None) => State::None,
            Ok(Some(hold)) => State::Counting {
                hold,
                since: clock.monotonic(),
            },
            Err(error) => {
                log::warn!(
                    "{} can't be read ({}), so this hub grants no lease, moves no owner and runs no maintenance of its own until a person mends the file and restarts the hub",
                    KeyFile::HubRecoveryHold,
                    why(&error)
                );
                State::Unreadable
            }
        };
        Self {
            identity,
            clock,
            state: Mutex::new(state),
            writing: futures::lock::Mutex::new(()),
        }
    }

    /// How the hold stands now.
    pub fn standing(&self) -> HoldStanding {
        match *self.state() {
            State::None => HoldStanding::None,
            State::Unreadable => HoldStanding::Unreadable,
            State::Counting { hold, since } => {
                let now = hold.ran(self.clock.monotonic().saturating_sub(since));
                if now.has_ended() {
                    HoldStanding::None
                } else {
                    HoldStanding::Running { left: now.left() }
                }
            }
        }
    }

    /// Whether the hold holds every grant now.
    pub fn holds(&self) -> bool {
        self.standing() != HoldStanding::None
    }

    /// Writes the time the hold has run, as of now. Nothing is written when
    /// there is no hold, it can't be read, or the file already says it has
    /// run its time.
    pub async fn count(&self) -> Result<(), IdentityError> {
        let _writing = self.writing.lock().await;
        let State::Counting { hold, since } = *self.state() else {
            return Ok(());
        };
        if hold.has_ended() {
            return Ok(());
        }
        let ran = hold.ran(self.clock.monotonic().saturating_sub(since));
        self.identity.write_recovery_hold(&ran).await?;
        // Only the whole seconds written are taken off what still counts,
        // so the part of a second left over is counted at the next write.
        let counted = ran.held_for().saturating_sub(hold.held_for());
        *self.state() = State::Counting {
            hold: ran,
            since: since.saturating_add(counted),
        };
        Ok(())
    }

    /// Writes the time run every [`COUNT_EVERY`], while the hold runs, each
    /// failure said in the log; returns once there is nothing left to
    /// count, or once `stop` is done. A write under way when `stop` is
    /// done is finished first, so the daemon's count at its stop, made
    /// once this has returned, is the last one written.
    pub async fn keep_counting(&self, stop: impl Future<Output = ()>) {
        let mut stop = std::pin::pin!(stop);
        while matches!(*self.state(), State::Counting { hold, .. } if !hold.has_ended()) {
            let sleep = std::pin::pin!(self.clock.sleep(COUNT_EVERY));
            if let futures::future::Either::Right(((), _)) =
                futures::future::select(sleep, stop.as_mut()).await
            {
                return;
            }
            self.counted().await;
        }
    }

    /// [`count`](Self::count)s, saying a failure in the log: the time
    /// that wasn't written is counted at the next write, or, at a stop,
    /// not at all, which only makes the hold longer.
    pub async fn counted(&self) {
        if let Err(error) = self.count().await {
            log::warn!(
                "the time this hub's recovery hold has run couldn't be written to {} ({}); it is counted again at the next write, and a stop before then makes the hold longer",
                KeyFile::HubRecoveryHold,
                why(&error)
            );
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What the log says of `error`: never any of the file's text.
fn why(error: &IdentityError) -> String {
    match error {
        IdentityError::Damaged { .. } => "it isn't a recovery hold".to_owned(),
        IdentityError::Exposed { mode, .. } => {
            format!("other users can read or change it, mode {mode:o}")
        }
        IdentityError::Unavailable { detail, .. } => detail.clone(),
        IdentityError::AttemptInFlight | IdentityError::CounterExhausted => format!("{error:?}"),
    }
}

#[cfg(test)]
#[cfg(feature = "fakes")]
mod tests;

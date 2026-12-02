//! What the hub's dashboard and a machine's page tell a screen reader of
//! their machines' changes (#1729, #1881).

use api::HubMachineDto;

use super::Attention;
use crate::announcer::Politeness;
use crate::wording::Words;

/// What a change of one machine is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum What {
    BackupFailed { plan: String },
    NeedsAttention(Attention),
    BackedUp { plan: String, warnings: bool },
    Offline,
    Online,
}

/// One change of one machine, as its hostname names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Change {
    pub(crate) machine: String,
    pub(crate) hostname: String,
    pub(crate) what: What,
}

/// What one announcement says: its region, and its sentences in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Told {
    pub(crate) politeness: Politeness,
    pub(crate) sentences: Vec<Words>,
}

/// The machines as the page last told them.
#[derive(Debug, Default)]
pub(crate) struct News;

impl News {
    pub(crate) fn heard(
        &mut self,
        _machines: &[HubMachineDto],
        _only: Option<&str>,
        _paused: bool,
        _now: i64,
    ) -> Option<i64> {
        todo!()
    }

    pub(crate) fn flush(&mut self, _now: i64, _paused: bool) -> Vec<Change> {
        todo!()
    }

    pub(crate) fn resume(
        &mut self,
        _machines: &[HubMachineDto],
        _only: Option<&str>,
        _now: i64,
    ) -> Vec<Change> {
        todo!()
    }
}

pub(crate) fn told(
    _changes: &[Change],
    _resumed: bool,
    _shown: impl Fn(&str) -> String,
) -> Option<Told> {
    todo!()
}

#[cfg(test)]
mod tests;

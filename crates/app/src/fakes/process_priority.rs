use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

use domain::planning::Lowering;

use crate::ports::{LoweredStart, PriorityPart, PriorityRefusal, ProcessPriority, RefusalReason};

/// The platform whose parts a [`FakeProcessPriority`] names, as the real
/// adapter asks for them there: a value, not the platform the tests run on,
/// so every platform's parts are tested on each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FakePlatform {
    /// `renice`, and `ionice` for the disk.
    #[default]
    Linux,
    /// `renice`, and the background policy for an idle disk; no
    /// best-effort level.
    MacOs,
}

/// A process priority port that records what it was asked, refuses for the
/// processes it was told are gone, and refuses everything once told to, as
/// a container that allows no change of priority does. Its default lowers
/// every live process it is asked to, and names Linux's parts. A start it
/// is asked for has nothing before the command: what a real start does is
/// the system's, which a fake can't do.
#[derive(Default)]
pub struct FakeProcessPriority {
    asked: Mutex<Vec<(u32, Lowering)>>,
    gone: Mutex<BTreeSet<u32>>,
    refuses: bool,
    platform: FakePlatform,
}

impl FakeProcessPriority {
    /// A port the system refuses every part to.
    pub fn refusing() -> Self {
        Self {
            refuses: true,
            ..Self::default()
        }
    }

    /// This port, naming the parts `platform` asks for.
    #[must_use]
    pub fn on(self, platform: FakePlatform) -> Self {
        Self { platform, ..self }
    }

    /// From now on, `pid` is a process that is gone.
    pub fn gone(&self, pid: u32) {
        self.gone
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(pid);
    }

    /// Every call so far: the process and the lowering, in order.
    pub fn asked(&self) -> Vec<(u32, Lowering)> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The parts `lowering` asks the system for, as the real adapter asks
    /// them on this port's platform.
    fn parts(&self, lowering: Lowering) -> Vec<PriorityPart> {
        PriorityPart::asked(lowering, self.platform == FakePlatform::MacOs)
    }

    /// A refusal of each part `lowering` asks for, for `reason`, saying
    /// `detail`.
    fn refused(
        &self,
        lowering: Lowering,
        reason: RefusalReason,
        detail: &str,
    ) -> Vec<PriorityRefusal> {
        self.parts(lowering)
            .into_iter()
            .map(|part| PriorityRefusal {
                part,
                reason,
                detail: detail.to_owned(),
            })
            .collect()
    }
}

impl ProcessPriority for FakeProcessPriority {
    fn lower(&self, pid: u32, lowering: Lowering) -> Vec<PriorityRefusal> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((pid, lowering));
        let gone = self
            .gone
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&pid);
        if !(self.refuses || gone) {
            return Vec::new();
        }
        self.refused(
            lowering,
            RefusalReason::Refused,
            if gone {
                "No such process"
            } else {
                "Operation not permitted"
            },
        )
    }

    fn start_lowered(&self, lowering: Lowering) -> LoweredStart {
        LoweredStart {
            prefix: Vec::new(),
            refused: if self.refuses {
                self.refused(
                    lowering,
                    RefusalReason::ToolMissing,
                    "the tool isn't installed",
                )
            } else {
                Vec::new()
            },
        }
    }
}

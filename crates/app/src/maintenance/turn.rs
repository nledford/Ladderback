use super::*;
use crate::ports::ScheduleStore;

impl RunMaintenance {
    /// Takes the repository's slot of a run whose turn came at once, as
    /// [`Self::start`] does, holding its place in the queue until `execute`
    /// ends; a refusal gives the place up at once.
    pub async fn start_turn(&self, turn: TurnNow) -> Result<PreparedMaintenance, MaintenanceError> {
        let TurnNow { assessment, place } = turn;
        let operation = self.queued(&assessment);
        Ok(self
            .take_slot(assessment, operation, Some(place), None)
            .await?)
    }

    /// Waits for the turn of a run that waits for it, or for `cancel`, and
    /// runs it once it comes. A cancel first ends it as canceled, having run
    /// nothing. A turn that finds the run can no longer go ahead, as a start
    /// then would have been refused, ends it as failed with why
    /// ([`FailureReason::TurnRefused`]), having run nothing. Either end is
    /// recorded and announced, and the place is given up at once.
    pub async fn run_waiting(
        &self,
        waiting: WaitingMaintenance,
        cancel: impl Future<Output = ()> + Send,
    ) -> Finished {
        let WaitingMaintenance {
            assessment,
            operation,
            mut place,
        } = waiting;
        let operation = *operation;
        let mut cancel = pin!(cancel.fuse());
        let turn = {
            let mut turn = pin!(place.turn().fuse());
            select_biased! {
                () = cancel.as_mut() => false,
                () = turn => true,
            }
        };
        if !turn {
            return self.canceled_waiting(operation, place).await;
        }
        self.run_turn(assessment, operation, place, None, cancel)
            .await
    }

    /// Ends `operation`, which waited in `place` and was canceled before
    /// its turn, having run nothing, and gives the place up.
    pub(super) async fn canceled_waiting(
        &self,
        mut operation: Operation,
        place: Place,
    ) -> Finished {
        drop(place);
        let _ = operation.cancel(self.clock.now());
        self.ended(operation).await
    }

    /// Runs `operation`, whose turn came in `place`, as
    /// [`Self::run_waiting`] does once it comes. `judgments` keeps what a
    /// scheduled prune finds of restic at its turn; none for a person's run.
    pub(super) async fn run_turn(
        &self,
        assessment: MaintenanceAssessment,
        mut operation: Operation,
        place: Place,
        judgments: Option<&dyn ScheduleStore>,
        cancel: impl Future<Output = ()> + Send,
    ) -> Finished {
        let alias = assessment.alias.clone();
        match self
            .take_slot(assessment, operation.clone(), Some(place), judgments)
            .await
        {
            Ok(prepared) => self.execute(prepared, cancel).await,
            Err(refused) => match refused.failure(&alias) {
                Ok(reason) => {
                    let _ = operation.fail(reason, self.clock.now());
                    self.ended(operation).await
                }
                Err(error) => Finished {
                    operation,
                    result: None,
                    recording_errors: vec![error],
                    stats_failed: None,
                },
            },
        }
    }

    /// Records `operation` as it ended before it ran, announces its end, and
    /// says so.
    pub(super) async fn ended(&self, operation: Operation) -> Finished {
        let mut recording_errors = Vec::new();
        self.record(&operation, &None, &mut recording_errors).await;
        announce_end(self.events.as_deref(), &operation).await;
        Finished {
            operation,
            result: None,
            recording_errors,
            stats_failed: None,
        }
    }
}

/// A forget preview's read of a repository takes its turn from the turns
/// every listing of the daemon shares (#967, #710), as a listing does.
#[cfg(test)]
#[cfg(feature = "fakes")]
mod turn_tests;

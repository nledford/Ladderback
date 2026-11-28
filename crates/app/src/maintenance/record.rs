use super::*;

impl RunMaintenance {
    /// Writes the operation as it stands. A refused write is noted for the
    /// caller and nothing more.
    pub(super) async fn record(
        &self,
        operation: &Operation,
        result: &Option<EngineResult>,
        recording_errors: &mut Vec<StoreError>,
    ) {
        let saved = save_within_bound(&*self.clock, &*self.store, operation, result.as_ref()).await;
        if let Err(error) = saved {
            recording_errors.push(error);
        }
    }
}

#[cfg(test)]
#[cfg(feature = "fakes")]
mod record_tests;

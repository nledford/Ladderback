//! The backups parked waiting for their keyring to be unlocked, one per
//! plan (decision 75, point 4; decision 135; #1398).

/// The backups parked for their keyring, by plan.
#[derive(Default)]
pub(super) struct ParkedRuns;

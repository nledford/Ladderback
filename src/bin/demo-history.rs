//! Seeds the demo daemon's operation log from the real repository history.

use std::path::Path;

use app::ports::OperationStore;
use domain::execution::{Operation, OperationKind, Target, Trigger};
use domain::{OperationId, PlanId, Timestamp};
use store::SqliteStore;
use uuid::Uuid;

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let database = args.next().ok_or_else(|| usage().to_owned())?;
    let plans = args.next().ok_or_else(|| usage().to_owned())?;
    if args.next().is_some() {
        return Err(usage().to_owned());
    }
    let runtime = tokio::runtime::Runtime::new().map_err(|error| error.to_string())?;
    runtime.block_on(seed(Path::new(&database), Path::new(&plans)))
}

fn usage() -> &'static str {
    "usage: demo-history <database> <plans.tsv>"
}

async fn seed(database: &Path, plans: &Path) -> Result<(), String> {
    let store = SqliteStore::open(database)
        .await
        .map_err(|error| format!("open {database:?}: {error}"))?;
    let result = seed_plans(
        &store,
        &std::fs::read_to_string(plans).map_err(|error| error.to_string())?,
    )
    .await;
    store.close().await;
    result
}

async fn seed_plans(store: &SqliteStore, text: &str) -> Result<(), String> {
    for line in text.lines().filter(|line| !line.is_empty()) {
        let mut fields = line.split('\t');
        let plan = fields
            .next()
            .ok_or_else(|| format!("bad history line: {line:?}"))?;
        let _folder = fields
            .next()
            .ok_or_else(|| format!("bad history line: {line:?}"))?;
        let at = fields
            .next()
            .ok_or_else(|| format!("bad history line: {line:?}"))?;
        if fields.next().is_some() {
            return Err(format!("bad history line: {line:?}"));
        }
        let plan = PlanId::parse(plan).map_err(|error| format!("plan {plan:?}: {error}"))?;
        let at: Timestamp = serde_json::from_str(&format!("{at:?}"))
            .map_err(|error| format!("snapshot time {at:?}: {error}"))?;
        if store
            .ever_succeeded(&plan)
            .await
            .map_err(|error| error.to_string())?
        {
            continue;
        }
        let mut operation = Operation::queue(
            OperationId::from_uuid(Uuid::now_v7()),
            OperationKind::Backup,
            Trigger::Manual,
            Target {
                plan: Some(plan),
                repository: None,
            },
            at,
        );
        operation.start(at).map_err(|error| error.to_string())?;
        operation.succeed(at).map_err(|error| error.to_string())?;
        store
            .save(&operation, None)
            .await
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn seeding_history_makes_each_plan_succeed_once() {
        let folder = tempfile::tempdir().expect("the test folder");
        let store = SqliteStore::open(&folder.path().join("ladderback.db"))
            .await
            .expect("the store opens");
        seed_plans(
            &store,
            "demo-home\t/sources/demo-home\t2026-10-28T00:00:00Z\n",
        )
        .await
        .expect("the history seeds");
        assert!(
            store
                .ever_succeeded(&PlanId::parse("demo-home").expect("the plan"))
                .await
                .expect("the success reads")
        );
        store.close().await;
    }
}

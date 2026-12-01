//! The plan routes' side of the wiring (technical design §4.2, decision 96):
//! a plan's table from the Plans page, read by the config adapter as the
//! file is read when it loads, then created, changed or deleted by the use
//! case of `app`, and each refusal said as the routes answer it: at the
//! plan's setting, never with a value.

use std::sync::Arc;
use std::time::Duration;

use api::{ErrorCode, PlanProblem};
use app::data_folder::walks_data_folder;
use app::plans::{EditError, EditPlans};
use app::ports::{ConfigError, ConfigStore, NormalizeSources, Problem, SourcesError};
use async_trait::async_trait;
use domain::PlanId;
use domain::execution::data_folder::DataFolder;
use domain::planning::{ChangeRefused, Plan, Source, Violation};
use http_adapter::{Plans, PlansError};

use app::ports::config_unusable;

/// The plans of the configuration `config`, edited by `edits`, each read
/// with whether its sources, as `sources` resolves them, hold the data
/// folder `data_folder`. The whole walk of a plan's sources is given up
/// after `walk_limit`, so a disk that stopped answering delays a read once,
/// however many sources the plan has.
pub(super) struct PlanService {
    config: Arc<dyn ConfigStore>,
    edits: EditPlans,
    data_folder: DataFolder,
    sources: Arc<dyn NormalizeSources>,
    walk_limit: Duration,
}

impl PlanService {
    pub(super) fn new(
        config: Arc<dyn ConfigStore>,
        edits: EditPlans,
        data_folder: DataFolder,
        sources: Arc<dyn NormalizeSources>,
        walk_limit: Duration,
    ) -> Self {
        Self {
            config,
            edits,
            data_folder,
            sources,
            walk_limit,
        }
    }
}

/// `sources`, its walk of a plan's sources given up as a whole after
/// `limit`, each source then as written, as the walk takes one it can't
/// resolve.
struct WalkWithin<'a>(&'a dyn NormalizeSources, Duration);

#[async_trait]
impl NormalizeSources for WalkWithin<'_> {
    async fn normalized(&self, sources: &[Source]) -> Result<Vec<Source>, SourcesError> {
        self.0.normalized(sources).await
    }

    async fn walked(&self, sources: &[Source]) -> Vec<Source> {
        tokio::time::timeout(self.1, self.0.walked(sources))
            .await
            .unwrap_or_else(|_| sources.to_vec())
    }
}

#[async_trait]
impl Plans for PlanService {
    async fn plan(&self, id: String) -> Result<api::PlanReadDto, PlansError> {
        let wanted = named(&id)?;
        let config = self.config.load().await.map_err(unusable)?;
        let plan = config
            .plans()
            .iter()
            .find(|plan| plan.id == wanted)
            .ok_or(PlansError::Unknown { plan: id })?;
        Ok(api::PlanReadDto {
            plan: shown(plan)?,
            // Judged by the rule the backup's fresh copy follows, for the
            // plan as the file holds it now (#1770).
            walks_data_folder: walks_data_folder(
                &self.data_folder,
                &WalkWithin(self.sources.as_ref(), self.walk_limit),
                &plan.sources,
            )
            .await,
        })
    }

    async fn create(&self, plan: api::PlanDto) -> Result<api::PlanDto, PlansError> {
        let plan = read(&plan)?;
        self.edits.create(plan.clone()).await.map_err(refused)?;
        shown(&plan)
    }

    async fn change(&self, id: String, plan: api::PlanDto) -> Result<api::PlanDto, PlansError> {
        named(&id)?;
        let mut table = plan.0;
        match table.get("id") {
            None => {
                table.insert("id".to_owned(), serde_json::Value::String(id));
            }
            Some(serde_json::Value::String(given)) if *given != id => {
                return Err(PlansError::Invalid {
                    field: "id".to_owned(),
                    problem: PlanProblem::Invalid,
                });
            }
            // The path's ID, or a value that isn't text, which the reader
            // refuses at `id`.
            Some(_) => {}
        }
        let plan = read(&api::PlanDto(table))?;
        self.edits.change(plan.clone()).await.map_err(refused)?;
        shown(&plan)
    }

    async fn delete(&self, id: String) -> Result<(), PlansError> {
        let plan = named(&id)?;
        self.edits.delete(&plan).await.map_err(refused)
    }
}

/// The plan the path names: a name that is no plan ID names no plan.
fn named(id: &str) -> Result<PlanId, PlansError> {
    PlanId::parse(id).map_err(|_| PlansError::Unknown {
        plan: id.to_owned(),
    })
}

/// The plan `table` holds, read as the loader reads one of the file's.
pub(super) fn read(table: &api::PlanDto) -> Result<Plan, PlansError> {
    config_adapter::read_plan(&table.0).map_err(|error| match error {
        ConfigError::Invalid {
            key: Some(field),
            problem,
            ..
        } => match problem {
            Problem::Violation(violation) => violated(violation),
            problem => PlansError::Invalid {
                field,
                problem: problem_of(&problem),
            },
        },
        // A table the file's format can't hold, as one with a null in it.
        ConfigError::Invalid { key: None, .. } => PlansError::InvalidBody,
        error => unusable(error),
    })
}

/// `plan` as the Plans page shows it: its table as the file writes it.
fn shown(plan: &Plan) -> Result<api::PlanDto, PlansError> {
    config_adapter::plan_as(plan).map_err(unusable)
}

/// What is wrong with a plan's setting, as the refusal names it.
pub(super) fn problem_of(problem: &Problem) -> PlanProblem {
    match problem {
        Problem::MissingKey => PlanProblem::Missing,
        Problem::UnknownKey => PlanProblem::UnknownKey,
        Problem::WrongType => PlanProblem::WrongType,
        _ => PlanProblem::Invalid,
    }
}

/// A change the configuration refused.
fn refused(error: EditError) -> PlansError {
    match error {
        EditError::Refused(ChangeRefused::UnknownPlan(plan)) => PlansError::Unknown {
            plan: plan.as_str().to_owned(),
        },
        EditError::Refused(ChangeRefused::Violation(violation)) => violated(violation),
        EditError::Config(error) => unusable(*error),
    }
}

/// A rule of the whole configuration the change would break, at the plan's
/// setting that breaks it.
pub(super) fn violated(violation: Violation) -> PlansError {
    let at = |field: &str, problem| PlansError::Invalid {
        field: field.to_owned(),
        problem,
    };
    match violation {
        Violation::DuplicatePlan { .. } => at("id", PlanProblem::Taken),
        Violation::UnknownRepository { .. } => at("repository", PlanProblem::UnknownRepository),
        Violation::NoSources { .. } => at("sources", PlanProblem::NoSources),
        Violation::UnknownRulePlan { rule, plan } => PlansError::InUse {
            plan: plan.as_str().to_owned(),
            rule: rule.as_str().to_owned(),
        },
        // No change of a plan reaches the repositories or the channels: the
        // configuration as it is breaks these, and wouldn't load.
        violation @ (Violation::SameRepository { .. } | Violation::UnknownChannel { .. }) => {
            unusable(ConfigError::Invalid {
                file: "config.toml".to_owned(),
                key: None,
                at: None,
                detail: violation.to_string(),
                problem: Problem::Violation(violation),
            })
        }
    }
}

/// A configuration that couldn't be read or written, as every route that
/// reads the file says it (#347).
fn unusable(error: ConfigError) -> PlansError {
    config_unusable(error, |code: ErrorCode, args, detail| {
        PlansError::Unavailable { code, args, detail }
    })
}

#[cfg(test)]
mod tests {
    use app::repositories::ConfigWrites;
    use app::schedule::config_changes;
    use config_adapter::FileConfigStore;
    use platform::SystemClock;
    use serde_json::{Value, json};

    use super::super::startup::WithinLimit;
    use super::*;

    const CONFIG: &str = r#"schema = 1

[repositories.demo]
repository = "/srv/demo-repo"
password-env = "DEMO_PASSWORD"

[[plans]]
id = "home"
repository = "demo"
sources = ["/home/demo"]

[notifications.channels.desk]
kind = "ntfy"
url-env = "DEMO_NTFY_URL"

[notifications.rules.failures]
events = ["backup.failed"]
channel = "desk"
plans = ["home"]
"#;

    /// The service over a file holding `CONFIG`, and the file.
    fn service() -> (PlanService, tempfile::TempDir, std::path::PathBuf) {
        service_over(
            CONFIG,
            Arc::new(app::fakes::FakeSources),
            Duration::from_secs(1),
        )
    }

    /// The service over a file holding `text`, its plans' sources resolved
    /// by `sources` and each walk of them given up after `walk_limit`.
    fn service_over(
        text: &str,
        sources: Arc<dyn NormalizeSources>,
        walk_limit: Duration,
    ) -> (PlanService, tempfile::TempDir, std::path::PathBuf) {
        let scratch = tempfile::tempdir().expect("a scratch dir");
        let file = scratch.path().join("config.toml");
        std::fs::write(&file, text).expect("the config file");
        let config: Arc<dyn ConfigStore> =
            Arc::new(FileConfigStore::new(file.clone(), Arc::new(SystemClock)));
        let edits = EditPlans::new(
            Arc::clone(&config),
            Arc::new(ConfigWrites::default()),
            config_changes().0,
        );
        let service = PlanService::new(
            config,
            edits,
            DataFolder::new("/home/demo/.ladderback".into(), None),
            sources,
            walk_limit,
        );
        (service, scratch, file)
    }

    /// A disk that never answers, as a mount whose server is down.
    struct Stalled;

    #[async_trait]
    impl NormalizeSources for Stalled {
        async fn normalized(&self, _: &[Source]) -> Result<Vec<Source>, SourcesError> {
            std::future::pending().await
        }
    }

    /// A plan of three sources on a disk that stopped answering, each look
    /// given up after the limit, delays its read by the limit once, not
    /// three times, and is judged by its sources as written (#1770).
    #[tokio::test(start_paused = true)]
    async fn a_plan_on_a_disk_that_stopped_answering_is_read_within_one_limit() {
        let limit = Duration::from_secs(1);
        let text = CONFIG.replace(
            r#"sources = ["/home/demo"]"#,
            r#"sources = ["/srv/a", "/srv/b", "/home/demo"]"#,
        );
        let (plans, _scratch, _file) =
            service_over(&text, Arc::new(WithinLimit(Stalled, limit)), limit);
        let started = tokio::time::Instant::now();
        let read = plans.plan("home".to_owned()).await.expect("the plan");
        assert_eq!(started.elapsed(), limit);
        assert!(read.walks_data_folder, "/home/demo, as written, holds it");
    }

    fn table(value: Value) -> api::PlanDto {
        let Value::Object(table) = value else {
            panic!("a JSON object")
        };
        api::PlanDto(table)
    }

    fn invalid(field: &str, problem: PlanProblem) -> PlansError {
        PlansError::Invalid {
            field: field.to_owned(),
            problem,
        }
    }

    #[tokio::test]
    async fn a_plan_created_is_answered_as_the_file_writes_it() {
        let (plans, _scratch, file) = service();
        let sent = json!({"id": "photos", "repository": "demo", "sources": ["/home/demo/Pictures"], "schedule": {"cron": "0 3 * * *"}});
        let saved = plans.create(table(sent.clone())).await.expect("created");
        assert_eq!(Value::Object(saved.0), sent);
        let written = std::fs::read_to_string(file).expect("the file");
        assert!(written.contains("id = \"photos\""), "{written}");
    }

    #[tokio::test]
    async fn a_plan_is_refused_at_its_setting_as_the_loader_refuses_it() {
        let (plans, _scratch, file) = service();
        let base = json!({"id": "photos", "repository": "demo", "sources": ["/p"]});
        let with = |key: &str, value: Value| {
            let mut sent = base.clone();
            sent[key] = value;
            table(sent)
        };
        for (sent, expected) in [
            (
                with("schedule", json!({"cron": "61 * * * *"})),
                invalid("schedule.cron", PlanProblem::Invalid),
            ),
            (
                with("color", json!("red")),
                invalid("color", PlanProblem::UnknownKey),
            ),
            (
                with("sources", json!("/p")),
                invalid("sources", PlanProblem::WrongType),
            ),
            (
                table(json!({"id": "photos", "sources": ["/p"]})),
                invalid("repository", PlanProblem::Missing),
            ),
            (with("id", json!("home")), invalid("id", PlanProblem::Taken)),
            (
                with("repository", json!("nas")),
                invalid("repository", PlanProblem::UnknownRepository),
            ),
            (
                with("sources", json!([])),
                invalid("sources", PlanProblem::NoSources),
            ),
            (with("label", Value::Null), PlansError::InvalidBody),
        ] {
            assert_eq!(plans.create(sent).await, Err(expected));
        }
        assert_eq!(std::fs::read_to_string(file).expect("the file"), CONFIG);
    }

    #[tokio::test]
    async fn a_change_takes_the_paths_id_and_refuses_another() {
        let (plans, _scratch, _file) = service();
        let sent = json!({"repository": "demo", "sources": ["/home/demo/Documents"]});
        let saved = plans
            .change("home".to_owned(), table(sent))
            .await
            .expect("changed");
        assert_eq!(saved.0["id"], "home");
        assert_eq!(saved.0["sources"], json!(["/home/demo/Documents"]));
        let renamed = json!({"id": "away", "repository": "demo", "sources": ["/p"]});
        assert_eq!(
            plans.change("home".to_owned(), table(renamed)).await,
            Err(invalid("id", PlanProblem::Invalid))
        );
    }

    #[tokio::test]
    async fn a_plan_the_configuration_does_not_hold_is_unknown() {
        let (plans, _scratch, _file) = service();
        let sent = || table(json!({"repository": "demo", "sources": ["/p"]}));
        for id in ["gone", "Not An ID"] {
            let unknown = PlansError::Unknown {
                plan: id.to_owned(),
            };
            assert_eq!(plans.plan(id.to_owned()).await, Err(unknown.clone()));
            assert_eq!(
                plans.change(id.to_owned(), sent()).await,
                Err(unknown.clone())
            );
            assert_eq!(plans.delete(id.to_owned()).await, Err(unknown));
        }
    }

    #[tokio::test]
    async fn a_plan_a_rule_names_is_not_deleted() {
        let (plans, _scratch, file) = service();
        assert_eq!(
            plans.delete("home".to_owned()).await,
            Err(PlansError::InUse {
                plan: "home".to_owned(),
                rule: "failures".to_owned(),
            })
        );
        assert_eq!(std::fs::read_to_string(file).expect("the file"), CONFIG);
    }

    #[tokio::test]
    async fn a_plan_is_read_as_the_file_writes_it() {
        let (plans, _scratch, _file) = service();
        let shown = plans.plan("home".to_owned()).await.expect("the plan");
        assert_eq!(
            Value::Object(shown.plan.0),
            json!({"id": "home", "repository": "demo", "sources": ["/home/demo"]})
        );
    }

    /// The plan is judged as the file holds it when it is read, so a plan
    /// changed to back up other folders no longer says it walks the data
    /// folder (#1770).
    #[tokio::test]
    async fn a_plan_says_whether_it_walks_the_data_folder_as_it_is_now() {
        let (plans, _scratch, _file) = service();
        let read = plans.plan("home".to_owned()).await.expect("the plan");
        assert!(read.walks_data_folder, "/home/demo holds the data folder");

        let changed = table(json!({"repository": "demo", "sources": ["/srv/photos"]}));
        plans
            .change("home".to_owned(), changed)
            .await
            .expect("the change");
        let read = plans.plan("home".to_owned()).await.expect("the plan");
        assert!(!read.walks_data_folder, "/srv/photos doesn't");
    }
}

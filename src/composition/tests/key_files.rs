//! The secret key files in the data folder stay out of every backup that
//! walks it: by glob, or, when no glob can name the folder, by refusing the
//! backup that would take them (§16, decision 120, "A copied data folder").

use std::path::Path;

use domain::planning::Source;

use super::captured_log::{self, capture};
use super::support::runner_at_a_gate;
use super::*;
use crate::composition::key_files::left_out_of;

/// The data folder is named by the globs of its path as given and as it
/// resolves, once when the two are one; when a form isn't UTF-8 no glob
/// can name it, and each form is kept to refuse a backup by.
#[cfg(unix)]
#[test]
fn a_data_folder_is_named_by_globs_unless_a_form_of_its_path_isnt_utf8() {
    use std::os::unix::ffi::OsStrExt;
    let given = Path::new("/var/demo/ladderback");
    let canonical = Path::new("/private/var/demo/ladderback");
    let one = domain::fleet::left_out_globs("/var/demo/ladderback");
    let mut both = one.clone();
    both.extend(domain::fleet::left_out_globs(
        "/private/var/demo/ladderback",
    ));
    assert_eq!(
        KeyFilesLeftOut::over(given, Some(canonical)),
        KeyFilesLeftOut::Globs(both)
    );
    assert_eq!(
        KeyFilesLeftOut::over(given, Some(given)),
        KeyFilesLeftOut::Globs(one.clone())
    );
    assert_eq!(
        KeyFilesLeftOut::over(given, None),
        KeyFilesLeftOut::Globs(one)
    );

    let unnamed = Path::new(std::ffi::OsStr::from_bytes(b"/srv/\xff/ladderback"));
    assert_eq!(
        KeyFilesLeftOut::over(unnamed, None),
        KeyFilesLeftOut::Unnamed(vec![unnamed.to_owned()])
    );
    assert_eq!(
        KeyFilesLeftOut::over(given, Some(unnamed)),
        KeyFilesLeftOut::Unnamed(vec![given.to_owned(), unnamed.to_owned()])
    );
    assert_eq!(
        KeyFilesLeftOut::over(unnamed, Some(canonical)),
        KeyFilesLeftOut::Unnamed(vec![unnamed.to_owned(), canonical.to_owned()])
    );
}

/// When no glob can name the data folder, a backup whose sources hold it
/// is refused while it holds a secret key file, or a name staged beside
/// one, and a scheduled one says so in the log by its code. With only a
/// public key file there, or with sources that don't hold the folder, the
/// backup is built as before, with no glob of the key files'.
#[tokio::test]
async fn a_backup_that_would_take_key_files_no_glob_can_name_is_refused() {
    capture();
    let (mut runner, _entered, _open_gate, scratch) = runner_at_a_gate().await;
    let data = scratch.path().join("source").join("ladderback");
    std::fs::create_dir_all(&data).expect("the data folder");
    std::fs::write(data.join("hub-recovery-key"), "public").expect("a public key file");
    runner.left_out =
        KeyFilesLeftOut::Unnamed(vec![scratch.path().join("elsewhere"), data.clone()]);
    let config = runner.config.load().await.expect("the configuration");
    let home = domain::PlanId::parse("home").expect("a plan ID");
    let iglobs = |built: Result<BuiltBackup, Unbuilt>| match built {
        Ok(BuiltBackup {
            job: Job::Backup(job),
            ..
        }) => job.filter.iglobs,
        Ok(_) => panic!("not a backup"),
        Err(error) => panic!("refused: {:?}", error.into_start_error()),
    };

    let built = runner
        .backup_of(&config, &home, &Trigger::Manual, None)
        .await;
    assert_eq!(iglobs(built), Vec::<String>::new(), "no secret key file");

    std::fs::write(data.join("hub-tls-key.0123.tmp"), "staged").expect("a staged key file");
    let refused = runner
        .backup_of(&config, &home, &Trigger::Manual, None)
        .await;
    assert!(
        matches!(
            refused,
            Err(Unbuilt::Refused(StartError::KeyFilesNotLeftOut))
        ),
        "a staged key file is refused"
    );
    let place = runner
        .queue
        .push(&home, domain::planning::Concurrency::default());
    PlanRuns::start(&runner, &home, Trigger::Schedule, place, None).await;
    let said = captured_log::lines();
    assert!(
        said.iter().any(|(level, line)| *level == log::Level::Warn
            && line.contains("the scheduled run of plan home didn't start")
            && line.contains("(key-files-not-left-out)")),
        "{said:?}"
    );

    // A data folder the plan's sources don't hold is no backup's to refuse.
    let outside = scratch.path().join("data");
    std::fs::write(outside.join("hub-key"), "secret").expect("a key file");
    runner.left_out = KeyFilesLeftOut::Unnamed(vec![outside]);
    let built = runner
        .backup_of(&config, &home, &Trigger::Manual, None)
        .await;
    assert_eq!(iglobs(built), Vec::<String>::new(), "a folder elsewhere");
}

/// The one list a backup and its dry run leave out, so the dry run
/// predicts the backup: the key files' globs, then the live database's
/// (decision 192), or the refusal, when the sources hold a data folder no
/// glob can name while that folder holds a secret key file. Sources that
/// don't hold it leave out the live database all the same.
#[test]
fn a_backup_and_its_dry_run_leave_out_the_key_files_then_the_live_database() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let data = scratch.path().join("ladderback");
    std::fs::create_dir_all(&data).expect("the data folder");
    std::fs::write(data.join("hub-key"), "canary").expect("a key file");
    let source = |path: &Path| Source::parse(path.to_str().expect("UTF-8")).expect("a source");
    let holding = [source(scratch.path())];
    let elsewhere = [source(&scratch.path().join("elsewhere"))];
    let database =
        domain::execution::data_folder::DataFolder::new(data.clone(), None).live_database_globs();

    let globs = domain::fleet::left_out_globs("/var/demo/ladderback");
    let named = KeyFilesLeftOut::Globs(globs.clone());
    let both: Vec<String> = globs.into_iter().chain(database.clone()).collect();
    assert_eq!(left_out_of(&named, &database, &holding).ok(), Some(both));

    let unnamed = KeyFilesLeftOut::Unnamed(vec![data]);
    assert!(
        matches!(
            left_out_of(&unnamed, &database, &holding),
            Err(StartError::KeyFilesNotLeftOut)
        ),
        "refused"
    );
    assert_eq!(
        left_out_of(&unnamed, &database, &elsewhere).ok(),
        Some(database),
        "not the backup's to refuse"
    );
}

/// A backup and its dry run both get the one list ([`left_out_of`]), with
/// the live database's globs of the runner's data folder, and both are
/// refused where the key files can't be left out.
#[tokio::test]
async fn a_backup_and_its_dry_run_leave_out_the_live_database() {
    let (mut runner, _entered, _open_gate, scratch) = runner_at_a_gate().await;
    let data = scratch.path().join("source").join("ladderback");
    let folder = domain::execution::data_folder::DataFolder::new(data.clone(), None);
    let database = folder.live_database_globs();
    let keys = domain::fleet::left_out_globs("/var/demo/ladderback");
    runner.left_out = KeyFilesLeftOut::Globs(keys.clone());
    runner.database_copy = Some(Arc::new(app::data_folder::CopyBeforeBackup {
        folder,
        copies: Arc::new(app::fakes::InMemoryDailyCopy::new(Arc::new(SystemClock))),
        sources: Arc::new(app::fakes::FakeSources),
        reports: Arc::new(|_| {}),
    }));
    let expected: Vec<String> = keys.into_iter().chain(database).collect();
    let config = runner.config.load().await.expect("the configuration");
    let home = domain::PlanId::parse("home").expect("a plan ID");

    let built = runner
        .backup_of(&config, &home, &Trigger::Manual, None)
        .await;
    let left_out = match built {
        Ok(BuiltBackup {
            job: Job::Backup(job),
            ..
        }) => job.left_out,
        Ok(_) => panic!("not a backup"),
        Err(error) => panic!("refused: {:?}", error.into_start_error()),
    };
    assert_eq!(left_out, expected, "the backup");

    let plan = config.plan(&home).expect("the plan");
    assert_eq!(
        runner.dry_runs_left_out()(&plan.sources),
        Some(expected),
        "its dry run"
    );

    // A data folder no glob can name, holding a secret key file.
    std::fs::create_dir_all(&data).expect("the data folder");
    std::fs::write(data.join("hub-key"), "canary").expect("a key file");
    runner.left_out = KeyFilesLeftOut::Unnamed(vec![data]);
    let refused = runner
        .backup_of(&config, &home, &Trigger::Manual, None)
        .await;
    assert!(
        matches!(
            refused,
            Err(Unbuilt::Refused(StartError::KeyFilesNotLeftOut))
        ),
        "the backup is refused"
    );
    assert_eq!(
        runner.dry_runs_left_out()(&plan.sources),
        None,
        "and so is its dry run"
    );
}

/// The note the form of a plan over the data folder shows names each file
/// its backups leave out by name: every key file the globs name, the live
/// database with each file SQLite writes beside it, and the copy's work
/// file; a glob that ends in `*` is named by the start of the names it
/// leaves out. It names no key file a backup keeps (#1770).
#[test]
fn the_plan_s_note_names_every_file_its_backups_leave_out_and_no_other() {
    let note = l10n::Localizer::new(&[]).message(l10n::MessageId::new("ui-plan-leaves-out"), &[]);
    assert_eq!(note.problems(), [] as [String; 0], "the note renders");
    let named: Vec<String> = domain::fleet::left_out_globs("/")
        .into_iter()
        .chain(
            domain::execution::data_folder::DataFolder::new("/".into(), None).live_database_globs(),
        )
        .map(|glob| {
            let name = glob.strip_prefix("!/").expect("a glob under the folder");
            name.strip_suffix('*').unwrap_or(name).to_owned()
        })
        .collect();
    assert_eq!(
        named.len(),
        10,
        "five key files, four of the database and the copy's work file"
    );
    for name in named {
        assert!(
            note.text().contains(&format!(" {name},"))
                || note.text().contains(&format!(" {name} ")),
            "the note names {name}: {}",
            note.text()
        );
    }
    for kept in domain::fleet::KeyFile::ALL
        .into_iter()
        .filter(|file| !domain::fleet::LEFT_OUT_OF_BACKUPS.contains(file))
    {
        assert!(
            !note.text().contains(kept.file_name()),
            "the note names {kept}, which a backup keeps: {}",
            note.text()
        );
    }
}

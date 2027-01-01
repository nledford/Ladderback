use super::*;

/// An operation log that couldn't end what an earlier run left unfinished, as
/// the message for whoever started the daemon.
pub(in crate::composition) fn recovery_refused(
    database: &std::path::Path,
    error: &app::ports::StoreError,
) -> Refused {
    let (app::ports::StoreError::Unavailable { detail }
    | app::ports::StoreError::Corrupt { detail }) = error;
    Refused {
        message: msg::CLI_CANNOT_RECOVER_OPERATIONS,
        args: vec![("path", text(database.display())), ("detail", text(detail))],
    }
}

/// A configuration the daemon cannot use, as the message for whoever wrote it.
pub(crate) fn config_refused(error: ConfigError) -> Refused {
    fn refused(message: MessageId, args: Vec<(&'static str, MsgArg)>) -> Refused {
        Refused { message, args }
    }
    match error {
        ConfigError::Unavailable { file, detail } => refused(
            msg::CLI_CONFIG_UNAVAILABLE,
            vec![("file", text(file)), ("detail", text(detail))],
        ),
        ConfigError::TooLarge { file, limit } => refused(
            msg::CLI_CONFIG_TOO_LARGE,
            vec![("file", text(file)), ("limit", MsgArg::Bytes(limit))],
        ),
        ConfigError::SchemaMissing { file } => {
            refused(msg::CLI_CONFIG_SCHEMA_MISSING, vec![("file", text(file))])
        }
        ConfigError::SchemaNewer {
            file,
            found,
            supported,
        } => refused(
            msg::CLI_CONFIG_SCHEMA_NEWER,
            vec![
                ("file", text(file)),
                ("found", text(found)),
                ("supported", text(supported)),
            ],
        ),
        ConfigError::Invalid {
            file,
            key,
            at,
            problem,
            detail,
        } => {
            // `repository-id` is required only of a repository with further
            // locations (decision 80), and the way out is to record it.
            let needs_id = problem == app::ports::Problem::MissingKey
                && key
                    .as_deref()
                    .is_some_and(|key| key.ends_with(".repository-id"));
            let mut where_ = key.unwrap_or_else(|| "an earlier rule".to_owned());
            if let Some(at) = at {
                where_ = format!("{where_} (line {}, column {})", at.line, at.column);
            }
            if problem == app::ports::Problem::Value(domain::planning::ValueKind::TrustedProxy) {
                return refused(
                    msg::CLI_CONFIG_TRUSTED_PROXY_INVALID,
                    vec![("file", text(file)), ("where", text(where_))],
                );
            }
            if needs_id {
                return refused(
                    msg::CLI_CONFIG_LOCATIONS_NEED_ID,
                    vec![("file", text(file)), ("where", text(where_))],
                );
            }
            refused(
                msg::CLI_CONFIG_INVALID,
                vec![
                    ("file", text(file)),
                    ("where", text(where_)),
                    ("detail", text(format!("{problem:?}: {detail}"))),
                ],
            )
        }
    }
}

/// A folder or database the daemon cannot open.
pub(crate) fn store_refused(path: &std::path::Path, detail: &str) -> Refused {
    Refused {
        message: msg::CLI_CANNOT_OPEN_STORE,
        args: vec![("path", text(path.display())), ("detail", text(detail))],
    }
}

/// The operation log a command cannot open: one the migrations before the
/// baseline schema left is named as such, and so is a copy of one into the
/// baseline that failed (§16, decisions 165 and 170); one a newer release
/// migrated names the copy that release kept before its update, and the
/// steps that put it back, and a copy this build couldn't keep before its
/// own migrations names that copy (#1474).
pub(crate) fn log_refused(path: &std::path::Path, error: &OpenError) -> Refused {
    match error {
        OpenError::NewerSchema {
            version,
            copy: Some(copy),
        } => Refused {
            message: msg::CLI_STORE_NEWER_SCHEMA,
            args: vec![
                ("path", text(path.display())),
                ("version", text(version)),
                ("copy", text(copy.display())),
            ],
        },
        OpenError::NewerSchema {
            version,
            copy: None,
        } => Refused {
            message: msg::CLI_STORE_NEWER_SCHEMA_NO_COPY,
            args: vec![("path", text(path.display())), ("version", text(version))],
        },
        OpenError::PreUpdateCopy { copy, detail } => Refused {
            message: msg::CLI_STORE_PRE_UPDATE_COPY_FAILED,
            args: vec![
                ("path", text(path.display())),
                ("copy", text(copy.display())),
                ("detail", text(detail)),
            ],
        },
        OpenError::OldSchema { version } => Refused {
            message: msg::CLI_STORE_OLD_SCHEMA,
            args: vec![("path", text(path.display())), ("version", text(version))],
        },
        OpenError::BaselineCopy { version, cause } => baseline_copy_refused(path, *version, cause),
        OpenError::BeforeBaseline { version } => Refused {
            message: msg::CLI_STORE_BEFORE_BASELINE,
            args: vec![("path", text(path.display())), ("version", text(version))],
        },
        OpenError::LogInUse { version } => Refused {
            message: msg::CLI_STORE_BASELINE_LOG_IN_USE,
            args: vec![("path", text(path.display())), ("version", text(version))],
        },
        other => store_refused(path, &other.to_string()),
    }
}

/// A copy of the operation log at `path`, at migration `version`, into the
/// baseline that failed for `cause` (decision 170), each cause in words of
/// its own; a detail is only ever the database's or the system's.
fn baseline_copy_refused(
    path: &std::path::Path,
    version: i64,
    cause: &store::CopyFailure,
) -> Refused {
    use store::CopyFailure;
    let mut args = vec![("path", text(path.display())), ("version", text(version))];
    let message = match cause {
        CopyFailure::Files { detail } => {
            args.push(("detail", text(detail)));
            msg::CLI_STORE_BASELINE_COPY_FILES
        }
        CopyFailure::Database { detail } => {
            args.push(("detail", text(detail)));
            msg::CLI_STORE_BASELINE_COPY_DATABASE
        }
        CopyFailure::OldMigration { detail } => {
            args.push(("detail", text(detail)));
            msg::CLI_STORE_BASELINE_COPY_OLD_MIGRATION
        }
        CopyFailure::Tables { old, baseline } => {
            args.push(("old", text(old.join(", "))));
            args.push(("baseline", text(baseline.join(", "))));
            msg::CLI_STORE_BASELINE_COPY_TABLES
        }
        CopyFailure::Columns { table, unmatched } => {
            args.push(("table", text(table)));
            args.push(("columns", text(unmatched.join(", "))));
            msg::CLI_STORE_BASELINE_COPY_COLUMNS
        }
        CopyFailure::RefusedRow { table, detail } => {
            args.push(("table", text(table)));
            args.push(("detail", text(detail)));
            msg::CLI_STORE_BASELINE_COPY_REFUSED_ROW
        }
        CopyFailure::Counts {
            table,
            source,
            copied,
            dropped,
        } => {
            args.push(("table", text(table)));
            args.push(("source", text(source)));
            args.push(("copied", text(copied)));
            args.push(("dropped", text(dropped)));
            msg::CLI_STORE_BASELINE_COPY_COUNTS
        }
        CopyFailure::ForeignKeys { broken } => {
            args.push(("broken", text(broken)));
            msg::CLI_STORE_BASELINE_COPY_FOREIGN_KEYS
        }
        CopyFailure::Integrity { detail } => {
            args.push(("detail", text(detail)));
            msg::CLI_STORE_BASELINE_COPY_INTEGRITY
        }
        CopyFailure::NotUtf8 { path: file } => {
            args.push(("file", text(file.display())));
            msg::CLI_STORE_BASELINE_COPY_NOT_UTF8
        }
    };
    Refused { message, args }
}

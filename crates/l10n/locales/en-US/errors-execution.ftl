## Error codes

# The worker refused the job the daemon gave it.
# $detail (text): why, in the worker's own words. It is shown as it came.
error-invalid-job-spec = The worker refused the job it was given, so nothing ran.
    .with-detail = The worker refused the job it was given, so nothing ran: { $detail }

# The engine reported a failure.
# $detail (text): the engine's own message. It is shown as it came, in English.
error-operation-failed = The operation failed.
    .with-detail = The operation failed: { $detail }

error-deadline-passed = The operation passed its deadline, so { -brand-name } stopped it. Run it again.

# The engine's process could not be started, or refused the job.
# $detail (text): the message of the platform, or of the engine adapter when it refused the job. It is shown as it came.
error-engine-unavailable = { -brand-name } could not run this operation through its engine, so the operation did not run. Either the engine could not be started or it refused the job: check that { -brand-name }'s program file is in place and that the user { -brand-name } runs as may start it, or that the plan is within what the engine accepts.
    .with-detail = { -brand-name } could not run this operation through its engine, so the operation did not run ({ $detail }). Either the engine could not be started or it refused the job: check that { -brand-name }'s program file is in place and that the user { -brand-name } runs as may start it, or that the plan is within what the engine accepts.

# The engine's process stopped without reporting a result.
# $exit_code (text): its exit status. The sender leaves it out when none is known, and the program then supplies the text none.
error-engine-exited = { $exit_code ->
    [none] The engine stopped without reporting a result or an exit status, so the outcome of the operation is unknown. Check the repository, then run the operation again.
   *[other] The engine stopped with exit status { $exit_code } before it reported a result, so the outcome of the operation is unknown. Check the repository, then run the operation again.
  }

# The daemon could not take the engine's report at that point of the operation.
# $transition (text): the step of the operation that was refused, such as report-progress. It is a technical name and is shown as sent.
error-protocol-violated = { -brand-name } could not accept the engine's report (step “{ $transition }”), so it stopped the operation. Run it again, and report this if it happens twice.

# The engine's process did not start the operation in time: it never took its job, or took it and said nothing.
error-engine-start-timed-out = The engine did not start the operation in time, so it never ran. Run it again.

# The engine stopped reporting, but its process stayed alive.
error-engine-exit-timed-out = The engine stopped reporting, so { -brand-name } ended its process. Check the repository, then run the operation again.

# A before-hook whose `on-failure` is `error` failed, so the operation stopped before it began. What the hook wrote is never shown.
# $level (text): whose run-before list holds the hook: machine (this machine's), repository or plan. The sender leaves it out for a failure an earlier version kept, and the program then supplies the text none.
# $position (text): the hook's place in that list, counted from 1. Left out with $level.
# $ended (text): how it ended: exit, signal, timeout or not-started. The sender leaves it out for a failure an earlier version kept without it, and the program then supplies the text none.
# $exit_code (text): its exit status, for an exit; otherwise none.
# `run-before` and `on-failure` are configuration keys and `warn` a value of one, typed as they are: keep them string literals.
error-hook-failed =
    { $level ->
        [machine] { $position ->
            [none] A hook of this { -machine }'s { "run-before" } list failed, so { -brand-name } stopped the operation before it began.
           *[other] Hook { $position } of this { -machine }'s { "run-before" } list failed, so { -brand-name } stopped the operation before it began.
        }
        [repository] { $position ->
            [none] A hook of the repository's { "run-before" } list failed, so { -brand-name } stopped the operation before it began.
           *[other] Hook { $position } of the repository's { "run-before" } list failed, so { -brand-name } stopped the operation before it began.
        }
        [none] A before-hook failed, so { -brand-name } stopped the operation before it began.
       *[plan] { $position ->
            [none] A hook of the plan's { "run-before" } list failed, so { -brand-name } stopped the operation before it began.
           *[other] Hook { $position } of the plan's { "run-before" } list failed, so { -brand-name } stopped the operation before it began.
        }
    } { $ended ->
        [signal] A signal ended it.
        [timeout] It ran past its time limit, or couldn't start within it, and was stopped.
        [not-started] It could not be started.
        [none] It ended with no exit status.
       *[exit] { $exit_code ->
            [none] It exited with no status.
           *[other] It exited with status { $exit_code }.
        }
    } Check the hook's command, or set its { "on-failure" } to { "warn" } to go on when it fails.

# The daemon stopped while the operation was queued or running: a crash, a kill or a power cut.
error-daemon-stopped = { -brand-name } stopped before this operation ended, so the outcome of the operation is unknown. Check the repository, then run the operation again.

# The daemon was told to stop while the operation was running: a service stop, a restart, the computer shutting down. No notification is sent of it.
error-daemon-shut-down = { -brand-name } was shut down while this operation was running, so the operation stopped before it finished. Run the operation again if you still need it.

# A queued backup's turn came while a newer run of its plan was already going, so it gave way to that run and never ran.
error-superseded = A newer run of this plan was already going when this backup's turn came, so this backup didn't run. Nothing was written.

# A queued backup's plan was deleted while the backup waited for its keyring to be unlocked, so it never ran.
error-plan-removed = This backup's plan was deleted while the backup waited for the keyring to be unlocked, so the backup didn't run. Nothing was written.

# A queued backup's plan now backs up to another repository than the one the backup was queued for, so it never ran.
error-plan-moved = This backup's plan now backs up to another { -repository } than the one this backup was queued for, so this backup didn't run. Nothing was written.

# A backup owed for a scheduled run that a stop or a crash cut off didn't run, as the plan's next scheduled run came first or the plan doesn't make up for runs it missed.
error-owed-run-missed = This backup was to make up for a scheduled backup that a stop or a crash of { -brand-name } cut off, and it didn't run: the plan's next scheduled backup came first, or the plan doesn't make up for backups it missed. Nothing was written.

# The configuration couldn't be read or used when a queued backup that waited for its keyring was to run, so the backup never ran.
error-config-unusable = { -brand-name } couldn't read or use its configuration file when this backup, which waited for the keyring to be unlocked, was to run, so the backup didn't run. Nothing was written. { -brand-name }'s log says what was wrong with the file: fix it, then run the backup again.


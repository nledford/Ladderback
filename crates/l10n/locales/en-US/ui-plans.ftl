## The Plans page (§4.4): the plans of the configuration file, created,
## changed and deleted in a form whose every change is written to the file.

# The Plans page's title, as the browser's tab and history show it.
ui-plans-title = Plans – { -brand-name }

# The Plans page's heading: its one main heading, which also names the table of plans.
ui-plans-heading = Plans

# What the Plans page is for, under its heading.
ui-plans-body = A plan says what to back up, to which { -repository }, when, and which { -snapshot(form: "other") } to keep. Each change you save here is written to the configuration file, and the file keeps its comments.

# Said in the table's place when the configuration file has no plan.
ui-plans-none = There are no plans yet.

# The header of the column of each plan's repository.
ui-plans-column-repository = Repository

# The button that opens the form for a new plan.
ui-plan-add = Add a plan

# The button that opens the form that changes a plan, named for it.
# $plan (text): the plan's ID, such as demo-home.
ui-plan-change = Change { $plan }

# The button that asks before a plan is deleted, named for it.
# $plan (text): the plan's ID, such as demo-home.
ui-plan-delete = Delete { $plan }

# The heading of the form for a new plan.
ui-plan-form-new = New plan

# The heading of the form that changes a plan.
# $plan (text): the plan's ID, such as demo-home.
ui-plan-form-change = Change the plan { $plan }

# Shown in the form of a plan whose sources hold the data folder, and read as the description of its group of what to back up: what every backup of it leaves out, and the copy of the database it holds instead. The file names are literals, never translated.
ui-plan-leaves-out = Every backup of this plan leaves out the key files { "hub-key" }, { "hub-tls-key" }, { "hub-recovery-seed" }, { "machine-key" } and { "agent-key" }, and each file whose name starts with one of theirs. It leaves out the live database too, { "ladderback.db" }, { "ladderback.db-wal" }, { "ladderback.db-shm" } and { "ladderback.db-journal" }, and each file whose name starts with { "ladderback.db.daily-new" }, where the copy is written. In their place it holds a fresh copy of the database, { "ladderback.db.daily" }, or the last daily copy when a fresh one can't be taken, unless the plan's own settings leave that file out.

# The legend of the form's group of what a plan backs up and leaves out.
ui-plan-group-sources = What to back up

# The legend of the form's group of when a plan runs on its own.
ui-plan-group-schedule = When to back up

# The legend of the form's group of which snapshots forget keeps.
ui-plan-group-retention = Which { -snapshot(form: "other") } to keep

# The legend of the form's group of the commands run around each backup.
ui-plan-group-hooks = Commands to run

# The label of each of the plan form's fields.
# $field (text): the field, one of { "name" }, { "repository" }, { "sources" }, { "globs" }, { "iglobs" }, { "exclude-if-present" }, { "git-ignore" }, { "cron" }, { "keep-last" }, { "keep-hourly" }, { "keep-daily" }, { "keep-weekly" }, { "keep-monthly" }, { "keep-yearly" }, { "run-before" }, { "run-after" }, { "run-failed" } or { "run-finally" }.
ui-plan-field-label = { $field ->
    [repository] Repository
    [sources] Folders to back up
    [globs] Leave out what matches
    [iglobs] Leave out what matches, whatever its case
    [exclude-if-present] Leave out folders holding
    [git-ignore] Leave out what { ".gitignore" } files name
    [cron] Cron schedule
    [keep-last] Keep the last
    [keep-hourly] Keep one an hour for
    [keep-daily] Keep one a day for
    [keep-weekly] Keep one a week for
    [keep-monthly] Keep one a month for
    [keep-yearly] Keep one a year for
    [run-before] Before each backup
    [run-after] After each backup that succeeds
    [run-failed] After each backup that fails
    [run-finally] After every backup
   *[name] Name
  }

# The hint under each of the plan form's fields, describing its input.
# $field (text): the field, as for ui-plan-field-label.
ui-plan-field-hint = { $field ->
    [repository] The alias of the { -repository } the backups go to, as the Repositories page lists it.
    [sources] One folder or file a line.
    [globs] One glob a line, as the { "globs" } setting of rustic takes them.
    [iglobs] One glob a line, matched whatever the case of its letters, as the { "iglobs" } setting of rustic takes them.
    [exclude-if-present] One file name a line: a folder that holds a file of that name is left out, with everything in it.
    [git-ignore] What each { ".gitignore" } file in the folders names is left out of the backup.
    [cron] Five fields, minute, hour, day of the month, month and day of the week, such as { "0 3 * * *" } for each night at 3:00. Leave it empty to run the plan only when it is started.
    [keep-last] How many of the newest { -snapshot(form: "other") } forget keeps.
    [keep-hourly] For how many of the latest hours forget keeps the newest { -snapshot } of each.
    [keep-daily] For how many of the latest days forget keeps the newest { -snapshot } of each.
    [keep-weekly] For how many of the latest weeks forget keeps the newest { -snapshot } of each.
    [keep-monthly] For how many of the latest months forget keeps the newest { -snapshot } of each.
    [keep-yearly] For how many of the latest years forget keeps the newest { -snapshot } of each.
    [run-before] One command line a line, run in order before the backup starts. Other users of this computer may see a command line while it runs, so keep passwords and tokens out of it.
    [run-after] One command line a line, run in order once the backup has succeeded. Other users of this computer may see a command line while it runs, so keep passwords and tokens out of it.
    [run-failed] One command line a line, run in order once the backup has failed. Other users of this computer may see a command line while it runs, so keep passwords and tokens out of it.
    [run-finally] One command line a line, run in order once the backup has ended, however it ended. Other users of this computer may see a command line while it runs, so keep passwords and tokens out of it.
   *[name] Up to 64 lower-case letters, digits and hyphens, starting with a letter or a digit. It is the plan's ID, which tags its { -snapshot(form: "other") }, and can't be changed once the plan is saved.
  }

# The hint under the cron field of a plan that runs at an interval (the configuration file's every setting), which the form has no field for: in place of the field's own hint, so the empty field never reads as no schedule. Saved with the field still empty, the plan keeps that interval.
# $every (duration): how often the plan runs, such as 1 h 30 min; or, when those words would leave part of it out, the interval as the file writes it, such as 24h 30m.
ui-plan-cron-hint-every = This plan runs every { $every }, as its configuration file sets it. A cron schedule typed here replaces that interval; left empty, the plan keeps it. A cron schedule has five fields, minute, hour, day of the month, month and day of the week, such as { "0 3 * * *" } for each night at 3:00.

# The button that saves the plan form.
ui-plan-save = Save the plan

# Said while the daemon saves the plan.
ui-plan-saving = Saving the plan…

# The button that closes the plan form without saving it.
ui-plan-cancel = Close without saving

# Announced once a plan is saved with a schedule.
# $plan (text): the plan's ID, such as demo-home.
ui-plan-saved = The plan { $plan } is saved.

# Announced once a plan that had a schedule is saved without one: from then on it runs only when it is started by hand.
# $plan (text): the plan's ID, such as demo-home.
ui-plan-saved-unscheduled = The plan { $plan } is saved. It has no schedule now, so it runs only when you start it.

# Announced once a plan that never had a schedule, a new plan among them, is saved without one: it runs only when it is started by hand.
# $plan (text): the plan's ID, such as demo-home.
ui-plan-saved-no-schedule = The plan { $plan } is saved. It has no schedule, so it runs only when you start it.

# The heading of the list of what is wrong with the plan form, which takes focus when the form is refused.
# $count (number): how many problems the list names.
ui-plan-problems = { $count ->
    [one] There is { $count } problem with the form
   *[other] There are { $count } problems with the form
  }

# The form's own words when the daemon refused the plan's cron schedule.
ui-plan-cron-invalid = Enter a cron schedule of five fields, such as { "0 3 * * *" }.

# The form's own words when the plan has no name.
ui-plan-name-missing = Enter a name for the plan.

# The form's own words when another plan already has the plan's name.
ui-plan-name-taken = Another plan already has this name. Enter another.

# The form's own words when the plan's name is not one a plan can have.
ui-plan-name-invalid = Enter a name of up to 64 lower-case letters, digits and hyphens, starting with a letter or a digit, such as { "home-docs" }.

# The form's own words when the plan names no repository.
ui-plan-repository-missing = Enter the alias of a { -repository }, as the Repositories page lists it.

# The form's own words when the plan names a repository the configuration doesn't have.
ui-plan-repository-unknown = No { -repository } has this alias. Enter one the Repositories page lists.

# The form's own words when the plan has nothing to back up.
ui-plan-sources-missing = Enter at least one folder or file to back up, one a line.

# The form's own words when a number of snapshots to keep is not a whole number.
ui-plan-count-invalid = Enter a whole number, such as { "7" }, or leave it empty.

# The title of the dialog that asks before a plan is deleted.
# $plan (text): the plan's ID, such as demo-home.
ui-plan-delete-title = Delete the plan { $plan }?

# What that dialog says first: deleting a plan leaves its snapshots where they are.
ui-plan-delete-stay = Its { -snapshot(form: "other") } stay in the { -repository }.

# What that dialog says next: forget removes only what a plan owns, so nothing forgets these snapshots by itself; the Snapshots page can, when they are selected.
ui-plan-delete-forget = Nothing forgets them on its own any more. You can still forget them by selecting them on the Snapshots page.

# What that dialog says last: a plan with the same ID would own these snapshots again.
# $plan (text): the plan's ID, such as demo-home.
ui-plan-delete-successor = A new plan with the ID { $plan } would take these { -snapshot(form: "other") } over and apply its own retention to them.

# The button in that dialog that deletes the plan.
ui-plan-delete-confirm = Delete the plan

# Said in that dialog while the daemon deletes the plan.
ui-plan-deleting = Deleting the plan…

# Announced once a plan is deleted.
# $plan (text): the plan's ID, such as demo-home.
ui-plan-deleted = The plan { $plan } is deleted. Its { -snapshot(form: "other") } stay in the { -repository }.

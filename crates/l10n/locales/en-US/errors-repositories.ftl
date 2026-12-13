# A repository already exists where one was to be initialized, so nothing was written.
# $location (text): where the repository is.
error-repository-exists = { -brand-name } did not initialize a repository at { $location }, because one is already there. Connect the existing repository instead.

# No repository is at the location: it is a folder on this machine holding nothing of a repository, so nothing was opened or written.
error-repository-not-found = There is no repository at this location. First check that the drive or location can be reached and is the right one; if it is, you can create the repository there.

# No repository's config file was found at the location, and nothing tells whether the place is empty or out of reach: a folder that isn't there (as on a drive that isn't plugged in) or can't be read, or a server that holds no repository there. Nothing was opened or written.
# $detail (text): the engine's own message, which names the location, with every secret in it masked. It is shown as it came.
error-repository-config-not-found = No repository was found at this location, so nothing was read or written. Check that the location is the right one and that its drive, folder or server can be reached and read; a repository that was never created there has to be created first.
    .with-detail = No repository was found at this location ({ $detail }), so nothing was read or written. Check that the location is the right one and that its drive, folder or server can be reached and read; a repository that was never created there has to be created first.

# The server the repository is on answered and refused the credentials it was sent (HTTP 401 or 403), so nothing was read or written. Not a missing repository: the server never said what it holds.
# $half (text): cold or hot, the half of a hot/cold repository whose server refused them. The sender leaves it out for a repository with no hot half, and the program then supplies the text none; any other value names neither half.
error-credentials-refused = { $half ->
    [cold] The server of this repository's cold half refused the credentials { -brand-name } sent, so nothing was read or written. Check the user name and password in the cold half's location or its options, and that the server gives that user this repository; a credential read from a file must hold nothing else, not even a trailing space.
    [hot] The server of this repository's hot half refused the credentials { -brand-name } sent, so nothing was read or written. Check the user name and password in the hot half's location or its options, and that the server gives that user this repository; a credential read from a file must hold nothing else, not even a trailing space.
    [none] The server refused the credentials { -brand-name } sent for this repository, so nothing was read or written. Check the user name and password in the repository's location or its options, and that the server gives that user this repository; a credential read from a file must hold nothing else, not even a trailing space.
   *[other] The server of one half of this repository refused the credentials { -brand-name } sent, so nothing was read or written. Check the user name and password in each half's location and options, and that each server gives that user this repository; a credential read from a file must hold nothing else, not even a trailing space.
  }

# A repository reached at several locations had none that could be used: each was silent, refused, held no repository or another one, or a secret of it was unavailable. The operation's detail lists each location and why.
error-no-location-usable = No location of this repository could be used, so nothing was read or written. The operation lists each location and why it was skipped; check that one of them can be reached, then try again.

# Every location of the repository has a rule for the network it may be tried on, and none held when the job started: the machine was on another kind of network, or couldn't tell which it was on. The operation's detail lists each location and why.
error-no-location-rule-holds = No location of this repository may be tried on the network this machine is on, so nothing was read or written. The operation lists each location's rule and why it didn't hold; connect to a network one of them allows, or run again later.

# The repository's password opened none of its keys: at its one location, or at every one of its locations that answered.
error-password-not-accepted = The repository's password was not accepted, so nothing was read or written. Check the repository's password, then try again.

# A saved repository's Create was refused because its row doesn't offer it: no backup found the location empty, or one reached the repository there once, so nothing says the location can be reached and holds no repository. Nothing was run.
error-create-not-offered = This repository wasn't created: { -brand-name } creates one only where a backup found the location empty. Check that the drive or location can be reached, then run a backup.

# A repository did not answer a test, a connection or an initialization in time.
error-repository-timed-out = The repository did not answer in time, so { -brand-name } stopped waiting and saved nothing. Check that it can be reached, then try again.

# The configuration already holds a repository under this alias.
# $alias (text): the alias the configuration already uses.
error-repository-alias-taken = { -brand-name } already has a repository called { $alias }. Choose another name.

# The configuration already holds this repository, by its location or its ID, under another alias.
# $alias (text): the alias the repository already has.
error-repository-already-configured = { -brand-name } already has this repository, called { $alias }, and a repository has one name. Use { $alias } instead.

# The location of a configured repository now holds another repository than the one the configuration recorded.
error-repository-replaced = The repository's location now holds a different repository, so { -brand-name } read and wrote nothing there. Change the location to where the repository is now, or, if the new repository is meant to take its place, remove { "repository-id" } from its entry in the configuration file.

# A repository was to be saved under a name that is not an alias.
error-repository-alias-invalid = { -brand-name } cannot use that name for a repository. Use up to 64 lower-case letters, digits and hyphens, and start with a letter or a digit.

# A repository's secret has nothing in its source.
# $field (text): where in the settings the secret is, as the configuration names it.
# $source (text): the variable, file, keyring entry or program that should give it.
error-secret-missing = { -brand-name } found no secret in { $source }, which the repository's { $field } refers to. Check that it is there and not empty.

# A repository's secret has a source that could not be reached.
# $field (text): where in the settings the secret is.
# $source (text): the variable, file, keyring entry or program that should give it.
# $detail (text): the message of the platform, shown as it came with secrets masked.
error-secret-unreadable = { -brand-name } could not read { $source }, which the repository's { $field } refers to. Check that it is there and that the user { -brand-name } runs as may read it.
    .with-detail = { -brand-name } could not read { $source }, which the repository's { $field } refers to ({ $detail }). Check that it is there and that the user { -brand-name } runs as may read it.

# A repository's secret is in a keyring entry, and this computer has no keyring service that can be asked for it: no Secret Service runs, there is no session bus to reach one by, or the service refused otherwise than as locked, as when it has no collection. A server, or a service that starts before anyone logs in, usually has none.
# $field (text): where in the settings the secret is.
# $source (text): the keyring entry, as service/name.
# $detail (text): the message of the platform, shown as it came with secrets masked.
# `password-file`, `password-command` and `password-env` are settings, typed as they are: keep them string literals.
error-secret-keyring-unavailable = { -brand-name } could not read the keyring entry { $source }, which the repository's { $field } refers to, because this computer has no keyring service it can use. A server, or a service that starts before anyone logs in, usually has none. Start a Secret Service in a session and unlock it, or keep the secret in a file, a command or an environment variable instead ({ "password-file" }, { "password-command" } or { "password-env" }).
    .with-detail = { -brand-name } could not read the keyring entry { $source }, which the repository's { $field } refers to, because this computer has no keyring service it can use ({ $detail }). A server, or a service that starts before anyone logs in, usually has none. Start a Secret Service in a session and unlock it, or keep the secret in a file, a command or an environment variable instead ({ "password-file" }, { "password-command" } or { "password-env" }).

# A repository's secret is in a keyring entry, and the keyring service answered that its keyring is locked, or the person dismissed its unlock prompt, which leaves it locked, so the entry couldn't be read, though it may well be there. Logging in to the desktop usually unlocks it; a run that starts at login can come before that.
# $field (text): where in the settings the secret is.
# $source (text): the keyring entry, as service/name.
# $detail (text): the message of the platform, shown as it came with secrets masked.
# `password-file`, `password-command` and `password-env` are settings, typed as they are: keep them string literals.
error-secret-keyring-locked = { -brand-name } could not read the keyring entry { $source }, which the repository's { $field } refers to, because the keyring is locked. Unlock it in the system's keyring app (logging in to the desktop usually does that), then try again. To back up while the keyring is locked, keep the secret in a file, a command or an environment variable instead ({ "password-file" }, { "password-command" } or { "password-env" }).
    .with-detail = { -brand-name } could not read the keyring entry { $source }, which the repository's { $field } refers to, because the keyring is locked ({ $detail }). Unlock it in the system's keyring app (logging in to the desktop usually does that), then try again. To back up while the keyring is locked, keep the secret in a file, a command or an environment variable instead ({ "password-file" }, { "password-command" } or { "password-env" }).

# A repository's secret is not text.
# $field (text): where in the settings the secret is.
# $source (text): where it is read from.
error-secret-not-text = { $source }, which the repository's { $field } refers to, does not hold text. A secret has to be text.

# A repository's secret is longer than a secret may be.
# $field (text): where in the settings the secret is.
# $source (text): where it is read from.
# $limit (bytes): the most a secret may hold.
error-secret-too-large = { $source }, which the repository's { $field } refers to, holds more than { $limit }, which is more than a secret can be.

# The command that gives a repository's secret ran and failed.
# $field (text): where in the settings the secret is.
# $source (text): the program that was run.
# $detail (text): the first line the command wrote to stderr, with secrets masked.
error-secret-command-failed = The command { $source }, which gives the repository's { $field }, failed. Run it yourself to see why.
    .with-detail = The command { $source }, which gives the repository's { $field }, failed ({ $detail }). Run it yourself to see why.

# The command that gives a repository's secret succeeded, but something it
# started kept its output open, and the secret's line never ended, so it gave
# no whole secret.
# $field (text): where in the settings the secret is.
# $source (text): the program that was run.
error-secret-command-output-open = The command { $source }, which gives the repository's { $field }, finished, but something it started kept its output open, and the line with the { $field } never ended. Make the command print the { $field } followed by a new line, or close its output before it exits.

# The command that gives a repository's secret ran for too long.
# $field (text): where in the settings the secret is.
# $source (text): the program that was run.
# $seconds (count): the seconds it was given.
error-secret-command-timed-out = { $seconds ->
    [one] The command { $source }, which gives the repository's { $field }, did not finish in { $seconds } second, so { -brand-name } stopped it.
   *[other] The command { $source }, which gives the repository's { $field }, did not finish in { $seconds } seconds, so { -brand-name } stopped it.
  }

# The command that gives a repository's secret was not started, because the
# guard that stops it if Ladderback quits unexpectedly was not ready in time.
# Nothing is wrong with the command: trying again usually works, and a guard
# that is often late points to a computer under heavy load.
# $field (text): where in the settings the secret is.
# $source (text): the program that was not started.
# $seconds (count): the seconds the guard was given.
error-secret-command-guard-not-ready = { $seconds ->
    [one] { -brand-name } did not start the command { $source }, which gives the repository's { $field }, because the guard that stops the command if { -brand-name } quits unexpectedly was not ready within { $seconds } second. Try again. If this keeps happening, the computer may be too busy.
   *[other] { -brand-name } did not start the command { $source }, which gives the repository's { $field }, because the guard that stops the command if { -brand-name } quits unexpectedly was not ready within { $seconds } seconds. Try again. If this keeps happening, the computer may be too busy.
  }

# The keyring did not give a repository's secret within the time limit. On
# macOS the usual cause is a keychain prompt asking to allow access that nobody
# answered.
# $field (text): where in the settings the secret is.
# $source (text): the keyring entry, as service/name.
# $seconds (count): the seconds it was given.
# "Always Allow" is the label of the button in the macOS keychain prompt: use
# the label macOS shows in your language.
error-secret-keyring-timed-out = { $seconds ->
    [one] The keyring did not answer within { $seconds } second when asked for the keyring entry { $source }, which the repository's { $field } refers to. On macOS, the keychain may be waiting for you to allow access in a prompt: answer it with Always Allow, then try again.
   *[other] The keyring did not answer within { $seconds } seconds when asked for the keyring entry { $source }, which the repository's { $field } refers to. On macOS, the keychain may be waiting for you to allow access in a prompt: answer it with Always Allow, then try again.
  }

# A repository's secret file could not be read within the time limit, as when
# it is on a network share that stopped answering.
# $field (text): where in the settings the secret is.
# $source (text): the file's path.
# $seconds (count): the seconds it was given.
error-secret-file-timed-out = { $seconds ->
    [one] { -brand-name } could not read the file { $source }, which the repository's { $field } refers to, within { $seconds } second. A file on a network share that stopped answering can hang this way: check that the share can be reached, then try again.
   *[other] { -brand-name } could not read the file { $source }, which the repository's { $field } refers to, within { $seconds } seconds. A file on a network share that stopped answering can hang this way: check that the share can be reached, then try again.
  }

# A setting that a program is started with refers to a secret.
# $field (text): where in the settings it is.
error-secret-in-process-arguments = The repository's { $field } is handed to a program as an argument, so it cannot refer to a secret: every user of the computer could read it there. Write the value out, or put the secret where the program reads it on its own.

# A setting with its references in is longer than a secret may be.
# $field (text): where in the settings it is.
# $limit (bytes): the most it may hold.
error-secret-expansion-too-long = The repository's { $field } is longer than { $limit } once the secrets it refers to are put in. Shorten it.

# The secrets of a repository, each counted once, come to more than a job can hide in everything it shows. The engine counts the credentials of the daemon's proxy settings with them.
# $limit (bytes): the most they may come to together.
# $field (text): the setting at which they passed the limit: one of the repository's, such as password or options.note, or a proxy variable of the daemon's environment, such as HTTPS_PROXY. The sender leaves it out when the repository's own secrets passed it where the engine counted them, and the program then supplies the text none.
error-secrets-too-large-to-mask = { $field ->
    [none] The repository's secrets come to more than { $limit } together, which is more than a job can hide in everything it shows, so its jobs cannot run. Refer to fewer or shorter secrets: a backend that reads a key from a file can be given the file's path instead of its contents.
   *[other] The repository's secrets, with any credentials in the daemon's proxy settings, come to more than { $limit } together, which is more than a job can hide in everything it shows, so its jobs cannot run. They passed it at the setting { $field }. Refer to fewer or shorter secrets: a backend that reads a key from a file can be given the file's path instead of its contents.
  }

# A setting is not a valid template.
# $field (text): where in the settings it is.
# $at (text): the place in it where the fault starts, counted in bytes from 0. The sender leaves it out when it has no place, and the program then supplies the text none.
# `${VAR}` and `${file:/path}` are references typed as they are: keep them string literals.
error-template-invalid = { $at ->
    [none] The repository's { $field } is too long or has too many references. Shorten it, or refer to fewer secrets. A reference is { "${VAR}" } for an environment variable or { "${file:/path}" } for a file.
   *[other] The repository's { $field } has a reference that is not valid at byte { $at }. A reference is { "${VAR}" } for an environment variable or { "${file:/path}" } for a file.
  }

# A location is an rclone connection string with more credentials written in it than a job takes: each would have to be hidden in everything the job shows.
# $field (text): which location it is.
# rclone is a program's name: keep it as it is.
error-location-too-many-credentials = The repository's { $field } is an rclone connection string with more credentials written in it than a job takes. Keep rclone's credentials in its own configuration file, and name the remote that holds them in the location instead.

# A setting names a file, a folder or a program on this computer by a relative path, such as backups/repo or ~/backups.
# $field (text): where in the settings it is.
# The slash is the character a full path starts with: keep it as it is.
error-repository-path-relative = The repository's { $field } is a path that does not start with /, so it would be read from whichever folder { -brand-name } was started in. Write it in full, starting with /.

# The person chose to keep the password they typed for a repository in the system keyring, and this computer has no keyring service to keep it in: no Secret Service runs, there is no session bus to reach one by, or it refused otherwise than as locked, as when it has no collection. Nothing was saved.
# $entry (text): the keyring entry, as service/name, such as ladderback/home-nas.
# $detail (text): the message of the platform, shown as it came with secrets masked.
# `password-file` is a setting, typed as it is: keep it a string literal.
error-keyring-unavailable = { -brand-name } could not keep the password in the keyring entry { $entry }, because this computer has no keyring service it can use, so nothing was saved. A server, or a service that starts before anyone logs in, usually has none. Keep the password in the configuration file instead, or in a file the configuration names ({ "password-file" }).
    .with-detail = { -brand-name } could not keep the password in the keyring entry { $entry }, because this computer has no keyring service it can use ({ $detail }), so nothing was saved. A server, or a service that starts before anyone logs in, usually has none. Keep the password in the configuration file instead, or in a file the configuration names ({ "password-file" }).

# The person chose to keep the password they typed for a repository in the system keyring, and the keyring service answered that its keyring is locked, or the person dismissed its unlock prompt, which leaves it locked. Nothing was saved or created, and the form keeps what was typed.
# $entry (text): the keyring entry, as service/name.
# $detail (text): the message of the platform, shown as it came with secrets masked.
# `password-file` is a setting, typed as it is: keep it a string literal.
error-keyring-locked = The password was not saved in the keyring entry { $entry }, because the keyring is locked. Nothing else changed: the repository and the rest of the form are as they were. Unlock the keyring in the system's keyring app (logging in to the desktop usually does that), then save again. If the keyring often starts locked, keep the password in a file ({ "password-file" }) or a systemd credential instead.
    .with-detail = The password was not saved in the keyring entry { $entry }, because the keyring is locked ({ $detail }). Nothing else changed: the repository and the rest of the form are as they were. Unlock the keyring in the system's keyring app (logging in to the desktop usually does that), then save again. If the keyring often starts locked, keep the password in a file ({ "password-file" }) or a systemd credential instead.

# The person chose to keep the password they typed for a repository in the system keyring, and the keyring refused it, failed, or did not answer in time. Nothing was saved.
# $entry (text): the keyring entry, as service/name.
# $detail (text): the message of the platform, shown as it came with secrets masked.
error-keyring-unwritable = { -brand-name } could not keep the password in the keyring entry { $entry }, so nothing was saved. Check that the keyring is unlocked and try again, or keep the password in the configuration file.
    .with-detail = { -brand-name } could not keep the password in the keyring entry { $entry } ({ $detail }), so nothing was saved. Check that the keyring is unlocked and try again, or keep the password in the configuration file.

# The person chose to keep the password they typed for a repository in the system keyring, and its entry already holds another password, which is never replaced: it may be the only copy of another repository's password. Nothing was saved.
# $entry (text): the keyring entry, as service/name.
error-keyring-entry-taken = The keyring entry { $entry } already holds another password, which { -brand-name } never replaces, so nothing was saved. Choose another name for the repository, or keep the password in the configuration file.


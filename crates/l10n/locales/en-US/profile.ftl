## Profile codes: importing and exporting a rustic profile (technical design §6.2)

# The profile, or a profile it uses, could not be read.
# $file (text): the path of the profile as it was given, or of the profile it uses that could not be read.
error-profile-unreadable = { -brand-name } could not read the profile { $file }, so nothing was imported. Check that the file is there and that the user { -brand-name } runs as may read it, and that the profiles it uses are there too.

# The profile is larger than any profile needs.
# $file (text): the path of the profile.
# $limit (bytes): the largest size { -brand-name } reads, as a size such as 1 MiB.
error-profile-too-large = { -brand-name } did not read the profile { $file }, because it is larger than { $limit }. A profile is far smaller, so check that the file is the right one. Nothing was imported.

# The file is not a profile that rustic accepts.
# $file (text): the path of the profile.
# $key (text): the setting at fault, as its path in the profile. The sender leaves it out when none is known, and the program then supplies the text none.
# $line (text): the line of the file where the problem was found. The sender leaves it out when none is known, and the program then supplies the text none.
# $detail (text): what is wrong, as the reader reported it. It is shown as it came, in English.
error-profile-invalid = { -brand-name } did not accept the profile { $file }{ $key ->
    [none] {""}
   *[other] , at the setting { $key }
  }{ $line ->
    [none] {""}
   *[other] , line { $line }
  }, so nothing was imported. Correct the profile, then try again.
    .with-detail = { -brand-name } did not accept the profile { $file }{ $key ->
        [none] {""}
       *[other] , at the setting { $key }
      }{ $line ->
        [none] {""}
       *[other] , line { $line }
      }, so nothing was imported ({ $detail }). Correct the profile, then try again.

# The profile says something that { -brand-name } cannot carry over.
# $file (text): the path of the profile.
# $key (text): the setting, as its path in the profile.
# $line (text): the line of the file where it is written. The sender leaves it out when none is known, and the program then supplies the text none.
error-profile-unsupported = The profile { $file } says something { -brand-name } cannot carry over, at { $key }{ $line ->
    [none] {""}
   *[other] {" "}(line { $line })
  }, so nothing was imported. Change that setting in the profile, then import it again.

# The configuration already has a plan with this ID, or the profile makes two plans with one ID.
# $plan (text): the plan's ID, such as home.
error-plan-id-taken = { -brand-name } already has a plan with the ID { $plan }, or the profile makes two of them, so nothing was imported. Give the profile's snapshot entries different names, or remove the plan from the configuration.

# The profile runs commands (hooks, a password command, an option rustic runs as a command), and nobody confirmed them, so nothing was imported.
# `--yes` is typed as it is: keep it a string literal.
error-profile-commands-unconfirmed = Nothing was imported: the profile runs commands that nobody confirmed, or that changed after they were listed. Run the import at a terminal to see them and answer, or run it again with { "--yes" } once you have read them.

# The plan can't be exported, because the repository's password is written in the configuration.
# `password` is a setting of the configuration, typed as it is: keep it a string literal.
error-inline-secret = { -brand-name } did not export the plan, because the repository's { "password" } is written in its configuration, and a profile would have to repeat it as text. Move the password to a keyring, a file, a command or an environment variable, then export again.

# The plan can't be exported, because a setting of the repository is a reference rustic can't resolve.
# $key (text): the setting, as its path in the profile, such as repository.
error-profile-export-reference = { -brand-name } did not export the plan, because the repository's { $key } refers to something at run time, which a profile cannot say for that setting. Write the value itself in the configuration, then export again.

# The plan can't be exported, because the address of the repository holds a password or another secret.
# $key (text): the setting that holds it, repository or repo-hot.
error-profile-export-url-password = { -brand-name } did not export the plan, because the { $key } of the repository holds a password or another secret in its address, and a profile would have to repeat it as text. Move the credentials out of the address into the repository's options, which an export leaves out and names the environment variable for, then export again.

# The plan can't be exported, because one of its tags holds a comma.
# $tag (text): the tag.
# The comma is typed as it is: keep it a string literal.
error-profile-export-tag-comma = { -brand-name } did not export the plan, because its tag { $tag } holds a comma ({ "," }), which rustic reads as two tags. Rename the tag without the comma, then export again.

# An export wrote the repository's first location only, because a rustic profile has no fallback.
# $count (count): how many further locations it left out.
warning-profile-locations-not-exported = { $count ->
    [one] The profile points at the repository's first location only: { $count } further location was left out, because rustic has no fallback.
   *[other] The profile points at the repository's first location only: { $count } further locations were left out, because rustic has no fallback.
  }

# The import left out a setting of the profile.
# $key (text): the setting, as its path in the profile, such as copy or backup.group-by.
warning-profile-key-ignored = { -brand-name } left out { $key } of the profile, because it has no place for it. Check that nothing depends on it.

# The profile prunes after its forget, and the repository now prunes from one place.
# `maintenance` and `local` are a setting and its value in the configuration, typed as they are: keep them string literals.
warning-profile-prune = Pruning will run from one place (the { -hub } or this { -machine }), not after every forget as the profile asked. The repository's { "maintenance" } setting is now { "local" }: change it if that is not what you want.

# The profile's environment table was left out.
# `[global.env]`, `password-env` and `${VAR}` are typed as they are: keep them string literals.
warning-profile-env-ignored = { -brand-name } left out the { "[global.env]" } of the profile, because it does not set the environment of a job. Reference a variable with { "password-env" } or { "${VAR}" } instead, or set it in the environment { -brand-name } runs in.

# The hooks the profile set for all its snapshot entries now run once per plan.
warning-profile-hooks-per-plan = The hooks the profile set for all its snapshot entries now run once per plan, around each plan's backup, rather than once around everything.

# A profile named by the profile's use-profiles was not found.
# $name (text): the name as the profile wrote it.
warning-profile-used-missing = The profile uses a profile called { $name }, which was not found, so { -brand-name } went on without it. Check the name, or add the file to rustic's profile folder, then import again.

# A profile previewed from its text uses another profile, which a preview never reads.
# $name (text): the name as the profile wrote it.
warning-profile-used-not-read = The profile uses a profile called { $name }, which a preview doesn't read, so this preview leaves out what it would add. Import the profile from its file to merge it.

# A secret written in the profile was kept as text in the configuration.
# $field (text): where the secret is, as its setting.
warning-inline-secret = The profile holds a secret in { $field }, which { -brand-name } kept as text in its configuration. Move it to a keyring, a file or an environment variable, and refer to that instead.

# A repository's secret is written as text in the configuration file.
# $field (text): the setting it is in, as the configuration names it, such as password or options.secret_access_key. Keep it as it is.
# $position (text): the place, from 2, of the further location whose setting it is, in the repository's list of locations; none for the repository's own setting.
# `${VAR}` and `${file:/path}` are references typed as they are: keep them string literals.
warning-config-inline-secret = { $position ->
    [none] The { $field } setting of this repository holds a secret written as text in the configuration file. Keep the secret outside the file and refer to it: a password can come from a keyring, a file, a command or an environment variable, and an option from a { "${VAR}" } or { "${file:/path}" } reference.
   *[other] The { $field } setting of location { $position } holds a secret written as text in the configuration file. Keep the secret outside the file and refer to it with a { "${VAR}" } or { "${file:/path}" } reference.
  }

# A repository's location holds a credential written as text: a password in a URL, as in user:password@host, or a credential in an rclone connection string.
# $field (text): the setting that holds the address, as the profile or the configuration names it, such as repository.repository or repo-hot. Keep it as it is.
# $kind (text): what the address is: rclone, for an rclone connection string, which rclone is started with in its arguments, or url for any other.
# $position (text): the place, from 2, of the further location whose setting it is, in the repository's list of locations; none for the repository's own setting.
# `${VAR}`, `${file:/path}` and `rclone:remote:path` are typed as they are: keep them string literals.
warning-location-secret = { $position ->
    [none] { $kind ->
        [rclone] The address in the { $field } setting holds a credential as text, so the configuration file keeps it as text too, and rclone is started with it in its arguments, where other users of this computer can see it. Set up the remote in rclone's own configuration file, with the credential there, and name it in the address instead, as in { "rclone:remote:path" }.
       *[other] The address in the { $field } setting holds a password as text, so the configuration file keeps it as text too. Put a { "${VAR}" } or { "${file:/path}" } reference where the password is, or give the password in the backend's own option instead.
    }
   *[other] { $kind ->
        [rclone] The address in the { $field } setting of location { $position } holds a credential as text, so the configuration file keeps it as text too, and rclone is started with it in its arguments, where other users of this computer can see it. Set up the remote in rclone's own configuration file, with the credential there, and name it in the address instead, as in { "rclone:remote:path" }.
       *[other] The address in the { $field } setting of location { $position } holds a password as text, so the configuration file keeps it as text too. Put a { "${VAR}" } or { "${file:/path}" } reference where the password is, or give the password in the backend's own option instead.
    }
  }

# A repository's rclone-command setting, the command line that starts rclone, has a credential typed after one of rclone's flags, as in --pass=…: the configuration file keeps it as text, and rclone is started with it in its arguments.
# $field (text): the setting, as the configuration names it, such as options.rclone-command. Keep it as it is.
# $flag (text): the flag the credential follows, such as --pass or --s3-secret-access-key. Keep it as it is.
# $position (text): the place, from 2, of the further location whose setting it is, in the repository's list of locations; none for the repository's own setting.
warning-rclone-command-secret = { $position ->
    [none] The { $field } setting of this repository gives { $flag } a credential written as text, so the configuration file keeps it as text too, and rclone is started with it in its arguments, where other users of this computer may see it. Take it out of the command and keep it in rclone's own configuration file instead.
   *[other] The { $field } setting of location { $position } gives { $flag } a credential written as text, so the configuration file keeps it as text too, and rclone is started with it in its arguments, where other users of this computer may see it. Take it out of the command and keep it in rclone's own configuration file instead.
  }

# A glob of a plan has a slash in the middle, so rustic matches it against the whole path from the root of the file system, and written from one of the plan's sources it matches nothing. An exclude glob (it starts with !) that matches nothing leaves nothing out; an include glob (no !) that matches nothing leaves out every file that no other glob includes.
# $glob (text): the glob as written, such as !.local/share/containers. Keep it as it is.
# $plan (text): the plan's ID. Keep it as it is.
# $absolute (text): the same glob written from the root, under the source it is for as the backup walks it (its links followed). Keep it as it is. The sender leaves it out when the plan has several sources and the glob's folders are under none of them or under more than one, and the program then supplies the text none.
warning-glob-never-matches = The glob { $glob } of the plan { $plan } matches nothing: rustic matches a glob with a slash in the middle against the whole path, from the root of the file system, not from the source. Starting with !, it leaves nothing out; without one, it leaves out every file no other glob includes. { $absolute ->
    [none] Write the whole path instead, starting with the folder of the source it belongs to.
   *[other] Write the whole path instead, as in { $absolute }.
  }

# One of the program's own tags was found on a snapshot entry and dropped.
# $tag (text): the tag.
warning-profile-tag-dropped = { -brand-name } dropped the tag { $tag } from a plan, because tags that start like that are its own. It adds them itself.

# An export left an option out of the profile because it is a reference.
# $option (text): the option's name.
# $variable (text): the environment variable to set instead.
warning-profile-option-left-out = The option { $option } was left out of the profile, because it is a reference that rustic cannot resolve. Set the environment variable { $variable } instead.

# An export of a plan with no retention has no keep option, and rustic's forget refuses to run without one.
# `keep-*`, `forget` and `rustic forget` are what a person types, typed as they are: keep them string literals.
warning-profile-retention-empty = The plan keeps every snapshot, so the profile has no { "keep-*" } option, and rustic's { "forget" } refuses to run until one is set. { -brand-name } never forgets from this plan. Add a { "keep-*" } option to the profile before you run { "rustic forget" } on it.

# An import added its plans to a repository the configuration already had at the profile's location, and kept one of that repository's settings, which the profile set otherwise.
# $repository (text): the repository's name in the configuration.
# $setting (text): the setting, as the configuration names it: password, maintenance, group-by, options, options-hot, options-cold or hooks. Keep it as it is.
warning-profile-setting-kept = The repository { $repository } was already configured, so the profile's plans were added to it, and it kept its own { $setting }: the profile sets it otherwise. Change { $setting } in the configuration if the profile's is the one you want.

# An export wrote a profile that reads the repository's password from the keyring with a program that is not on this computer's PATH.
# $program (text): the program: secret-tool, or security on macOS. Keep it as it is.
# `secret-tool`, `libsecret`, `libsecret-tools` and `PATH` are what a person types, typed as they are: keep them string literals.
warning-profile-keyring-command-missing = { $program ->
    [secret-tool] The profile reads the repository's password with { "secret-tool" }, which is not on this computer's { "PATH" }, so rustic cannot read the password here. Install it where the profile will run: it comes in the { "libsecret" } package on Fedora, and in { "libsecret-tools" } on Debian and Ubuntu.
   *[other] The profile reads the repository's password with { $program }, which is not on this computer's { "PATH" }, so rustic cannot read the password here. Run the profile where { $program } is on the { "PATH" }.
  }

# An export for an AI agent or an API token left a command out of the profile: the password's command or a list of hooks, which a person wrote and which may hold a token.
# $key (text): the command's place in the profile, such as repository.password-command or global.hooks.run-before. Keep it as it is.
warning-profile-command-left-out = The command at { $key } was left out of the profile, because this export may be read by an AI agent or another program. To have it, export the plan from the web UI or the command line.

# An import made a command runnable: a hook, the password's command, or an option rustic runs as a command.
# $key (text): where the configuration keeps it, such as hooks.run-before or repositories.nas.password-command. Keep it as it is.
# $program (text): the program the command starts, such as curl.
warning-profile-command-imported = The import added a command at { $key } that runs { $program }.

# An import left the profile's global hooks out, because the configuration already had plans or repositories.
warning-profile-global-hooks-left-out = The profile's global hooks were left out, because they would also run around the plans and repositories the configuration already has. To have them, add them to this { -machine }'s hooks yourself.

# An import added a plan with no schedule, as a rustic profile has none, so it runs only when someone starts it. The schedule line is what a person types in config.toml: keep it as it is.
# $plan (text): the plan's ID, such as home.
warning-profile-plan-unscheduled = The plan { $plan } has no schedule, so it runs only when you start it. Give it one on the Plans page, or with a line such as { "schedule = { cron = \"0 * * * *\" }" } in its entry in { "config.toml" }.


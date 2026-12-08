# The request named a host the daemon does not answer for.
# `localhost`, `127.0.0.1` and `--allowed-host` are typed as they are: keep them string literals.
error-host-not-allowed = { -brand-name } refused this request because it names a host that { -brand-name } does not answer for. Open { -brand-name } at { "localhost" } or { "127.0.0.1" }, or allow the host with { "--allowed-host" }.

error-origin-not-allowed = { -brand-name } refused this request because it came from a different site. Open { -brand-name } at its own address and try again.

# A request that changes something was not sent as JSON.
# `Content-Type: application/json` is a header, typed as it is: keep it a string literal.
error-json-required = { -brand-name } refused this request because it was not sent as JSON. Send a request that changes anything with the header { "Content-Type: application/json" }.

# The session was started by the trusted reverse proxy, not with the admin password, and it asked to make an API token. A token works without the proxy, so only a session signed in with the admin password may make one. Nothing was made.
error-password-sign-in-required = A session your reverse proxy signed in can't make an { -api-token }, since the token would work without the proxy. Open { -brand-name } at its own address, not through the proxy, sign in with the admin password there, and make the token again.

# Sign-in is on and the request carries no live session: it was never signed in, or its session ended (unused for 12 hours, 30 days old, signed out, or the admin password was set anew). A program, such as an MCP client, gets it too when it sends no API token.
error-sign-in-required = Sign in to { -brand-name } with the admin password to go on. A program goes on with an { -api-token } instead, such as one { "ladderback mcp" } reads from the file { "--token-file" } names. A session ends after 12 hours unused, after 30 days, and when the admin password is set again.

# The password given at sign-in is not the admin password.
error-sign-in-failed = That is not the admin password. Check it and try again.

# A sign-in came too soon after failed ones from the same address, so the password was not checked.
# $seconds (count): how many seconds are left to wait.
error-sign-in-wait = { $seconds ->
    [one] Wait 1 second before signing in again: sign-ins from this address failed, so the password was not checked.
   *[other] Wait { $seconds } seconds before signing in again: sign-ins from this address failed, so the password was not checked.
  }

# A changed request of a signed-in browser didn't carry its session's token, which keeps other sites from sending requests in its name.
error-csrf-token-invalid = { -brand-name } refused this request because it did not carry the token of its session. Reload the page and try again.

# The admin password could not be checked, or no session could be started, so nobody was signed in.
# $detail (text): the platform's message. It is shown as it came.
error-sign-in-unavailable = { -brand-name } could not check the admin password, so nobody was signed in. Check the admin password file in the data folder, or set the password again with { "ladderback set-password" }.
    .with-detail = { -brand-name } could not check the admin password ({ $detail }), so nobody was signed in. Check the admin password file in the data folder, or set the password again with { "ladderback set-password" }.

# A program's API token is unknown, revoked, of an admin password set since, or has a wrong secret. It counted as a failed sign-in.
error-api-token-invalid = { -brand-name } doesn't know this { -api-token }: it may have been revoked, or the admin password set again. Create a new token in { -brand-name }'s Settings and give it to the program in place of this one; { "ladderback mcp" } reads it from the file { "--token-file" } names.

# A good API token was sent to a route its permissions don't open.
# $permission (text): what the route needs, one of { "backups" }, { "backup-runs" }, { "previews" }, { "configuration" }, { "snapshot-contents" }, { "daemon-log" }, { "repository-check" } or { "session" }.
error-api-token-permission = { $permission ->
    [session] This { -api-token } can't do that: only a browser signed in to { -brand-name } can, never a program with a token.
    [backups] This { -api-token } can't do that: it needs the permission Backups, to see plans, repositories, snapshots, operations and status. Add it to the token in { -brand-name }'s Settings.
    [backup-runs] This { -api-token } can't do that: it needs the permission Backup runs, to start and cancel backups. Add it to the token in { -brand-name }'s Settings.
    [previews] This { -api-token } can't do that: it needs the permission Previews, to see what forget or an import would do. Add it to the token in { -brand-name }'s Settings.
    [configuration] This { -api-token } can't do that: it needs the permission Configuration, to propose configuration changes. Add it to the token in { -brand-name }'s Settings.
    [snapshot-contents] This { -api-token } can't do that: it needs the permission Snapshot contents, to see file and folder names inside snapshots. Add it to the token in { -brand-name }'s Settings.
    [daemon-log] This { -api-token } can't do that: it needs the permission Daemon log, to read { -brand-name }'s log. Add it to the token in { -brand-name }'s Settings.
    [repository-check] This { -api-token } can't do that: it needs the permission Repository check, to start a repository check. Add it to the token in { -brand-name }'s Settings.
   *[other] This { -api-token } can't do that: it needs a permission it doesn't have. Add it to the token in { -brand-name }'s Settings.
  }

# An AI agent without an API token asked for something that what AI agents may do without a token, the configuration's [without-token] table, doesn't allow, or for something only a person's browser may do.
# $permission (text): the permission it needs, one of { "backups" }, { "backup-runs" }, { "previews" }, { "configuration" }, { "snapshot-contents" }, { "daemon-log" } or { "repository-check" }; or { "session" } for what only a browser may do.
error-without-token-permission = { $permission ->
    [session] AI agents can't do that: only a person using { -brand-name } in a browser can.
    [backups] AI agents without a token may not see plans, repositories, snapshots, operations or status here: that needs the permission Backups. A person can allow it in the table { "[without-token]" } of { -brand-name }'s configuration file, or give the agent an { -api-token } that has it.
    [backup-runs] AI agents without a token may not start or cancel backups here: that needs the permission Backup runs. A person can allow it in the table { "[without-token]" } of { -brand-name }'s configuration file, or give the agent an { -api-token } that has it.
    [previews] AI agents without a token may not preview what forget or an import would do here: that needs the permission Previews. A person can allow it in the table { "[without-token]" } of { -brand-name }'s configuration file, or give the agent an { -api-token } that has it.
    [configuration] AI agents without a token may not propose configuration changes here: that needs the permission Configuration. A person can allow it in the table { "[without-token]" } of { -brand-name }'s configuration file, or give the agent an { -api-token } that has it.
    [snapshot-contents] AI agents without a token may not see file and folder names inside snapshots here: that needs the permission Snapshot contents. A person can allow it in the table { "[without-token]" } of { -brand-name }'s configuration file, or give the agent an { -api-token } that has it.
    [daemon-log] AI agents without a token may not read { -brand-name }'s log here: that needs the permission Daemon log. A person can allow it in the table { "[without-token]" } of { -brand-name }'s configuration file, or give the agent an { -api-token } that has it.
    [repository-check] AI agents without a token may not start a repository check here: that needs the permission Repository check. A person can allow it in the table { "[without-token]" } of { -brand-name }'s configuration file, or give the agent an { -api-token } that has it.
   *[other] AI agents without a token may not do that here. A person can allow it in the table { "[without-token]" } of { -brand-name }'s configuration file, or give the agent an { -api-token } that has it.
  }

# The token routes were asked for while no admin password is set.
error-sign-in-off = Sign-in is off, so there are no { -api-token(form: "other") }. To turn sign-in on, run { "ladderback set-password" } and start { -brand-name } again.

# A restart was asked for in Settings, but no service manager runs Ladderback, so nothing would start it again once it stopped.
error-restart-unavailable = { -brand-name } can't restart from here: no service manager runs it, so nothing would start it again. Install it as a service with { "ladderback install-service" }, or stop it and start it again yourself.

# Maintenance was asked for while a restart waits for the running operations to finish; the daemon starts no new operation until it restarts.
error-restart-pending = { -brand-name } is waiting to restart once the running operations finish, so it starts no maintenance now. Run it again once { -brand-name } is back, or cancel the restart in Settings.

# An API token's label is empty, blank, holds a control character, or is too long.
# $max (count): the most characters a label may have.
error-api-token-label = Give the token a label of 1 to { $max } characters, so you can tell it from the others.

# An API token was asked for with no permission.
error-api-token-no-permission = Choose at least one permission for the token: what the program may do.

# As many API tokens as are allowed are kept already.
# $limit (count): the most tokens kept.
error-api-token-limit = { -brand-name } keeps at most { $limit } { -api-token(form: "other") }. Revoke one you no longer use, then create the new one.

# The API token to revoke is not kept, as when it was revoked already.
# $token (text): the token's ID.
error-api-token-unknown = No { -api-token } { $token } is kept: it may have been revoked already. Reload the page to see the tokens kept now.

# The API tokens could not be read or kept.
error-api-tokens-unavailable = { -brand-name } could not read or keep its { -api-token(form: "other") }. Its log says why; check the data folder and try again.

# A new admin password, set in Settings, is shorter than the rule allows, so it was not set.
# $min (count): the fewest characters an admin password may have.
error-admin-password-too-short = { $min ->
    [one] Choose a new password of at least 1 character.
   *[other] Choose a new password of at least { $min } characters.
  }

# A new admin password, set in Settings, is longer than the rule allows, so it was not set.
# $max (count): the most bytes an admin password may hold.
error-admin-password-too-long = { $max ->
    [one] Choose a shorter new password: it may hold at most 1 byte.
   *[other] Choose a shorter new password: it may hold at most { $max } bytes.
  }

# Changing the admin password needs the current one, and what was typed is not it. It counted as a failed sign-in.
error-current-password-wrong = That is not the current admin password. Check it and try again.

# The admin password could not be checked or kept, so it was not set.
error-admin-password-unavailable = { -brand-name } could not check or keep the admin password, so it was not set. Its log says why; check the data folder and try again.

# The database could not keep or forget sessions: a sign-in started none, the session length was not changed, or a sign-out ended its sessions only in the running daemon. Shown wherever that can happen, the sign-in form included, so its last sentence speaks of any session signed out, not of the request that was refused.
error-sessions-unavailable = { -brand-name } could not keep or forget sessions in its database. Its log says why; check the data folder and try again. Any session you signed out has ended all the same, while { -brand-name } runs.

# `ladderback mcp --connect` got no answer from the daemon's API.
error-daemon-unreachable = No { -brand-name } answered at the address { "ladderback mcp" } connects to. Check that the daemon is running and that { "--connect" } names its address.

# `ladderback mcp --connect` sent a request that changes something, and its answer was lost on the way back.
error-daemon-answer-lost = The request was sent to { -brand-name }, but no answer came back, so whether it took effect is unknown. It wasn't sent again: list the operations to see whether it did.

# `ladderback mcp --connect` read an answer from the daemon larger than the most it reads, and left it unread.
# $limit (bytes): the most it reads, as a size such as 8 MiB.
# $operation (text): the ID of the operation whose detail was too large. The sender leaves it out for any other answer, a list of snapshots for one, and the program then supplies the text none.
error-daemon-answer-too-large = { $operation ->
    [none] { -brand-name } answered with more than { $limit }, the most { "ladderback mcp" } reads, so the answer was left unread.
   *[other] { -brand-name } answered with more than { $limit }, the most { "ladderback mcp" } reads, so operation { $operation } was left unread. An operation with that many warnings can be read in the web UI.
  }

# The configuration file could not be read or written.
# $file (text): the path of the configuration file. It is shown as it is.
# $detail (text): the platform's message. It is shown as it came.
error-config-unavailable = { -brand-name } could not read or write its configuration file { $file }. Check that the file and its folder exist and that the user { -brand-name } runs as may read and write them, then try again.
    .with-detail = { -brand-name } could not read or write its configuration file { $file } ({ $detail }). Check that the file and its folder exist and that the user { -brand-name } runs as may read and write them, then try again.

# The configuration file is larger than any configuration needs, so it was not read.
# $file (text): the path of the configuration file. It is shown as it is.
# $limit (bytes): the largest size { -brand-name } reads, as a size such as 1 MiB.
error-config-too-large = { -brand-name } did not read its configuration file { $file }, because it is larger than { $limit }. A configuration is far smaller, so check that the file is the right one, and cut it down.

# The configuration file is not a valid configuration.
# $file (text): the path of the configuration file. It is shown as it is.
# $line (text): the line of the file where the problem was found. The sender leaves it out when none is known, and the program then supplies the text none.
# $detail (text): which setting is wrong and why. It is shown as it came, in English.
error-config-invalid = { $line ->
    [none] { -brand-name } did not accept its configuration file { $file }. Correct the file, then try again.
   *[other] { -brand-name } did not accept its configuration file { $file }: the problem is at line { $line }. Correct the file, then try again.
  }
    .with-detail = { $line ->
        [none] { -brand-name } did not accept its configuration file { $file } ({ $detail }). Correct the file, then try again.
       *[other] { -brand-name } did not accept its configuration file { $file } (line { $line }: { $detail }). Correct the file, then try again.
      }

# The configuration file does not say which version of the format it is in.
# $file (text): the path of the configuration file. It is shown as it is.
error-config-schema-missing = { -brand-name } did not read its configuration file { $file }, because the file does not say which version of the format it is in. Add the schema version the file was written for, or restore the file from a backup.

# The configuration file is in a newer version of the format than this build reads.
# $file (text): the path of the configuration file. It is shown as it is.
# $found (text): the version of the format the file is in.
# $supported (text): the newest version of the format this version of { -brand-name } reads.
error-config-schema-newer = { -brand-name } did not read its configuration file { $file }, because the file is in version { $found } of the format and this version of { -brand-name } reads up to version { $supported }. Update { -brand-name }, or restore an older copy of the file.

# An error this version of the program has no message for, such as one from a machine running a newer version.
# $detail (text): the sender's own message. It is shown as it came.
error-unknown = An unexpected error occurred.
    .with-detail = An unexpected error occurred: { $detail }


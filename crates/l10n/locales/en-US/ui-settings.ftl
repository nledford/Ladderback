## The Settings page (§4.4): the API tokens, which let a program other than a
## browser use Ladderback while sign-in is on (§10.1).

# The Settings page's title, as the browser's tab and history show it.
ui-settings-title = Settings – { -brand-name }

# The Settings page's heading: its one main heading.
ui-settings-heading = Settings

# Settings, while sign-in is off: an admin password has been set since Ladderback started, by `ladderback set-password` or in the Admin password tab. Sign-in is decided only when Ladderback starts, so it stays off until a restart, which the Restart Ladderback tab of the same page does where a service manager runs Ladderback. "Restart Ladderback" is that tab's name, as `ui-restart-heading` words it.
ui-admin-password-waiting = Admin password set. Restart { -brand-name } to turn sign-in on. The Restart { -brand-name } tab does it where a service manager runs { -brand-name }.

# Settings, while sign-in is off: an admin password file has appeared that Ladderback can't read or check, so it would refuse to start with it. The password can be set again in the Admin password tab of the same page, named as `ui-admin-password-heading` words it, or at a terminal. `ladderback set-password` is typed as it is: keep it a string literal.
ui-admin-password-damaged = The admin password file is damaged, so { -brand-name } would not start with it. Set the password again in the Admin password tab, or at a terminal with { "ladderback set-password" }.

# The heading of the section of Settings that restarts Ladderback.
ui-restart-heading = Restart { -brand-name }

# What that section says when a restart is offered: what a restart is for. The Admin password tab is the tab of the same page, named as `ui-admin-password-heading` words it.
ui-restart-body = A restart applies what { -brand-name } reads only when it starts, such as an admin password set in the Admin password tab. { -brand-name } stops in order, and its service manager starts it again.

# What that section says in place of the button when no service manager runs Ladderback.
ui-restart-unavailable = No service manager runs { -brand-name }, so nothing would start it again after a restart. To restart it from here, install it as a service with { "ladderback install-service" }.

# The button that asks before Ladderback restarts.
ui-restart-button = Restart { -brand-name }

# The title of the dialog that asks before Ladderback restarts.
ui-restart-title = Restart { -brand-name }?

# What that dialog says about the operations running now, and the two choices it offers when some are: a restart once they finish, which starts no new operation meanwhile, or a restart now, which stops them as any stop of Ladderback does.
# $running (count): how many operations are running.
ui-restart-running = { $running ->
        [0] No operation is running.
        [one] One operation is running. Restart once it finishes, and { -brand-name } starts no new operation meanwhile. Or restart now: that stops it, as any stop of { -brand-name } does, and its history says the shutdown interrupted it.
       *[other] { $running } operations are running. Restart once they finish, and { -brand-name } starts no new operation meanwhile. Or restart now: that stops them, as any stop of { -brand-name } does, and their history says the shutdown interrupted them.
    }

# What that dialog says after the running operations: what becomes of queued ones. A queued backup waits and runs after the restart; a maintenance run still waiting for its turn ends, and its history says Ladderback stopped before it ended.
ui-restart-queued = Queued backups wait, and run once { -brand-name } is back. A maintenance run still waiting for its turn ends, and its history says { -brand-name } stopped before it ended.

# The button of that dialog that restarts Ladderback.
ui-restart-confirm = Restart

# The button of that dialog, while operations are running, that restarts Ladderback once they finish.
# $running (count): how many operations are running.
ui-restart-when-finished = { $running ->
        [one] Restart once it finishes
       *[other] Restart once they finish
    }

# The button of that dialog, while operations are running, that restarts Ladderback at once, stopping them.
ui-restart-now = Restart now

# What the restart section of Settings says while a restart waits for the running operations to finish.
ui-restart-pending = { -brand-name } restarts once the running operations finish, and starts no new operation meanwhile.

# The button of that section that cancels a restart that waits, so the queued operations start again.
ui-restart-cancel = Cancel restart

# Said in that dialog while the request to restart is on its way.
ui-restart-asking = Asking { -brand-name } to restart…

# Shown and announced once Ladderback has begun to restart, while the page waits for it to answer again.
ui-restarting = { -brand-name } is restarting. This page reloads once it answers again.

# Shown when Ladderback hasn't answered a minute after the restart began.
ui-restart-not-back = { -brand-name } hasn't answered for a minute since it began to restart. Check its service: { "systemctl --user status ladderback" } on Linux, or its log, { "~/Library/Logs/ladderback.log" }, on macOS.

# The heading of the section of Settings that sets the admin password, or changes it while sign-in is on.
ui-admin-password-heading = Admin password

# What that section says while sign-in is off: no admin password is in use yet. Sign-in is decided only when Ladderback starts.
ui-admin-password-off-body = There is no admin password yet. Once it is set, sign-in protects { -brand-name }: the web UI asks for the password, and only a signed-in browser or an { -api-token } can use { -brand-name }. Sign-in turns on when { -brand-name } next starts.

# What that section says while sign-in is on.
ui-admin-password-on-body = Changing the admin password signs out every browser, this one included, and revokes every { -api-token }.

# The label of the field for the admin password as it is now, asked for while sign-in is on.
ui-admin-password-current-label = Current password

# The hint under that field.
ui-admin-password-current-hint = The admin password you signed in with.

# The label of the field for the new admin password.
ui-admin-password-new-label = New password

# The hint under that field.
# $min (number): the fewest characters an admin password may have.
ui-admin-password-new-hint = { $min ->
    [one] At least 1 character.
   *[other] At least { $min } characters.
  }

# The label of the field where the new admin password is typed a second time.
ui-admin-password-again-label = New password again

# The hint under that field.
ui-admin-password-again-hint = Type the new password once more, so a typing mistake can't lock you out.

# The button that sets the admin password while sign-in is off.
ui-admin-password-set = Set the admin password

# The button that changes the admin password while sign-in is on.
ui-admin-password-change = Change the admin password

# Said while the daemon sets the admin password.
ui-admin-password-saving = Setting the admin password…

# The heading of the list of what is wrong with the form, which takes focus when the form is refused.
# $count (number): how many problems the list names.
ui-admin-password-problems = { $count ->
    [one] There is { $count } problem with the form
   *[other] There are { $count } problems with the form
  }

# Shown when the form is sent without the current password, in the error summary and under the field.
ui-admin-password-current-required = Enter the current admin password.

# Shown when the form is sent without a new password.
ui-admin-password-new-required = Enter a new password.

# Shown when the two new passwords typed differ.
ui-admin-password-mismatch = The two new passwords differ. Type the same password in both fields.

# Shown on the sign-in page once the admin password has been changed in Settings, which signed every browser out.
ui-admin-password-changed = Admin password changed. Sign in with the new password.

# The heading of the section of Settings that chooses the language the web UI is shown in.
ui-language-heading = Language

# The legend of the choice of the web UI's language. Each choice after the first is a language named in itself (ui-language-name), as its readers write it.
ui-language-legend = Show { -brand-name } in

# The description under that legend. The choice is kept in this browser alone, not by the daemon. Saving loads the page again, which drops anything else Settings is showing, such as a new API token's secret, so the hint says so.
ui-language-hint = Kept in this browser. Saving reloads the page, which clears anything else Settings is showing. With the browser's languages, { -brand-name } uses the first of them it offers, and American English if it offers none.

# The first choice of the web UI's language: no language of its own, but the languages the browser's settings list, best first. The one chosen until another is.
ui-language-browser = The browser's languages

# The name of this catalog's language, written in that language as its readers write it, as the choice of language in Settings shows it: "English", "日本語", "Deutsch".
ui-language-name = English

# The button that keeps the language chosen in this browser, then shows the page again in it.
ui-language-save = Save the language

# Shown when the browser refused to keep the language chosen: its settings, or a private window, may let a site keep nothing.
ui-language-not-kept = This browser didn't keep the language. Its settings may stop sites from keeping anything.

# The heading of the section of Settings that chooses how wide each page's content is.
ui-page-width-heading = Page width

# The legend of the choice of how wide each page's content is: Narrow (ui-page-width-narrow) or Full width (ui-page-width-full).
ui-page-width-legend = Width of each page

# The description under that legend. The choice is kept in this browser alone, not by the daemon, and takes effect as soon as it is chosen, with no button. In Full width the tables use the window's width, while paragraphs and forms stay about 70 characters wide.
ui-page-width-hint = Kept in this browser, and applied as soon as it's chosen. Full width lets tables use the whole window, while paragraphs and forms keep a readable line length.

# The first choice of the page's width, the one chosen until another is: the content stays at a fixed width, centered in a wide window.
ui-page-width-narrow = Narrow

# The second choice of the page's width: the content uses the window's whole width.
ui-page-width-full = Full width

# Shown when the browser refused to keep the page width chosen: its settings, or a private window, may let a site keep nothing. The page keeps the width it had.
ui-page-width-not-kept = This browser didn't keep the page width, so the page stays as it was. Its settings may stop sites from keeping anything.

# The heading of the section of Settings about signing in: how long a session lasts, and signing out every browser at once.
ui-signing-in-heading = Signing in

# What that section says while sign-in is off, in place of its choice and its button.
ui-signing-in-off-body = Stay signed in for applies once sign-in is on, and so does Sign out everywhere.

# The legend of the choice of how long every session lasts after its sign-in (the session length).
ui-session-length-legend = Stay signed in for

# The description under that legend.
ui-session-length-hint = How long a browser stays signed in after it signs in, however much it is used. A shorter choice also signs out the browsers that signed in longer ago, this one included. Until I close the browser ends a session when the browser closes, or after 12 hours unused.

# A choice of the session length: the session ends when the browser closes, or after 12 hours unused.
ui-session-length-until-browser-closes = Until I close the browser

# A choice of the session length.
ui-session-length-7-days = 7 days

# A choice of the session length, the one chosen until the admin chooses another.
ui-session-length-30-days = 30 days

# A choice of the session length.
ui-session-length-90-days = 90 days

# A choice of the session length.
ui-session-length-1-year = 1 year

# A choice of the session length: the session ends only at a sign-out, or after 12 hours unused without Keep me signed in.
ui-session-length-until-sign-out = Until I sign out

# The button that saves the session length chosen.
ui-session-length-save = Save the session length

# Said while the daemon saves the session length.
ui-session-length-saving = Saving the session length…

# Shown and said once the daemon has saved the session length.
ui-session-length-saved = Saved. Stay signed in for now applies to every session, the ones already open included.

# What the section says about the button below it.
ui-sign-out-everywhere-body = Sign out everywhere ends the session of every browser signed in to { -brand-name }, this one included. { -api-token(form: "other") } keep working.

# The button that asks before every browser's session is ended.
ui-sign-out-everywhere = Sign out everywhere

# The title of the dialog that asks before every browser's session is ended.
ui-sign-out-everywhere-title = Sign out everywhere?

# What that dialog says.
ui-sign-out-everywhere-confirm-body = Every browser signed in to { -brand-name }, this one included, is signed out and has to sign in again. { -api-token(form: "other") } keep working.

# The dialog's button that ends every browser's session. Cancel comes first.
ui-sign-out-everywhere-confirm = Sign out every browser

# Said in the dialog while the daemon ends every session.
ui-sign-out-everywhere-working = Signing out every browser…

# The heading of the section of Settings that lists the API tokens and creates them. It names the table of tokens too.
ui-api-tokens-heading = { -api-token(form: "other") }

# What that section says above the list.
ui-api-tokens-body = An { -api-token } lets a program other than a browser, such as MCP connect mode, use { -brand-name } while sign-in is on. It can do only what its permissions allow, and it works until you revoke it or set a new admin password.

# Shown in place of the list when no token is kept.
ui-api-tokens-none = No { -api-token(form: "other") } yet.

# The header of the column of each token's label, which names its row.
ui-api-tokens-column-label = Label

# The header of the column that lists what each API token may do.
ui-api-tokens-column-permissions = Permissions

# The header of the column of when each token was created.
ui-api-tokens-column-created = Created

# The header of the column of when a program last used each token.
ui-api-tokens-column-last-used = Last used

# A permission's name: the legend of its group of choices, in the API token form and in the AI agents tab.
# $permission (text): the permission, as a code: backups, backup-runs, previews, configuration, snapshot-contents, daemon-log or repository-check.
ui-permission = { $permission ->
    [backups] Backups
    [backup-runs] Backup runs
    [previews] Previews
    [configuration] Configuration
    [snapshot-contents] Snapshot contents
    [daemon-log] Daemon log
   *[repository-check] Repository check
  }

# The hint under a permission's name: what it opens, in plain words.
# $permission (text): the permission, as a code: backups, backup-runs, previews, configuration, snapshot-contents, daemon-log or repository-check.
ui-permission-hint = { $permission ->
    [backups] See plans, every { -repository }, the list of { -snapshot(form: "other") }, operations and their progress, and status. Not the files inside a { -snapshot }, and not the daemon's log: each is a permission of its own.
    [backup-runs] Start a plan's backup, cancel a backup, and test a saved { -repository }. On its own it shows nothing, so a scheduler can start backups without reading anything.
    [previews] Ask what forgetting or pruning { -snapshot(form: "other") }, checking a { -repository }, adopting { -snapshot(form: "other") } into another plan or importing a profile would do, without doing it.
    [configuration] Propose changes to plans for you to approve on the Pending changes page, and try a plan in a dry run.
    [snapshot-contents] See the names of the files and folders inside { -snapshot(form: "other") }, and those a warning or a failure names.
    [daemon-log] Read { -brand-name }'s log, which can name your files and folders.
   *[repository-check] Start a check of a { -repository }. Nothing offers this yet: it is here so that what you allow today allows no check a later version adds.
  }

# A choice in a permission's group: no access, or the one level the permission has.
# $level (text): none, read, start-and-cancel, preview, propose or run.
ui-permission-level = { $level ->
    [none] No access
    [read] Read
    [start-and-cancel] Start and cancel
    [preview] Preview
    [propose] Propose
   *[run] Run
  }

# How an API token's row lists a permission it holds: the permission's name and its level.
# $permission (text): the permission, as a code: backups, backup-runs, previews, configuration, snapshot-contents, daemon-log or repository-check.
ui-permission-granted = { $permission ->
    [backups] Backups: Read
    [backup-runs] Backup runs: Start and cancel
    [previews] Previews: Preview
    [configuration] Configuration: Propose
    [snapshot-contents] Snapshot contents: Read
    [daemon-log] Daemon log: Read
   *[repository-check] Repository check: Run
  }

# The legend of the permissions of the API token form, around one group per permission.
ui-api-token-permissions-legend = Permissions

# The hint under the legend of the token form's permissions.
ui-api-token-permissions-hint = What a program with this token may do. Give it only what its job needs, and at least one permission.

# The button on an API token's row that opens the dialog that changes its permissions, named for the token.
# $label (text): the token's label.
ui-api-token-change = Change permissions of token { $label }

# The title of the dialog that changes an API token's permissions.
# $label (text): the token's label.
ui-api-token-change-title = Permissions of token { $label }

# What the dialog that changes an API token's permissions says, above its groups.
ui-api-token-change-body = A program that uses this token may do only what you choose here, from its next request on. Saving takes the admin password.

# The button that saves an API token's new permissions.
ui-api-token-change-confirm = Save the permissions

# What the save button says while the change is sent.
ui-api-token-changing = Saving the permissions…

# What is announced once an API token's permissions are changed.
# $label (text): the token's label.
ui-api-token-changed = Token { $label } has its new permissions.

# The name of the Settings tab of what AI agents may do without an API token.
ui-ai-agents-tab = AI agents

# The heading of the AI agents tab.
ui-ai-agents-heading = What AI agents may do without a token

# What the AI agents tab says first: what its permissions limit.
ui-ai-agents-body = These permissions limit what an AI agent may do through { "ladderback mcp" } when it has no { -api-token }: in a session of its own, and when it connects to { -brand-name } while sign-in is off. An AI agent with a token may do what its token allows.

# What the AI agents tab says with sign-in off.
ui-ai-agents-sign-in-off = Sign-in is off, so these permissions limit only { "ladderback mcp" }: any other program on this machine or your network may use { -brand-name } without asking. Set an admin password to turn sign-in on, and give each program a token of its own.

# The button that saves what AI agents may do without a token.
ui-ai-agents-save = Save what AI agents may do

# What the save button says while the change is sent.
ui-ai-agents-saving = Saving…

# What is announced once what AI agents may do without a token is saved.
ui-ai-agents-saved = AI agents without a token now have the permissions you chose.

# The Last used column of a token no program has used yet.
ui-api-token-never-used = Never

# The Last used column of a token: how long ago a program last used it, counted back from now on this computer's clock.
# $unit (text): which count follows: now (under a minute), minutes, hours or days.
# $count (number): how many minutes, hours or days, rounded down.
ui-api-token-last-used = { $unit ->
    [now] Less than a minute ago
    [minutes] { $count ->
        [one] { $count } minute ago
       *[other] { $count } minutes ago
      }
    [hours] { $count ->
        [one] { $count } hour ago
       *[other] { $count } hours ago
      }
   *[days] { $count ->
        [one] { $count } day ago
       *[other] { $count } days ago
      }
  }

# The button on a token's row that asks to revoke it, named for the token so a screen reader tells the rows' buttons apart.
# $label (text): the token's label.
ui-api-token-revoke = Revoke token { $label }

# The title of the dialog that asks before a token is revoked.
# $label (text): the token's label.
ui-api-token-revoke-title = Revoke token { $label }

# What that dialog says: what revoking does, and that it can't be undone.
ui-api-token-revoke-body = A program that uses this token is refused from then on, and the token can't be brought back. To let the program in again, create a new token and give it to the program.

# The button of that dialog that revokes the token.
ui-api-token-revoke-confirm = Revoke the token

# Said in that dialog while the daemon revokes the token.
ui-api-token-revoking = Revoking the token…

# Announced once a token is revoked.
# $label (text): the token's label.
ui-api-token-revoked = Token { $label } revoked.

# The heading of the form that creates a token.
ui-api-token-form-heading = Create an { -api-token }

# The label of the field of the token's label.
ui-api-token-label-label = Label

# The hint under that field.
# $max (number): the most characters a label may have.
ui-api-token-label-hint = Up to { $max } characters, so you can tell this token from the others: the program that uses it, for example.

# The button that creates the token.
ui-api-token-create = Create the token

# Said while the daemon creates the token.
ui-api-token-creating = Creating the token…

# The heading of the list of what is wrong with the form, which takes focus when the form is refused.
# $count (number): how many problems the list names.
ui-api-token-problems = { $count ->
    [one] There is { $count } problem with the form
   *[other] There are { $count } problems with the form
  }

# The title of the dialog that shows a new token's whole text, the only time it is shown.
ui-api-token-created-title = Copy the new { -api-token }

# What that dialog says: the token is shown this once, so it must be copied now.
# $label (text): the token's label.
ui-api-token-created-body = This is token { $label }. Copy it now and give it to the program that uses it: { -brand-name } doesn't keep the token itself, so it won't show it again. If it is lost, revoke it and create another.

# The label of the field that holds the new token's whole text, which can be selected and copied by hand.
ui-api-token-created-field = The new token

# The button that copies the new token to the clipboard.
ui-api-token-copy = Copy the token

# Said in the dialog once the token is on the clipboard.
ui-api-token-copied = Copied.

# Said in the dialog when the browser would not let the page write to the clipboard, as on a page not served over HTTPS or from this computer.
ui-api-token-copy-failed = The browser would not let the page copy it. Select the token in the field and copy it yourself.

## Settings' "Machines" tab, only on a hub (decision 121): the pairing token a
## person makes for another machine, confirmed by a step-up, shown once.

# The tab and the heading of the section of Settings that makes pairing tokens. The same word as the term -machine in its plural, written out because a heading starts with a capital letter.
ui-agents-heading = Machines

# What that section says above its form.
ui-agents-intro = To pair another { -machine } with this { -hub }, make a pairing token here and give it to { "ladderback pair" } on that { -machine }. A token works once, for a few minutes, and only for the address it names.

# A warning under that, shown only with sign-in off: a reverse proxy on the hub's own computer can make a request from anywhere look local, and with sign-in off the step-up is the hub key's ID, which anyone can read (decision 120).
ui-agents-proxy-sign-in = A { -hub } reached through a reverse proxy must turn sign-in on, by setting an admin password: a proxy on this computer can make a request from anywhere look as if it came from this computer, and with sign-in off anyone who can reach the proxy can then use { -brand-name } and make a pairing token.

# The link after that warning, to the guide's section on a hub behind a reverse proxy, on GitHub.
ui-agents-proxy-link = A { -hub } behind a reverse proxy, in the guide on GitHub

# The Machines tab's first button, where pairing a machine starts (decision 193): it moves focus to the form that makes a pairing token.
ui-agents-add-machine = Add a { -machine }

# The heading of the form that makes a pairing token.
ui-pairing-new-heading = Make a pairing token

# What the form says of the address and certificate it guessed from the page, in place of their fields, when the page is the hub's own https:// address. Change opens the fields.
# $address (text): the page's own address, which the token names.
ui-pairing-guess-pinned = The token names this page's address, { $address }, and pins the { -hub }'s own certificate.

# The same, when the token trusts a certificate authority's certificate, as for a proxy in front of the hub.
# $address (text): the page's own address, which the token names.
ui-pairing-guess-ca = The token names this page's address, { $address }, and trusts a certificate authority's certificate for it.

# The button after that sentence, which opens the fields of the address and the certificate in its place.
ui-pairing-change = Change

# The name a screen reader says for that button: it begins with the button's own words, Change.
ui-pairing-change-name = Change the address and certificate

# The label of the field of the address the other machine will reach this hub at.
ui-pairing-address-label = Address { -machine(form: "other") } will use

# The hint under that field. A name that keeps pointing at the hub, rather than an IP address, lets machines reach a hub rebuilt on another computer with no step on each (decision 186).
ui-pairing-address-hint = The address another { -machine } reaches this { -hub } at, as { "https://hub.example:9443" }. It goes into the token. Use a name you can point at the { -hub } wherever it runs, rather than an IP address: { -machine(form: "other") } then reach a rebuilt { -hub } there by themselves.

# Said under the address when it names this computer alone, as localhost or 127.0.0.1.
ui-pairing-warning-loopback = This address is loopback: only this computer can reach it, so another { -machine } can't use the token. Type the address other { -machine(form: "other") } reach this { -hub } at.

# Said under the address when it starts with http:// and isn't loopback.
ui-pairing-warning-plain = This address is plain { "http://" }, which a { -machine } refuses: its key would cross the network unprotected. Use the { "https://" } address.

# Says which certificate a token tells the other machine to trust, on a hub that serves no certificate of its own, as when its TLS key couldn't be served.
ui-pairing-certificate = The token trusts a certificate authority's certificate for this address, as the system of the other { -machine } does. This { -hub } serves no certificate of its own, so no token can pin one.

# Said in place of the certificate choice when the address starts with http://, which shows no certificate, so the token names none, on a hub that serves a certificate of its own. `http://` and `https://` are typed as they are: keep them string literals.
ui-pairing-certificate-none = This address starts with { "http://" }, so the connection isn't encrypted and the token names no certificate. The { -hub } key in the token still proves that what answers there is the { -hub }. To choose a certificate, type the { -hub }'s { "https://" } address.

# The same on a hub that serves no certificate of its own, as when its TLS key couldn't be served, so an https:// address offers no choice either. `http://` is typed as it is: keep it a string literal.
ui-pairing-certificate-none-unserved = This address starts with { "http://" }, so the connection isn't encrypted and the token names no certificate. The { -hub } key in the token still proves that what answers there is the { -hub }.

# The legend of the choice of the certificate a token tells the other machine to trust.
ui-pairing-certificate-legend = Certificate the token trusts

# Said under the certificate choice. `https://` is typed as it is: keep it a string literal.
ui-pairing-certificate-hint = The { -hub }'s own certificate needs no certificate authority: the token pins it, and the address starts with { "https://" }. Choose a certificate authority's when a proxy in front of the { -hub } serves the address.

# The choice of the hub's own certificate, which the token pins.
ui-pairing-certificate-own = The { -hub }'s own certificate

# What the dialog lists as the certificate a token trusts when it pins the hub's own.
ui-pairing-certificate-pinned = The token is pinned to the { -hub }'s own certificate

# The label of the field of how long the token works.
ui-pairing-life-label = Life in minutes

# The hint under that field.
ui-pairing-life-hint = From 5 to 1440 minutes. A token no { -machine } has used by then lapses.

# Said under the life field when what is typed isn't a whole number of minutes.
ui-pairing-life-invalid = Type the life as a whole number of minutes, from 5 to 1440.

# The label of the field a step-up with sign-in off asks for: the hub key's fingerprint, which the section shows, as the hub's terminal and the pairing token's dialog show it.
ui-pairing-key-fingerprint-label = Hub key fingerprint

# The hint under that field, which shows the fingerprint to type or paste.
ui-pairing-key-fingerprint-hint = To confirm, type or paste this { -hub } key's fingerprint:

# Said when the step-up is wrong: no token was made.
ui-pairing-step-up-failed = That isn't right, so no token was made. Try again.

# The button that makes the token.
ui-pairing-make = Make a pairing token

# The title of the dialog that shows a new pairing token, the only time it is shown.
ui-pairing-dialog-title = Copy the pairing token

# What that dialog says above the token.
ui-pairing-dialog-body = Give this token to { "ladderback pair" } on the other { -machine } before it lapses. It is shown only this once. Check there that the { -hub } key's fingerprint is the one below.

# The name of the fingerprint of the hub's key, as the dialog lists it.
ui-pairing-fingerprint = Hub key fingerprint

# The name of the address the token names, as the dialog lists it.
ui-pairing-address = Address

# The name of the certificate the token trusts, as the dialog lists it.
ui-pairing-certificate-label = Certificate

# What the dialog lists as the certificate the token trusts.
ui-pairing-certificate-ca = A certificate authority's certificate

# The name of when the token lapses, as the dialog lists it.
ui-pairing-lapses-label = Lapses

# When the token lapses, counted down while the dialog is open.
# $when (text): the time it lapses, in this computer's zone, or in UTC where the browser names no zone.
# $offset (text): the offset from UTC of the zone $when is written in, as -05:00.
# $minutes (number): the whole minutes left, rounded up.
ui-pairing-lapses = { $when } ({ $offset }), in { $minutes ->
    [one] { $minutes } minute
   *[other] { $minutes } minutes
  }

# The name of the token's text in the dialog.
ui-pairing-token = The pairing token

# The button that copies the token to the clipboard.
ui-pairing-copy = Copy the token

# Said in the dialog once the token is on the clipboard.
ui-pairing-copied = Copied.

# Said in the dialog when the browser would not let the page write to the clipboard.
ui-pairing-copy-failed = The browser would not let the page copy it. Select the token and copy it yourself.

# The button that cancels the token before any machine uses it.
ui-pairing-cancel = Cancel this token

# Said beside the dialog's Close button: closing keeps the token, which the tab lists under "Unused pairing tokens" (decision 193).
ui-pairing-close-note = Closing this dialog keeps the token until it lapses. To end it sooner, cancel it here, or revoke it under Unused pairing tokens.

# Said in the dialog in place of the token once it is canceled.
ui-pairing-canceled = The token is canceled. No { -machine } can use it.

# Said in the dialog in place of the token once it lapses.
# $when (text): the time it lapsed, in this computer's zone, or in UTC where the browser names no zone.
ui-pairing-lapsed = Lapsed at { $when }. Make a new token to pair a { -machine }.

# The button that closes the dialog once its token is canceled or lapsed, back to the form.
ui-pairing-make-new = Make a new token

# Said in the dialog in place of the token once a machine pairs with it (decision 193): the machine's key fingerprint, its Approve and Reject follow.
# $hostname (text): the machine's hostname.
# $when (text): when it paired, in this computer's zone, or in UTC where the browser names no zone.
ui-pairing-used = { $hostname } paired with this token at { $when }. Compare its key fingerprint below with the one { "ladderback pair" } shows on { $hostname }, then approve or reject it. If you didn't expect this { -machine }, reject it.

# The name of the group in the dialog of the machine that paired with its token, with its key fingerprint, Approve and Reject.
# $hostname (text): the machine's hostname.
ui-pairing-paired-name = { $hostname }, paired with this token

# What the dialog says once Reject is pressed, above "Reject <hostname>" and "Keep waiting".
# $hostname (text): the machine's hostname.
ui-pairing-reject-ask = Reject { $hostname }? It stops waiting and can't sync with this { -hub }, or pair with it again under its ID. It keeps backing up and runs no maintenance.

# The button that takes back a Reject in the dialog: the machine goes on waiting for approval.
ui-pairing-keep-waiting = Keep waiting

# Said in the dialog's group of the machine that paired with its token once the hub's list no longer shows it waiting, as when another page approved, rejected or removed it: its Approve and Reject then no longer act.
# $hostname (text): the machine's hostname.
ui-pairing-paired-gone = { $hostname } no longer waits for approval, so it can't be approved or rejected here.

# Said on the page when Cancel this token was pressed, the dialog was closed before the hub answered, and the hub canceled the token.
ui-pairing-closed-canceled = The unused pairing token was canceled.

# Said on the page when Cancel this token was pressed, the dialog was closed before the hub answered, and the hub refused or didn't answer the cancel.
ui-pairing-closed-not-canceled = The { -hub } couldn't cancel the unused pairing token, so it still works until it lapses.

# Said on the page when the hub refused or didn't answer the cancel of a closed dialog's token after the dialog showed a later one.
ui-pairing-earlier-not-canceled = The { -hub } couldn't cancel an earlier unused pairing token, so it still works until it lapses.

# Said when the hub didn't answer the page's request about a pairing token or the approval of a waiting machine, or answered with what isn't one.
ui-pairing-unanswered = The { -hub } didn't answer. Try again.

## Settings' "Machines" tab, only on a hub (decision 193): the unused pairing
## tokens, each by its token ID, and Revoke, which ends one at once.

# The heading of the table of the unused pairing tokens, which names that table.
ui-pairing-tokens-heading = Unused pairing tokens

# The column of a token's ID, the one the dialog and the hub's terminal name it by.
ui-pairing-tokens-id = Token ID

# The column of when a token was made.
ui-pairing-tokens-made = Made

# The column of when a token lapses.
ui-pairing-tokens-lapses = Lapses

# The column of a token's Revoke button.
ui-pairing-tokens-action = Action

# Shown in place of the table while the page reads the unused tokens.
ui-pairing-tokens-loading = Loading the unused pairing tokens…

# Shown in place of the table when no unused token is waiting.
ui-pairing-tokens-none = No unused pairing token is waiting for a { -machine }.

# Shown in place of the table when the hub didn't answer the page's request for its unused tokens.
ui-pairing-tokens-unreachable = The { -hub } didn't answer, so its unused pairing tokens can't be listed. The page asks again in a few seconds.

# The button that opens the review of revoking a token, and the review's button that revokes it.
# $id (text): the token's ID.
ui-pairing-token-revoke = Revoke token { $id }

# The title of the review of revoking a token.
# $id (text): the token's ID.
ui-pairing-token-revoke-title = Revoke token { $id }?

# What the review of revoking a token says first.
ui-pairing-token-revoke-body = A { -machine } that pairs with this token from now on is refused. To pair a { -machine } afterward, make a new token.

# Said in the review while the hub revokes the token, which holds the review still.
# $id (text): the token's ID.
ui-pairing-token-revoking = Revoking token { $id }…

# Said on the page once a token is revoked.
# $id (text): the token's ID.
ui-pairing-token-revoked = Token { $id } is revoked. No { -machine } can pair with it.

## Settings' "Machines" tab, only on a hub (decision 121): the machines
## waiting for approval, approved there after a review and a step-up, and the
## machines approved.

# The heading of the table of the machines waiting for approval, which names that table.
ui-machines-waiting-heading = Waiting for approval

# The heading of the table of the approved machines, which names that table.
ui-machines-approved-heading = Approved machines

# The header of the column of each machine's hostname.
ui-machines-hostname = Hostname

# The header of the column of each machine's ID, a UUID the machine keeps in its data folder.
ui-machines-agent-id = Machine ID

# The header of the column of each machine's key fingerprint, in full.
ui-machines-key = Key fingerprint

# The header of the column of how long each machine has waited for approval.
ui-machines-waited = Waiting

# The header of the column of a note on a machine, as when its hostname looks like another machine's, or the hub refused a second computer under its machine ID.
ui-machines-note = Note

# The header of the column of each waiting machine's Approve button.
ui-machines-action = Action

# The header of the column of how long ago each machine was approved.
ui-machines-approved-since = Approved

# How long a machine has waited for approval.
# $duration (duration): that length of time, such as 1 min 5 s.
ui-machines-waited-for = for { $duration }

# How long ago a machine was approved.
# $duration (duration): that length of time, such as 1 min 5 s.
ui-machines-approved-ago = { $duration } ago

# The name of a machine's key fingerprint, as its row and the review show it.
# $hostname (text): the machine's hostname.
ui-machines-fingerprint = { $hostname }'s key fingerprint

# The note on a waiting machine whose hostname looks like another machine's, as "demo-rnacbook" looks like "demo-macbook".
# $hostname (text): the other machine's hostname.
ui-machines-looks-like = Looks like { $hostname }

# The note on a machine that came back waiting by itself after this hub was rebuilt from its Recovery Kit (decision 185), with no pairing token. Kept short: it stands in a narrow column.
ui-machines-recovered = Back after the recovery

# The note on a machine waiting after the recovery whose hostname another machine of this hub has too, waiting or approved. Kept short: it stands in a narrow column.
ui-machines-shares-name = Shares its name

# The note on a machine waiting after the recovery under whose machine ID another machine waits with another key. Kept short: it stands in a narrow column.
ui-machines-shares-id = Shares its machine ID

# The note on a machine under whose machine ID the hub refused another computer that connected, as a copied data folder makes it do (decision 150): how long ago it last did, by the hub's clock, and that the machine's warning above the Machines tab's tables says what to do. Kept short: it stands in a narrow column.
# $hostname (text): the machine's hostname.
# $duration (duration): that length of time, such as 1 min 5 s.
ui-machines-second-computer = The { -hub } refused another computer as { $hostname } { $duration } ago. Its warning above the tables says what to do.

# The same note when the hub's times can't be read, so how long ago is unknown.
# $hostname (text): the machine's hostname.
ui-machines-second-computer-untimed = The { -hub } refused another computer as { $hostname }. Its warning above the tables says what to do.

# The note on a machine whose person said at its terminal (ladderback old-hub-gone) that the hub it left is gone for good, which ended its hold after leaving (#2078). The next hub shows it for up to 7 days and an hour after first hearing it. It is the person's word, not proof, so it says whose it is; both times are the machine's clock's.
# $hostname (text): the machine's hostname.
# $case (text): "named-ended" when the machine named the hub and the hold's end, "named" for the hub alone, "ended" for the end alone, "neither" otherwise.
# $at (instant): when the person said so, read in the viewer's zone.
# $hub (text): the old hub's key fingerprint; given only when $case is "named-ended" or "named".
# $until (instant): when the hold would have run out, read in the viewer's zone; given only when $case is "named-ended" or "ended".
ui-machines-old-hub-gone = { $case ->
        [named-ended] { $hostname } says its person said on { DATETIME($at, dateStyle: "medium", timeStyle: "short") } that its previous { -hub }, { $hub }, is gone for good and that no other { -machine } still maintains under that { -hub }'s leases, which ended a hold that would have run until { DATETIME($until, dateStyle: "medium", timeStyle: "short") }. Both times are by { $hostname }'s clock.
        [named] { $hostname } says its person said on { DATETIME($at, dateStyle: "medium", timeStyle: "short") } that its previous { -hub }, { $hub }, is gone for good and that no other { -machine } still maintains under that { -hub }'s leases, which ended a hold after leaving that couldn't be read. The time is by { $hostname }'s clock.
        [ended] { $hostname } says its person said on { DATETIME($at, dateStyle: "medium", timeStyle: "short") } that its previous { -hub } is gone for good and that no other { -machine } still maintains under that { -hub }'s leases, which ended a hold that would have run until { DATETIME($until, dateStyle: "medium", timeStyle: "short") }. Both times are by { $hostname }'s clock.
       *[neither] { $hostname } says its person said on { DATETIME($at, dateStyle: "medium", timeStyle: "short") } that its previous { -hub } is gone for good and that no other { -machine } still maintains under that { -hub }'s leases, which ended a hold after leaving that couldn't be read. The time is by { $hostname }'s clock.
    }

# The note on a machine that left its previous hub (ladderback unpair) and told this hub, the next it paired with, that its hold after leaving still runs (#2078). Until the hold ends, by this hub's clock, the hub doesn't maintain a repository the machine's reports to it named, nor any repository while the machine is approved and hasn't reported to it yet. Shown under the machine's row, waiting or approved.
# $hostname (text): the machine's hostname.
# $until (instant): when the hold ends, by this hub's clock, read in the viewer's zone.
ui-machines-held-after-leaving = { $hostname } left its previous { -hub } and is held after leaving until { DATETIME($until, dateStyle: "medium", timeStyle: "short") }, as that { -hub }'s other { -machine(form: "other") } may still maintain under its leases. Until then, this { -hub } doesn't maintain a { -repository } that { $hostname }'s reports to it have named, nor any while { $hostname } is approved and hasn't reported to it yet. The time is by this { -hub }'s clock.

# The warning above the Machines tab's tables, one for each such machine: that it stays until the command has run (only forgetting the computer the hub took clears it), then the two ways back, a new machine ID on the refused computer when it is the copy, or, when it should keep the ID, forgetting at the hub the computer it took. The command follows the colon, on its own line, as it is typed.
# $hostname (text): the machine's hostname.
ui-machines-second-computer-ways-back = The { -hub } refused another computer as { $hostname }. This warning stays until the command below has run, whichever way back is taken. If the refused computer is the copy, take a new machine ID on its start page, restart { -brand-name } and pair it again. If it should keep this ID, stop { -brand-name } on the computer the { -hub } took or give that one a new ID, then stop the { -hub }'s daemon and run this at the { -hub }'s terminal:

# Said politely when a read of the list, while the Machines tab is open, brings in a refusal the page didn't show, or when the tab's live updates resume after one came: the warning it brings is no live region, so this tells a screen reader of it.
# $hostname (text): the machine's hostname.
ui-machines-second-computer-said = The { -hub } refused another computer as { $hostname }. Its warning is above the tables.

# The button that opens the review of approving a waiting machine, and the review's button that approves it.
# $hostname (text): the machine's hostname.
ui-machines-approve = Approve { $hostname }

# The Approve button of a machine whose name or machine ID another waiting machine shares, told apart by the first group of its key fingerprint, as its Key cell shows it, and the review's button that approves it.
# $hostname (text): the machine's hostname.
# $key (text): the first four characters of its key fingerprint, as "7K3Q".
ui-machines-approve-keyed = Approve { $hostname }, key { $key }

# The Reject button of a machine whose name or machine ID another waiting machine shares, told apart by the first group of its key fingerprint, and the review's button that rejects it.
# $hostname (text): the machine's hostname.
# $key (text): the first four characters of its key fingerprint, as "7K3Q".
ui-machines-reject-keyed = Reject { $hostname }, key { $key }

# The Approve button of a machine waiting under the very key fingerprint another machine of its name has, as a copy under another machine ID does, told apart by the first groups of its machine ID, and the review's button that approves it.
# $hostname (text): the machine's hostname.
# $key (text): its key fingerprint, as "7K3Q-PX2M-9ABC".
# $id (text): the first groups of its machine ID, as "0192ab34-5c6d".
ui-machines-approve-keyed-id = Approve { $hostname }, key { $key }, machine ID { $id }

# The Reject button of a machine waiting under the very key fingerprint another machine of its name has, told apart by the first groups of its machine ID, and the review's button that rejects it.
# $hostname (text): the machine's hostname.
# $key (text): its key fingerprint, as "7K3Q-PX2M-9ABC".
# $id (text): the first groups of its machine ID, as "0192ab34-5c6d".
ui-machines-reject-keyed-id = Reject { $hostname }, key { $key }, machine ID { $id }

# The title of the review of approving a waiting machine.
# $hostname (text): the machine's hostname.
ui-machines-review-title = Approve { $hostname }?

# What the review says first.
# $hostname (text): the machine's hostname.
ui-machines-review-body = Approve only a { -machine } you paired. Compare this fingerprint with the one { "ladderback pair" } shows on { $hostname }: once approved, it can sync with this { -hub }.

# What the review says first of a machine waiting after this hub was recovered from its Recovery Kit: it wasn't paired here, so it shows its fingerprint on its own Settings, in its "Pair with a hub" tab, and in `ladderback hub-status`.
# $hostname (text): the machine's hostname.
ui-machines-review-body-recovered = { $hostname } came back by itself after this { -hub } was rebuilt from its Recovery Kit, with no pairing token, so nothing vouches for it: a device on your network can copy a { -machine }'s name and machine ID. Approve it only if this fingerprint is the one { $hostname } shows on its Settings, in its Pair with a { -hub } tab, or the one { "ladderback hub-status" } prints there. Once approved, it can sync with this { -hub }.

# The warning in the review when the machine's hostname looks like another machine's.
# $hostname (text): the other machine's hostname.
ui-machines-review-lookalike = This hostname looks like { $hostname }, another { -machine } of this { -hub }. Check that it is the { -machine } you paired.

# The warning in the review of a machine waiting after the recovery when another machine waits under its machine ID with another key: only one of them is the machine, and approving one drops every other waiting under the ID, however many.
# $hostname (text): the machine's hostname.
ui-machines-review-shares-id = Another { -machine } waits under this machine ID with another key, and only one of them can be { $hostname }. Approving this one drops every other { -machine } waiting under this machine ID.

# The warning in the review of a machine waiting after the recovery when another machine of this hub has its hostname: approving it drops the others waiting under the name, and a machine paired with a token or approved that holds the name refuses it. Such a holder still waiting has a Reject button, one approved a Remove button.
ui-machines-review-shares-name = Another { -machine } of this { -hub } has this name. Approving this one drops every other { -machine } waiting under this name. If a { -machine } paired with a token or already approved holds the name, nothing is approved until you reject that one while it waits, remove it once it is approved, or reject this one.

# The warning in the review of a machine waiting after the recovery when its hostname looks like another machine's. It was never paired here, so the warning sends the person to the machine's own screen.
# $hostname (text): the other machine's hostname.
ui-machines-review-lookalike-recovered = This hostname looks like { $hostname }, another { -machine } on this page. Approve it only if its fingerprint is the one this { -machine } shows on its own screen.

# The heading, in the review of approving a waiting machine, or several, of what the machine said pairing changes on it (#2218).
# $hostname (text): the machine's hostname.
ui-machines-summary-heading = What pairing changes on { $hostname }

# The repositories the waiting machine asks to maintain itself, up to four by name (#2218). A paired machine maintains one only while its hub grants it, and the hub grants nothing before the approval.
# $names (text): repository aliases joined by commas.
ui-machines-summary-pauses = Maintenance of { $names } from this { -machine } is paused until this { -hub } grants it. Once the { -machine } is approved, the { -hub } can grant it for each { -repository } its report names.
# The same when the machine maintains more repositories than are named.
# $names (text): repository aliases joined by commas.
# $more (count): how many more repositories.
ui-machines-summary-pauses-more = { $more ->
    [one] Maintenance of { $names } and { $more } more { -repository } from this { -machine } is paused until this { -hub } grants it. Once the { -machine } is approved, the { -hub } can grant it for each { -repository } its report names.
   *[other] Maintenance of { $names } and { $more } more repositories from this { -machine } is paused until this { -hub } grants it. Once the { -machine } is approved, the { -hub } can grant it for each { -repository } its report names.
  }
# Said when the waiting machine asks to maintain no repository itself.
ui-machines-summary-pauses-none = This { -machine } maintains no { -repository } itself, so pairing pauses no maintenance on it.

# What approving allows the hub to do on a waiting machine that takes its hub's commands (#2218).
# `allow-hub-commands = false`, `[agent]` and `config.toml` are typed as they are: keep them string literals.
ui-machines-summary-commands-on = Once approved, this { -machine } lets this { -hub } run and cancel its backups and read their run logs. To stop that, set { "allow-hub-commands = false" } in the { "[agent]" } table of the { -machine }'s { "config.toml" }.
# Said when the waiting machine refuses its hub's commands.
ui-machines-summary-commands-off = This { -machine } refuses this { -hub }'s commands.
# Said instead of either when the waiting machine's release asks its own person first, as it pairs (#2220), whatever the answer was.
ui-machines-summary-commands-ask = This { -machine } asks first whether this { -hub } may run and cancel backups on it and read their run logs.

# The repositories the waiting machine's report to the hub leaves out, up to four by name (#2218): the hub knows of none of them, so it grants none.
# $names (text): repository aliases joined by commas.
ui-machines-summary-left-out = This { -machine } leaves { $names } out of its report to this { -hub }. The { -hub } grants no maintenance of a { -repository } while it is left out.
# The same when more repositories are left out than are named.
# $names (text): repository aliases joined by commas.
# $more (count): how many more repositories are left out.
ui-machines-summary-left-out-more = { $more ->
    [one] This { -machine } leaves { $names } and { $more } more { -repository } out of its report to this { -hub }. The { -hub } grants no maintenance of a { -repository } while it is left out.
   *[other] This { -machine } leaves { $names } and { $more } more repositories out of its report to this { -hub }. The { -hub } grants no maintenance of a { -repository } while it is left out.
  }
# Said when the report to the hub leaves nothing out.
ui-machines-summary-left-out-none = This { -machine } leaves no { -repository } out of its report to this { -hub }.

# Said of a waiting machine the hub holds no word from of what pairing changes on it (#2218): it hasn't connected since it paired, its release is older, it couldn't read its settings, or this hub can't read what it said.
ui-machines-summary-unknown = This { -machine } hasn't said what pairing changes on it.
# The short note in such a machine's row.
ui-machines-summary-unknown-note = Hasn't said what pairing changes on it
# Said politely when what a waiting machine says pairing changes on it changed under its open review (#2218).
# $hostname (text): the machine's hostname.
ui-machines-summary-changed = What pairing changes on { $hostname } has changed. Read it again before you approve.
# Shown above those words, under the heading that names the machine, once they changed while the review is open.
# $count (count): how many times they changed since the review opened.
ui-machines-summary-changes = { $count ->
    [one] Changed once since this review opened. Read it again before you approve.
   *[other] Changed { $count } times since this review opened. Read it again before you approve.
  }

# Said on the page once a machine is approved.
# $hostname (text): the machine's hostname.
ui-machines-approved = { $hostname } is approved.

# Said in the review while the hub approves the machine, which holds the review still.
# $hostname (text): the machine's hostname.
ui-machines-approving = Approving { $hostname }…

# The button above the waiting machines' table, shown while two or more machines wait after the hub's recovery, that opens the review approving several of them in one list.
ui-machines-approve-several = Approve several machines

# The title of the review that approves several machines waiting after the hub's recovery in one list.
ui-machines-several-title = Approve machines back after the recovery

# What that review says first, its description. "Pair with a hub" is the name of the machine's tab; "ladderback hub-status" is a command, not translated.
ui-machines-several-body = These { -machine(form: "other") } came back by themselves after this { -hub } was rebuilt from its Recovery Kit, with no pairing token, so nothing vouches for them. Choose only those whose key fingerprint is the one the { -machine } shows on its Settings, in its Pair with a { -hub } tab, or the one { "ladderback hub-status" } prints there. The ones you choose are approved together, or none is.

# The legend of the group of checkboxes in that review, one for each machine.
ui-machines-several-legend = Machines to approve

# The hint under that legend.
ui-machines-several-hint = Approving a { -machine } drops every other { -machine } waiting under its name or its machine ID.

# The review's button that approves the machines chosen.
ui-machines-several-confirm = Approve the chosen machines

# Said in the review while the hub approves the machines chosen, which holds the review still.
ui-machines-several-approving = Approving the chosen machines…

# Said once the hub approved the machines chosen in the list.
# $count (number): how many machines were approved.
ui-machines-several-approved = { $count ->
    [one] One { -machine } approved.
   *[other] { $count } { -machine(form: "other") } approved.
}

# A machine's checkbox in that review: its name.
# $hostname (text): the machine's hostname.
ui-machines-choose = { $hostname }

# The checkbox of a machine whose name or machine ID another waiting machine shares, told apart by the first group of its key fingerprint, as its Approve button is.
# $hostname (text): the machine's hostname.
# $key (text): the first four characters of its key fingerprint, as "7K3Q".
ui-machines-choose-keyed = { $hostname }, key { $key }

# The checkbox of a machine waiting under the very key fingerprint another machine of its name has, told apart by the first groups of its machine ID.
# $hostname (text): the machine's hostname.
# $key (text): its key fingerprint, as "7K3Q-PX2M-9ABC".
# $id (text): the first groups of its machine ID, as "0192ab34-5c6d".
ui-machines-choose-keyed-id = { $hostname }, key { $key }, machine ID { $id }

# The first sentence under a machine's checkbox in that review, before its warnings.
# $id (text): the machine's ID, a UUID.
ui-machines-choose-id = Machine ID { $id }.

# Said under the legend of the list's boxes when the person confirms with no box ticked: nothing is sent to the hub.
ui-machines-choose-none = Choose at least one machine to approve.

# Said under the legend of the list's boxes, and under the later box, when two boxes ticked are machines under one machine ID: only one of them can be approved, so nothing is sent to the hub.
# $hostname (text): the hostname of the later of the two machines.
ui-machines-choose-shared-id = Choose at most one machine under the machine ID of { $hostname }.

# Said under the legend of the list's boxes, and under the later box, when two boxes ticked are machines under one name: only one of them can be approved, so nothing is sent to the hub.
# $hostname (text): the hostname of the later of the two machines.
ui-machines-choose-shared-name = Choose at most one { -machine } named { $hostname }.

# Said under a machine's box in the list's review once that machine no longer waits for approval. The box stays in its place; nothing is sent while it is ticked.
ui-machines-choose-gone = No longer waits: it was approved, rejected or removed, or it lapsed. Clear its box to approve the others.

# Said under a machine's box in the list's review when the hub refused the list because a machine it registered holds that machine's name: nothing was approved.
# $holder (text): the hostname of the registered machine that holds the name.
ui-machines-choose-name-taken = Not approved: { $holder } holds this name. Clear its box, reject this { -machine }, or remove { $holder } first.

# Said in the list's review when the step-up is wrong or empty: none of the machines chosen was approved.
ui-machines-several-step-up-failed = That isn't right, so no { -machine } was approved. Try again.

# Said in the review when the step-up is wrong: the machine wasn't approved.
ui-machines-step-up-failed = That isn't right, so the { -machine } wasn't approved. Try again.

# The button that opens the review of rejecting a waiting machine, and the review's button that rejects it.
# $hostname (text): the machine's hostname.
ui-machines-reject = Reject { $hostname }

# The button that opens the review of removing an approved machine, and the review's button that removes it.
# $hostname (text): the machine's hostname.
ui-machines-remove = Remove { $hostname }

# The title of the review of rejecting a waiting machine.
# $hostname (text): the machine's hostname.
ui-machines-reject-title = Reject { $hostname }?

# The title of the review of removing an approved machine.
# $hostname (text): the machine's hostname.
ui-machines-remove-title = Remove { $hostname }?

# What the review of rejecting a waiting machine says first. A paired machine maintains only under its hub's lease, so a rejected one runs no maintenance.
# $hostname (text): the machine's hostname.
ui-machines-reject-body = { $hostname } stops waiting and can't sync with this { -hub }, or pair with it again under its ID. It keeps backing up and runs no maintenance.

# What the review of rejecting a machine waiting after a recovery says first. The hub keeps no record of a rejected one, so it may wait again while the recovery hold runs.
# $hostname (text): the machine's hostname.
ui-machines-reject-body-recovered = { $hostname } leaves the list of { -machine(form: "other") } waiting for approval. The { -hub } keeps no record of it, so while the recovery hold runs it may connect and wait again; reject it again then. It keeps backing up and runs no maintenance.

# What the review of removing an approved machine says first. A paired machine maintains only under its hub's lease, so a removed one stops maintaining.
# $hostname (text): the machine's hostname.
ui-machines-remove-body = { $hostname } can't sync with this { -hub } any more, or pair with it again under its ID. It keeps backing up and stops running maintenance.

# Said on the page once a waiting machine is rejected.
# $hostname (text): the machine's hostname.
ui-machines-rejected = { $hostname } is rejected.

# Said on the page once an approved machine is removed.
# $hostname (text): the machine's hostname.
ui-machines-removed = { $hostname } is removed.

# Said in the review while the hub rejects the machine, which holds the review still.
# $hostname (text): the machine's hostname.
ui-machines-rejecting = Rejecting { $hostname }…

# Said in the review while the hub removes the machine, which holds the review still.
# $hostname (text): the machine's hostname.
ui-machines-removing = Removing { $hostname }…

# Shown in place of the tables while the page reads the machines.
ui-machines-loading = Loading the { -machine(form: "other") }…

# Shown in place of the waiting machines' table when none is waiting.
ui-machines-none-waiting = No { -machine } is waiting for approval.

# Shown in place of the approved machines' table when none is approved.
ui-machines-none-approved = No { -machine } is approved yet.

# Shown in place of the tables when the hub didn't answer the page's request for its machines.
ui-machines-unreachable = The { -hub } didn't answer, so its { -machine(form: "other") } can't be listed. The page asks again in a few seconds.

# Said politely when live updates on the Machines tab are on again, in place
# of the generic sentence that counts the runs that ended.
# $count (number): how many machines started to wait for approval while the
# updates were paused, which the tab now lists.
ui-machines-resumed =
    { $count ->
        [0] Live updates are on again. No { -machine } started waiting while they were paused.
        [one] Live updates are on again. One { -machine } started waiting while they were paused.
       *[other] Live updates are on again. { $count } { -machine(form: "other") } started waiting while they were paused.
    }

# Said politely when live updates on the Machines tab are on again after a
# pause taken before the tab had listed any machine, so none can be counted
# as having started to wait meanwhile.
ui-machines-resumed-unlisted = Live updates are on again.

# Said politely when a machine pairs with the hub while the Machines tab is open and its live updates are on (#569).
# $hostname (string): the name the machine gave.
ui-machines-started-waiting = { $hostname } is waiting for approval.

# A link on the Machines tab to the dashboard of the approved machines, which is the hub's start page (decision 173).
ui-machines-dashboard-link = See the { -machine(form: "other") } on the dashboard

# The heading of the notice that leads the Machines tab while the hub is in recovery mode (decision 137).
ui-machines-recovery-heading = Recovery mode

# The warning under that heading: a machine showed the hub a lease the hub signed but no longer counts, as when the hub's data folder was restored from an older backup.
ui-machines-recovery-notice = A { -machine } showed this { -hub } a newer lease than it counts, as after a restore from an older backup. Until you confirm the { -hub } that granted it is stopped or gone, this { -hub } grants and renews no lease, so two copies of the { -hub } can't give one repository to two { -machine(form: "other") }.

# The warning under that heading instead, when the hub runs on another computer than the one its data folder was made on: no confirmation on this page ends recovery mode there, only the recovery handover at this computer's terminal (decision 137). `ladderback hub-recover` is typed as it is: keep it a string literal.
ui-machines-recovery-handover-notice = This { -hub }'s data folder was made on another computer. Until the old { -hub } is known to be stopped or gone, this { -hub } grants and renews no lease, so two copies of the { -hub } can't give one repository to two { -machine(form: "other") }. This page can't end recovery mode here: if the old { -hub } is stopped or gone, stop this { -hub }'s daemon and run { "ladderback hub-recover" } at this computer's terminal with the seed of your Recovery Kit.

# The button that opens the review of ending recovery mode, and the review's button that ends it.
ui-machines-end-recovery = End recovery mode

# The title of the review of ending recovery mode.
ui-machines-recovery-review-title = End recovery mode?

# What the review of ending recovery mode says first.
ui-machines-recovery-review-body = End recovery mode only once the old { -hub }, the one this { -hub } was restored from, is stopped or gone for good. This { -hub } then grants leases again, each above the newest its { -machine(form: "other") } showed it.

# Said in the review while the hub ends recovery mode, which holds the review still.
ui-machines-recovery-ending = Ending recovery mode…

# Said on the page once recovery mode ended.
ui-machines-recovery-ended = Recovery mode ended. This { -hub } grants leases again.

# Said on the page instead once recovery mode ended while the hub's recovery hold still runs: ending recovery mode doesn't end the hold (decision 185).
ui-machines-recovery-ended-held = Recovery mode ended. This { -hub } grants leases again once its recovery wait has run.

# Said on the page instead once recovery mode ended while the hub can't read its recovery hold file: waiting doesn't end the hold, a person has to mend the file and restart the hub (decision 185). The file name is a literal, never translated.
ui-machines-recovery-ended-unreadable = Recovery mode ended. This { -hub } grants no lease until a person mends its file { "hub-recovery-hold" } and restarts the { -hub }.

# The line on the Machines tab while the hub's recovery hold runs, a day or more still to go: after the hub was recovered onto an empty data folder it grants no lease and runs no maintenance of its own for 7 days and an hour, counted while it runs, so every lease the old hub granted has run out first (decision 185). Nothing ends the wait early.
# $days (number): the whole days left.
# $hours (number): the hours left after those days, rounded up; 0 when none.
ui-machines-recovery-hold-days =
    This { -hub } was recovered recently, so it grants no lease and maintains nothing of its own for { $days ->
        [one] { $days } more day
       *[other] { $days } more days
    }{ $hours ->
        [0] {""}
        [one] { " " }and { $hours } hour
       *[other] { " " }and { $hours } hours
    }, counted while it runs.

# The same line, under a day still to go.
# $hours (number): the hours left, rounded up.
ui-machines-recovery-hold-hours =
    This { -hub } was recovered recently, so it grants no lease and maintains nothing of its own for { $hours ->
        [one] { $hours } more hour
       *[other] { $hours } more hours
    }, counted while it runs.

# The line on the Machines tab instead when the hub can't read what its recovery wait has run: it grants no lease and runs no maintenance of its own until a person mends the file and restarts the hub, as waiting doesn't end it (decision 185). Its log names the error. The file name is a literal, never translated.
ui-machines-recovery-hold-unreadable = This { -hub } can't read how long its recovery wait has run, so it grants no lease and maintains nothing of its own until a person mends its file { "hub-recovery-hold" } and restarts the { -hub }. Its log says why.

# Said by the Machines tab, through the announcer, when a later read finds the hub's recovery hold has ended while the tab stayed open (decision 185).
ui-machines-recovery-hold-ended = This { -hub }'s recovery wait has ended, so it grants leases and maintains its own again.

# Said in the review when the step-up is wrong: recovery mode didn't end.
ui-machines-recovery-step-up-failed = That isn't right, so recovery mode didn't end. Try again.

## Settings' "Dry-run allowlist" tab (decision 89): the folders a plan dry
## run an AI agent asks for may read, which only a person sets.

# The tab and the heading of the section of Settings that lists the dry-run allowlist. It names the table of folders too. The same words as the term -dry-run-allowlist, written out because a heading starts with a capital letter.
ui-dry-run-allowlist-heading = Dry-run allowlist

# What that section says above the list.
ui-dry-run-allowlist-body = An AI agent can ask for a plan dry run: { -brand-name } counts the files and bytes a draft plan would back up and tells the AI agent only counts and sizes, never a file's name. It reads only within these folders and the folders inside them.

# Shown in place of the list when it holds no folder.
ui-dry-run-allowlist-none = No folders yet, so a plan dry run an AI agent asks for refuses every source. Add a folder to let it count what a draft plan would back up there.

# The header of the table's column of folders, each row's header.
ui-dry-run-allowlist-column-folder = Folder

# The button of a folder's row that asks before removing it from the list, named for the folder.
# $folder (text): the folder's full path.
ui-dry-run-folder-remove = Remove { $folder }

# The title of the dialog that asks before a folder is removed from the list.
# $folder (text): the folder's full path.
ui-dry-run-folder-remove-title = Remove { $folder } from the { -dry-run-allowlist }

# What that dialog says.
ui-dry-run-folder-remove-body = A plan dry run an AI agent asks for can no longer read this folder, unless another folder in the list holds it. The folder itself, the plans and their backups don't change.

# The dialog's button that removes the folder. Cancel comes first.
ui-dry-run-folder-remove-confirm = Remove the folder

# Said in the dialog while the daemon saves the list without the folder.
ui-dry-run-folder-removing = Removing the folder…

# Announced once the folder is removed from the list.
# $folder (text): the folder's full path.
ui-dry-run-folder-removed = Folder { $folder } removed from the { -dry-run-allowlist }.

# The heading of the form that adds a folder to the list.
ui-dry-run-folder-form-heading = Add a folder

# The label of the field that takes the folder's path.
ui-dry-run-folder-label = Folder

# The hint under that field.
ui-dry-run-folder-hint = The folder's full path. A plan dry run may then read it and every folder inside it.

# The button that adds the folder typed.
ui-dry-run-folder-add = Add the folder

# Said while the daemon saves the list with the folder.
ui-dry-run-folder-adding = Adding the folder…

# Announced once the folder is added to the list.
# $folder (text): the folder's full path.
ui-dry-run-folder-added = Folder { $folder } added to the { -dry-run-allowlist }.

# The field's error when nothing was typed in it.
ui-dry-run-folder-empty = Give the folder's full path.

# The field's error when the list holds the folder typed already.
ui-dry-run-folder-listed = The list holds this folder already.

# The field's error when the daemon refused the folder typed because it is not a full path, with a full path as an example.
# $folder (text): the folder as it was typed.
# $example (text): a full path, the home folder's Documents folder, such as /home/demo/Documents.
ui-dry-run-folder-not-full = { $folder } is not a full path. Give the folder's whole path, such as { $example }.

# The same error where the daemon names no home folder to build an example from.
# $folder (text): the folder as it was typed.
ui-dry-run-folder-not-full-plain = { $folder } is not a full path. Give the folder's whole path, starting at the top of its drive.

# An error alert after the form or in a dialog: the list would hold more folders than it may, so the change was not saved.
# $limit (count): how many folders it may hold.
ui-dry-run-allowlist-too-long = The { -dry-run-allowlist } may hold at most { $limit } folders, so the change was not saved. Remove a folder you no longer need first.

# The button that asks before the home folder of the computer Ladderback runs on is added to the list.
ui-dry-run-home-add = Add home folder

# The title of the dialog that asks before the home folder is added.
ui-dry-run-home-title = Add your home folder to the { -dry-run-allowlist }?

# What that dialog warns of.
# $home (text): the home folder's full path.
# $keys (text): "~/.ssh", the folder of a person's SSH keys, the same in every language.
ui-dry-run-home-body = This lets an AI agent count the files under your whole home folder, { $home }, including { $keys } and browser profiles. It learns only counts and sizes, never a file's name, but a count still tells it whether files are there.

# What that dialog suggests instead, after the warning.
ui-dry-run-home-narrower = A narrower folder is safer, such as the one a draft plan backs up. Cancel, then add it with the Folder field.

# The dialog's button that adds the home folder. Cancel comes first.
ui-dry-run-home-confirm = Add the home folder

## Settings' "Pair with a hub" section, on a machine that isn't a hub
## (decision 193): a pasted pairing token is read, its hub shown in a
## review, and this machine paired once the person confirms.

# The section's heading and its tab.
ui-pair-with-hub-heading = Pair with a { -hub }

# What the section says above its field.
ui-pair-with-hub-intro = To pair this { -machine } with a { -hub }, make a pairing token on the { -hub }'s Settings, in its Machines tab, and paste it here. Nothing is sent to the { -hub } until you have checked its address and key fingerprint and confirmed.

# Said in place of the field and its button on a page the browser doesn't
# treat as a secure context: one that came over plain http to an address
# other than this machine's own.
ui-pair-with-hub-insecure = This page can't take a pairing token: it didn't come over { "https://" } or from this { -machine }'s own address, so the browser doesn't treat it as secure. Open { -brand-name } at an { "https://" } address, or at { "localhost" } on this { -machine }, to pair it.

# The label of the field the token is pasted in.
ui-pair-with-hub-token-label = Pairing token

# The hint under that field.
ui-pair-with-hub-token-hint = Paste the whole token, as the { -hub } showed it. It works once, for a few minutes.

# Said under the field when Read the token is pressed with it empty.
ui-pair-with-hub-token-missing = Paste a pairing token first.

# The button that reads the pasted token and shows its hub.
ui-pair-with-hub-read = Read the token

# The title of the review that shows the token's hub.
ui-pair-with-hub-review-title = Pair with this { -hub }?

# What the review says above the hub's details.
ui-pair-with-hub-review-body = Check that the address and the key fingerprint below are the ones the { -hub }'s page showed beside the token. Nothing has been sent to the { -hub } yet.

# The heading, in that review, of what pairing changes on this machine, from its own configuration (#2219). The sentences below follow it. They are said on the machine itself, before anything is sent: "this machine" is the reader's, and the hub is another one.
ui-pair-with-hub-summary-heading = What pairing changes on this { -machine }

# The repositories this machine is set to maintain itself, up to four by name. True of a first pairing, of pairing again with the same hub, which may grant it already, and of a new hub while the machine still maintains nothing after it left another.
# $names (text): repository aliases joined by commas.
ui-pair-with-hub-summary-pauses = Once paired, this { -machine } maintains { $names } only while the { -hub } grants it, which the { -hub } does only for a { -machine } a person approved there and a { -repository } this { -machine }'s report names.
# The same when this machine maintains more repositories than are named.
# $names (text): repository aliases joined by commas.
# $more (count): how many more repositories.
ui-pair-with-hub-summary-pauses-more = { $more ->
    [one] Once paired, this { -machine } maintains { $names } and { $more } more { -repository } only while the { -hub } grants it, which the { -hub } does only for a { -machine } a person approved there and a { -repository } this { -machine }'s report names.
   *[other] Once paired, this { -machine } maintains { $names } and { $more } more repositories only while the { -hub } grants it, which the { -hub } does only for a { -machine } a person approved there and a { -repository } this { -machine }'s report names.
  }
# Said when this machine is set to maintain no repository itself.
ui-pair-with-hub-summary-pauses-none = This { -machine } maintains no { -repository } itself, so pairing pauses no maintenance on it.

# What the hub may do on this machine while it is approved there, once the person confirms the review, and how to prevent it. The hub may have approved it already. This machine keeps the answer the review showed as it pairs, so changing the setting afterwards changes nothing until it pairs again (#2220).
# `allow-hub-commands = false`, `[agent]` and `config.toml` are typed as they are: keep them string literals.
ui-pair-with-hub-summary-commands-on = While this { -machine } is approved on the { -hub }, the { -hub } can run and cancel its backups and read their run logs. To prevent that, cancel, set { "allow-hub-commands = false" } in the { "[agent]" } table of this { -machine }'s { "config.toml" }, then read the token again.
# Said when this machine will refuse its hub's commands.
ui-pair-with-hub-summary-commands-off = This { -machine } refuses the { -hub }'s commands.

# The repositories this machine's report to the hub leaves out, up to four by name: the hub knows of none of them, so it grants none.
# $names (text): repository aliases joined by commas.
ui-pair-with-hub-summary-left-out = This { -machine } leaves { $names } out of its report to the { -hub }. The { -hub } grants no maintenance of a { -repository } while it is left out.
# The same when more repositories are left out than are named.
# $names (text): repository aliases joined by commas.
# $more (count): how many more repositories are left out.
ui-pair-with-hub-summary-left-out-more = { $more ->
    [one] This { -machine } leaves { $names } and { $more } more { -repository } out of its report to the { -hub }. The { -hub } grants no maintenance of a { -repository } while it is left out.
   *[other] This { -machine } leaves { $names } and { $more } more repositories out of its report to the { -hub }. The { -hub } grants no maintenance of a { -repository } while it is left out.
  }
# Said when the report to the hub leaves nothing out.
ui-pair-with-hub-summary-left-out-none = This { -machine } leaves no { -repository } out of its report to the { -hub }.

# Said once this machine paired, when the review said the hub can run its backups but the key file that keeps that has no room left (#2220). The machine then refuses the hub's commands.
# `hub-pin` is the file's name: keep it a string literal.
ui-pair-with-hub-consent-not-kept = This { -machine } paired, but its { "hub-pin" } file has no room to keep that the { -hub } can run and cancel its backups and read their run logs, so this { -machine } refuses the { -hub }'s commands.

# Said instead of those sentences when this machine can't work them out: the daemon doesn't say which of the two it couldn't read. The leases are the hub's grants of maintenance, which the machine keeps.
# `config.toml` is typed as it is: keep it a string literal.
ui-pair-with-hub-summary-unknown = This { -machine } can't tell what pairing changes on it, because it can't read its { "config.toml" } or the leases it keeps.
# Why the review's Pair can't be pressed then, beside it.
# `config.toml` is typed as it is: keep it a string literal.
ui-pair-with-hub-held = You can pair once this { -machine } can read its { "config.toml" } and the leases it keeps. Then read the token again.

# The pairing review's question whether this hub may run and cancel backups on this machine and read their run logs; offered the configured default (decision 260; #2221).
ui-pair-with-hub-commands-label = Let this { -hub } run and cancel backups on this { -machine } and read their run logs

# What the review lists as the certificate of a plain http address.
ui-pair-with-hub-certificate-none = None: the address starts with { "http://" }, so the connection isn't encrypted. The { -hub } key still proves that what answers there is the { -hub }.

# The review's button that pairs.
ui-pair-with-hub-confirm = Pair

# Said while the pairing is on its way.
ui-pair-with-hub-pairing = Pairing…

# Said in the admin password's field when the password was wrong.
ui-pair-with-hub-step-up-failed = That isn't the admin password, so nothing was paired. Try again.

# Said in the review when the daemon refused the hub key fingerprint the
# review confirmed with, with sign-in off.
ui-pair-with-hub-confirmation-failed = The { -hub } key fingerprint confirmed isn't the one of the token's { -hub }, so nothing was paired. Read the token again.

# Said once this machine paired and the hub holds it waiting.
ui-pair-with-hub-waiting = Waiting for approval. This { -machine } is paired, and the { -hub } holds it until someone approves it on the { -hub }'s Settings, in its Machines tab. Check there that this { -machine }'s key fingerprint is the one below.

# Said once the hub this machine paired with has approved it.
ui-pair-with-hub-approved = Paired and approved. The { -hub } has approved this { -machine }, so it reports to the { -hub }.

# Said while the hub holds this machine waiting under another hostname
# than its own: the one the machine first paired under, which the hub keeps.
ui-pair-with-hub-waiting-held = Waiting for approval. This { -machine } is paired, and the { -hub } holds it under the hostname { $held }, the one it first paired under, until someone approves it on the { -hub }'s Settings, in its Machines tab. Check there that this { -machine }'s key fingerprint is the one below.

# Said once the hub approved this machine, which it holds under another
# hostname than its own: the one the machine first paired under.
ui-pair-with-hub-approved-held = Paired and approved. The { -hub } has approved this { -machine }, which it holds under the hostname { $held }, the one it first paired under, so it reports to the { -hub }.

# Said of a machine that holds its hub's pin, whose hub hasn't said
# anything of it since the daemon started.
ui-pair-with-hub-unheard = Paired. Whether the { -hub } has approved this { -machine } is said here once the { -machine } next reaches the { -hub }.

# The name of this machine's key fingerprint, as the section lists it.
ui-pair-with-hub-machine-fingerprint = This { -machine }'s key fingerprint

# A warning above how this machine's pairing stands, when it saw two hubs recovered from one Recovery Kit and follows one of them; until one is stopped, it runs nothing in its repositories but checks (technical design §7.2, decision 212).
# $number (number): the number of the recovery that made the hub this machine follows, whose key fingerprint is listed first below the warning.
# $other_number (number): the number of the recovery that made the other hub, whose key fingerprint is listed second below the warning.
# $dated (text): "yes" when the page says when this machine first saw the other hub, "no" when it noted no time it can read.
# $seen (instant): when this machine first saw the other hub, read in the viewer's zone; given only when $dated is "yes".
ui-pair-with-hub-forked = { $dated ->
        [yes] Two { -hub(form: "other") } were recovered from one Recovery Kit: this { -machine } follows the { -hub } under recovery { $number }, and on { DATETIME($seen, dateStyle: "medium") } it saw another, under recovery { $other_number }. Their key fingerprints are listed below. Until one is stopped, each may let a different { -machine } maintain the same { -repository }, so this { -machine } runs nothing in its repositories but checks. Stop the { -hub } you don't keep, then paste a token from the { -hub } you keep below.
       *[no] Two { -hub(form: "other") } were recovered from one Recovery Kit: this { -machine } follows the { -hub } under recovery { $number }, and it saw another, under recovery { $other_number }. Their key fingerprints are listed below. Until one is stopped, each may let a different { -machine } maintain the same { -repository }, so this { -machine } runs nothing in its repositories but checks. Stop the { -hub } you don't keep, then paste a token from the { -hub } you keep below.
    }

# A warning above how this machine's pairing stands, when one look at its hub's addresses found two hubs recovered from one Recovery Kit, so it follows neither; until one is stopped, it runs nothing in its repositories but checks (technical design §7.2, decision 212).
# $number (number): the number of the recovery that made one of the two hubs, whose key fingerprint is listed first below the warning.
# $other_number (number): the number of the recovery that made the other hub, whose key fingerprint is listed second below the warning.
# $dated (text): "yes" when the page says when this machine first saw the two hubs, "no" when it noted no time it can read.
# $seen (instant): when this machine first saw the two hubs, read in the viewer's zone; given only when $dated is "yes".
ui-pair-with-hub-forked-neither = { $dated ->
        [yes] Two { -hub(form: "other") } were recovered from one Recovery Kit, and this { -machine } follows neither { -hub }: on { DATETIME($seen, dateStyle: "medium") } it saw one under recovery { $number } and another under recovery { $other_number }. Their key fingerprints are listed below. Until one is stopped, each may let a different { -machine } maintain the same { -repository }, so this { -machine } runs nothing in its repositories but checks. Stop the { -hub } you don't keep, then paste a token from the { -hub } you keep below.
       *[no] Two { -hub(form: "other") } were recovered from one Recovery Kit, and this { -machine } follows neither { -hub }: it saw one under recovery { $number } and another under recovery { $other_number }. Their key fingerprints are listed below. Until one is stopped, each may let a different { -machine } maintain the same { -repository }, so this { -machine } runs nothing in its repositories but checks. Stop the { -hub } you don't keep, then paste a token from the { -hub } you keep below.
    }

# The name of the first key fingerprint listed under the warning that two hubs were recovered from one Recovery Kit.
# $neither (text): "yes" when this machine follows neither hub, so it is one of the two; "no" when it is the hub this machine follows.
ui-pair-with-hub-forked-hub = { $neither ->
        [yes] Key fingerprint of one { -hub }
       *[no] Key fingerprint of the { -hub } this { -machine } follows
    }

# The name of the second key fingerprint listed under the warning that two hubs were recovered from one Recovery Kit: the other hub's.
ui-pair-with-hub-forked-other = Key fingerprint of the other { -hub }

# Said politely when live updates on the "Pair with a hub" tab are on again,
# before what changed meanwhile, which the tab then shows.
# $count (number): how many parts of the tab changed while the updates were
# paused: the hub refusing this machine's build, two hubs recovered from one
# Recovery Kit, and how this machine's pairing stands.
ui-pair-with-hub-resumed =
    { $count ->
        [0] Live updates are on again. Nothing changed while they were paused.
        [one] Live updates are on again. One change came in while they were paused.
       *[other] Live updates are on again. { $count } changes came in while they were paused.
    }

# Said when the daemon gave no answer the page reads.
ui-pair-with-hub-unanswered = { -brand-name } didn't answer, so nothing was paired. Check that its daemon is running, then try again.

# Said when the daemon gave no answer to Pair: it may have paired all the
# same, which the section says once the daemon answers.
ui-pair-with-hub-pair-unanswered = { -brand-name } didn't answer, so whether this { -machine } paired isn't known. What it holds is said here once its daemon answers. Check that the daemon is running.

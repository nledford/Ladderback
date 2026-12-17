## The repositories page: the repositories Ladderback backs up to, and the
## form that tests, connects or creates one (§4.4).

# The repositories page's title, as the browser's tab and history show it.
ui-repositories-title = Repositories – { -brand-name }

# The repositories page's heading: its one main heading.
ui-repositories-heading = Repositories

# The repositories page's text, above the list.
ui-repositories-body = The repositories { -brand-name } backs up to.

# The repositories table's column of names.
ui-column-name = Name

# The repositories table's column of locations.
ui-column-location = Location

# The repositories table's column of where each password comes from.
ui-column-password = Password

# The repositories table's column of who maintains each repository, right after its name. The reader can't hide it.
ui-column-maintenance = Maintenance

# What the repositories page says when none is configured.
ui-no-repositories = No repositories yet.

# The second line of a location cell: where the hot half of a repository kept in
# two places is.
# $location (text): that location, with any password in it masked. It is shown as it came.
ui-repository-hot = Hot storage: { $location }

# A password source: the configuration file holds the password itself. The
# password is never shown.
ui-password-inline = Kept in the configuration file

# A password source: a file holds the password.
# $path (text): the file's path. It is shown as it came.
ui-password-file = Read from the file { $path }

# A password source: an entry of the operating system's keyring holds the password.
# $entry (text): the entry, as service and name. It is shown as it came.
ui-password-keyring = Read from the keyring entry { $entry }

# A password source: an environment variable of the daemon holds the password.
# $name (text): the variable's name. It is shown as it came.
ui-password-env = Read from the environment variable { $name }

# A password source: a program prints the password.
# $program (text): the program's name. It is shown as it came.
ui-password-command = Read from the output of { $program }

# What a repository's row says in its Maintenance column when its entry asks this machine to maintain it, that is to forget, prune and check it and adopt history into it (`maintenance = "local"`).
ui-repository-maintained-here = Maintained from this { -machine }.

# What a repository's row says in its Maintenance column when its entry asks this machine to maintain it, but this paired machine holds no lease on it from its hub, so its maintenance is paused: its claim awaits the person's approval on the hub, the hub has granted no lease yet, or its lease ran out (the Snapshots page says since when; decision 210).
ui-repository-maintained-here-paused = Maintained from this { -machine }, but paused: it holds no lease on this repository from its { -hub }.

# What a repository's row says in its Maintenance column when its entry asks this machine to maintain it, but this paired machine's hub refused its claim, because another machine maintains or uses the repository (the Snapshots page says which, and the way out; decision 210).
ui-repository-maintained-here-refused = Maintained from this { -machine }, but paused: its { -hub } refused the claim, because another { -machine } maintains or uses this repository.

# What a repository's row says in its Maintenance column when its entry asks this machine to maintain it, but this paired machine's hub put off its answer to the claim: its start window still holds, a machine that claims the repository hasn't proved its lease, or the hub is recovering, holding its leases or out of lease numbers (the Snapshots page says since when; decision 210). The example names the usual causes only.
ui-repository-maintained-here-deferred = Maintained from this { -machine }, but paused: its { -hub } hasn't decided on its claim yet, for instance while the { -hub } waits for other { -machine(form: "other") } to report or for this { -machine } to prove its lease.

# What a repository's row says in its Maintenance column when its entry asks this machine to maintain it, but this paired machine maintains more repositories itself than one report to its hub can carry, so the hub never heard its claim on this one (the Snapshots page says since when; decision 210).
ui-repository-maintained-here-left-out-of-report = Maintained from this { -machine }, but paused: this { -machine } maintains more repositories itself than one report to its { -hub } can carry, so the { -hub } never heard its claim on this one. Set the maintenance of some of them to { "hub" } or { "none" }.

# What a repository's row says in its Maintenance column when its entry asks this machine to maintain it, but the entry records no repository ID, so this paired machine can't ask its hub for a lease on it (the Snapshots page says since when; decision 210).
ui-repository-maintained-here-no-recorded-id = Maintained from this { -machine }, but paused: its entry records no repository ID, so its { -hub } can't be asked for a lease on it.

# What a repository's row says in its Maintenance column when its entry asks this machine to maintain it, but listing the repository's snapshots fails, so this paired machine can't show its hub that no other machine's snapshots are in it (the Snapshots page says since when; decisions 156 and 210).
ui-repository-maintained-here-listing-failing = Maintained from this { -machine }, but paused: listing its { -snapshot(form: "other") } fails, so this { -machine } can't show its { -hub } that no other { -machine }'s { -snapshot(form: "other") } are in it.

# What a repository's row says in its Maintenance column when its entry asks this machine to maintain it, but this machine left its hub with ladderback unpair, so it holds off maintenance until every lease that hub could have granted has run out (the Snapshots page says why; decision 213).
# $ending (text): "yes" when the row says when the hold ends, "no" when the machine noted no time it can read.
# $until (instant): when the hold ends, read in the viewer's zone; given only when $ending is "yes".
ui-repository-maintained-here-held = { $ending ->
        [yes] Maintained from this { -machine }, but held until { DATETIME($until, dateStyle: "medium", timeStyle: "short") }: it left its { -hub }.
       *[no] Maintained from this { -machine }, but held: it left its { -hub }.
    }

# What a repository's row says in its Maintenance column when its entry asks this machine to maintain it, but this machine can't read whether it left a hub and holds off maintenance after leaving it, so it maintains nothing until it can (the Snapshots page says why; decision 213).
ui-repository-maintained-here-hold-unreadable = Maintained from this { -machine }, but held: it can't tell whether it is held after leaving a { -hub }.

# What a repository's row says in its Maintenance column when its entry asks this machine to maintain it, but this paired machine saw two hubs recovered from one Recovery Kit, both claiming it, so it runs nothing but checks, while it keeps renewing its lease, until it is paired again with a token from the hub the person keeps, either of the two (the Snapshots page says since when; technical design §7.2, decision 212).
ui-repository-maintained-here-hub-forked = Maintained from this { -machine }, but paused: two { -hub(form: "other") } were recovered from one Recovery Kit, so it runs nothing but checks until you pair it with a token from the { -hub } you keep.

# What a repository's row says in its Maintenance column when its entry leaves it to the hub to maintain (`maintenance = "hub"`), so this machine doesn't. It says what the entry asks, not that the hub maintains it: the hub may not have taken it on.
ui-repository-maintained-by-hub = Left to the { -hub } to maintain.

# The muted note under a repository's Maintenance column when its entry leaves it to the hub or to nobody, and this paired machine keeps more repositories than one report to its hub names, so the report leaves this one out: the hub doesn't know this machine uses it, and won't refuse another machine's claim on it for this one (#2211, decision 156).
ui-repository-left-out-of-report = Not in the report to the { -hub }, so the { -hub } doesn't know this { -machine } uses it.

# What a repository's row says in its Maintenance column when its entry asks nobody to maintain it (`maintenance = "none"`, or no setting), so neither this machine nor the hub forgets, prunes or checks it. Another machine or a program outside Ladderback may still do it.
ui-repository-maintained-by-nobody = No one maintains it from here.

# The heading of the form that tests, connects or creates a repository.
ui-repositories-form-heading = Test, connect or create a repository

# The label of the field for the name a repository is saved under.
ui-repositories-name-label = Name

# The hint under the name field.
ui-repositories-name-hint = Up to 64 lower-case letters, digits and hyphens. Connecting a repository needs one.

# The label of the field for where the repository is.
ui-repositories-location-label = Location

# The hint under the location field. The location is typed as it is: keep the example a string literal.
ui-repositories-location-hint = A folder on this computer, or a remote location such as { "sftp:user@host:/path" }.

# The label of the optional field for the hot half of a repository kept in two places.
ui-repositories-hot-label = Hot storage (optional)

# The hint under the hot storage field.
ui-repositories-hot-hint = The fast half of a repository kept in two places. Leave it empty when there is one place.

# The label of the password field.
ui-repositories-password-label = Password

# The hint under the password field. It says where the typed password goes: where the choice under the field says, and, in the configuration file, also in the history of it that { -brand-name } keeps.
ui-repositories-password-hint = { -brand-name } keeps it where you choose below. In the configuration file, it is also in the copies { -brand-name } keeps of that file's earlier versions. It never shows it again.

# The legend of the choice, under the password field, of where the typed password is kept.
ui-repositories-keep-password-legend = Where to keep the password

# The hint under that legend. The entry's name is typed text: keep "ladderback/" as it is.
ui-repositories-keep-password-hint = The keyring entry is named { "ladderback/" } followed by the repository's name. If this computer has no keyring, keep the password in the configuration file.

# The choice that keeps the typed password in the configuration file, chosen first.
ui-repositories-keep-password-configuration = In the configuration file

# The choice that keeps the typed password in the system keyring: the macOS keychain, or the Secret Service on Linux.
ui-repositories-keep-password-keyring = In the system keyring

# The label of the checkbox that asks this machine to maintain a repository it connects: run its forget, prune and check. Off unless the person turns it on.
ui-repositories-maintain-label = Maintain this repository from this { -machine }

# The hint under that checkbox. It says what maintaining means, that a repository created here is always maintained from here, and why to leave it off: only one place may maintain a repository, and another machine or the hub may already do it.
ui-repositories-maintain-hint = When this is on, this { -machine } forgets, prunes and checks the repository you connect, and adopts history into its plans. Only one place may maintain a repository, so leave this off when another { -machine } or the { -hub } already does. A repository you create here under a name is always maintained from here.

# The button that opens the repository and saves nothing.
ui-repositories-test = Test the repository

# The button that opens the repository and, if it opens, saves it under the name.
ui-repositories-connect = Connect the repository

# The button that creates a repository where there is none.
ui-repositories-create = Create the repository

# The heading of the list of what is wrong with the form.
# $count (number): how many problems the list names.
ui-repositories-problems = { $count ->
    [one] There is { $count } problem with the form
   *[other] There are { $count } problems with the form
  }

# A problem with the form: the name is missing.
ui-repositories-name-required = Enter a name for the repository.

# A problem with the form: the location is missing.
ui-repositories-location-required = Enter where the repository is.

# A problem with the form: the password is missing.
ui-repositories-password-required = Enter the repository's password.

# What follows a repository that would not open, after the reason.
ui-repositories-try-again = Check the location and the password, then try again.

# Shown and announced politely while the repository is being opened or created.
ui-repositories-working = Working with the repository…

# Announced politely when a test opened the repository.
ui-repositories-opens = The repository opens.

# Shown when a test opened the repository.
# $id (text): the repository's ID, as rustic knows it.
ui-repositories-opens-with-id = The repository opens. Its ID is { $id }.

# Announced politely when a repository was created.
ui-repositories-created = The repository was created.

# Shown when a repository was created.
# $id (text): the repository's ID, as rustic knows it.
ui-repositories-created-with-id = The repository was created. Its ID is { $id }.

# Shown and announced politely when a repository was connected and saved.
# $alias (text): the name it was saved under.
ui-repositories-connected = Connected { $alias }.

# The button in a repository's row that creates the repository where its entry says, with the password the entry names. Shown only once an operation found no repository there, while none of them ever succeeded.
# $alias (text): the name the repository is saved under.
ui-repository-create = Create { $alias }

# Shown below the list of repositories when a repository was created from its row, which then offers no Create; focus moves to it, so a screen reader reads it. The repository's ID follows in a sentence of its own, ui-repository-created-id, outside what has focus.
# $alias (text): the name the repository is saved under.
ui-repository-created = Created { $alias }.

# Shown right after ui-repository-created: the ID of the repository created from its row. Kept apart from it, so a screen reader doesn't read 64 hex digits when focus moves to the confirmation.
# $id (text): the repository's ID, as rustic knows it.
ui-repository-created-id = Its ID is { $id }.

# Shown in a repository's row when creating it was refused because a repository is already where its entry says. Nothing was written.
# $alias (text): the name the repository is saved under.
ui-repository-already-there = There is already a repository at the location of { $alias }, so nothing was created.

# The name of the list, in a repository's row, of the locations a repository reached at several is tried at, in order (decision 80).
# $alias (text): the name the repository is saved under.
ui-repository-locations = Locations of { $alias }

# What heads the first location in a repository's list of locations: a job tries it first.
# $position (count): its place in the order, 1.
ui-location-tried-first = Location { $position }, tried first

# What heads a later location in a repository's list of locations.
# $position (count): its place in the order, from 2.
ui-location-position = Location { $position }

# One option of a location in a repository's list of locations, whose value is made of references to secrets, which say where a secret is and never hold it.
# $name (text): the option's name, as the configuration file writes it. It is shown as it came.
# $set (text): the set of options it is in: options, options-hot or options-cold, as the configuration file writes it. It is shown as it came.
# $reference (text): the value, such as ${LAN_KEY}. It is shown as it came.
ui-location-option-reference = The option { $name } in { $set } comes from { $reference }.

# One option of a location in a repository's list of locations, whose value is written in the configuration file. The value may be a secret, so it is never shown.
# $name (text): the option's name, as the configuration file writes it. It is shown as it came.
# $set (text): the set of options it is in: options, options-hot or options-cold, as the configuration file writes it. It is shown as it came.
ui-location-option-written = The option { $name } in { $set } is written in the configuration file and not shown.

# The button in the row of a repository reached at several locations that tries each location in turn, without changing anything: its name, which a screen reader says. It begins with the button's visible text, ui-repository-test.
# $alias (text): the name the repository is saved under.
ui-repository-test-locations = Test the locations of { $alias }

# The visible text of that button, one short word, so the button takes one line in a narrow column. Its name, ui-repository-test-locations, begins with it.
ui-repository-test = Test

# What a row's Test found at one location, shown under the location in the repository's list of locations.
# $outcome (text): what it found, one of the codes below. Not shown.
ui-location-tested = { $outcome ->
    [used] Answers and holds the repository.
    [silent] Did not answer.
    [refused] Refused its credentials.
    [not-a-repository] Answers, but holds no repository.
    [other-repository] Answers, but holds another repository. Check its address.
    [password-not-accepted] Answers, but did not accept the repository's password.
    [secret-unavailable] Not tried: a secret it needs could not be read.
    [template-invalid] Not tried: one of its settings is not a valid template.
    [repository-path-relative] Not tried: one of its paths is relative once resolved. Write an absolute path.
    [secret-expansion-too-long] Not tried: one of its settings is too long once its references are resolved.
    [secret-in-process-arguments] Not tried: a setting passed to a program holds a reference, which would show its secret.
    [location-too-many-credentials] Not tried: its rclone connection string holds more credentials than a job can hide.
    [rule-not-met] Not tried: its rule doesn't hold on the network this machine is on.
    [rule-unknown] Not tried: its rule couldn't be checked on this machine.
   *[other] Could not be used.
}

# One alternative of a location's rule, under the location in a repository's list of locations. The location may be tried when any one of its alternatives holds.
# $network (text): the kind of network the alternative asks for, as the configuration file writes it: wired or wifi. Not shown.
ui-location-rule = { $network ->
    [wired] May be tried on a wired network.
   *[wifi] May be tried on any Wi-Fi network.
}

# One alternative of a location's rule that lists Wi-Fi networks by name, one line per name: the location may be tried on that network. The location may be tried when any one of its alternatives holds.
# $name (text): the network's name, as the configuration file lists it.
ui-location-rule-only = May be tried on the Wi-Fi network “{ $name }”.

# Right after ui-location-rule for a Wi-Fi alternative that leaves networks out by name, one line per name: the location isn't tried on that network.
# $name (text): the network's name, as the configuration file lists it.
ui-location-rule-except = Not tried on the Wi-Fi network “{ $name }”.

# Under a location's rule, after its alternatives: where the location isn't tried. A VPN that carries all traffic makes the machine's network link the VPN's.
ui-location-rule-elsewhere = Skipped on any other network, and behind a VPN that carries all of this machine's traffic.

# Shown right after ui-location-tested, when the daemon named where a secret was looked for or which setting can't be used. Never a value.
# $outcome (text): what the Test found, as in ui-location-tested. Not shown.
# $source (text): where the secret was looked for, such as env LAN_KEY, or the setting, such as options.key. It is shown as it came.
ui-location-tested-source = { $outcome ->
    [secret-unavailable] The secret was looked for in { $source }.
   *[other] The setting is { $source }.
}

# Announced politely when a row's Test of a repository's locations answered. Each location's own outcome is shown in its list.
# $alias (text): the name the repository is saved under.
# $answering (count): how many of its locations answer and hold the repository.
# $count (count): how many locations it has, at least 2.
ui-repository-locations-tested = { $answering ->
    [one] Tested { $alias }: { $answering } of its { $count } locations answers and holds the repository.
   *[other] Tested { $alias }: { $answering } of its { $count } locations answer and hold the repository.
}

### The web UI's own text (technical design §8.4): what every page shares, and
### the start page. A message is named `ui-<where>-<what>`.

# The first link of every page. It moves the keyboard to the page's main content.
ui-skip-link = Skip to content

# The product's name, in the header of every page.
ui-brand = { -brand-name }

# The running version, in the footer of every page that shows the
# navigation. $version is the release's number, such as 0.3.0.
ui-version = Version { $version }

# The available update, on a line of its own in the header wherever it
# shows the navigation, when the daemon's release check found a newer
# release. The whole sentence is the link to that release's notes. $version
# is the release's number, such as 0.4.0.
ui-update-available = Version { $version } is available

# The page's status notice when the daemon now serves a different build than
# the one embedded in this page. It stays visible until the reader chooses to
# reload, which may discard what they are typing.
ui-updated-notice = { -brand-name } was updated. Reload the page to use the new version.

# The button in the update notice, which deliberately reloads the page.
ui-updated-reload = Reload to use the new version

# The start page's title, as the browser's tab and history show it.
ui-start-title = { -brand-name }

# The start page's heading: the one main heading of the page.
ui-start-heading = Welcome to { -brand-name }

# The start page's text above its list of plans.
ui-start-plans-body = These are the plans, with when each one runs next.

# What the start page says when there is no plan: the order a first plan is
# made in, in the web UI's own pages. A plan backs up to a repository, so it
# can't be added before one is connected.
ui-start-no-plans = There are no plans yet. To add one, connect a { -repository } on the Repositories page first, then add a plan for it on the Plans page. Each plan is listed here with its next run.

# The link from the start page, while it has no plans, to the repositories
# page, where the repository a first plan backs up to is connected.
ui-start-repositories-link = Connect a { -repository } on the Repositories page

# The link from the start page, while it has no plans, to the Plans page,
# where a plan is added.
ui-start-plans-link = Add a plan on the Plans page

# The link from the start page to where the format of a plan in config.toml is
# described: the project's technical design, on GitHub, outside this app. It is
# for an advanced user who writes the file instead of using the Plans page.
ui-start-plan-format-link = How to write a plan in { "config.toml" } by hand, on GitHub

# The start page's table of plans: its caption.
ui-start-caption = Plans

# The start page's column of plans. Its cells are the rows' headers.
ui-column-plan = Plan

# The start page's column of the instants plans run next on their schedule.
ui-column-next-run = Next run

# The column of the start page's plans table that holds what the user should know about a plan's configuration, shown only when a plan has something.
ui-column-notes = Notes

# The next run of a plan that has a schedule, while the scheduler has planned
# none: it hasn't yet, or the schedule has no run left.
ui-start-not-planned = Not planned yet

# The next run of a plan without a schedule: it runs only when someone starts
# it, which is done on the operations page.
ui-start-on-demand = Runs only when you start it

# The link from the start page to the operations page, where a plan's backup
# is started by hand.
ui-start-operations-link = Start a backup from the Operations page

# The warning banner every page shows on macOS while Ladderback hasn't been given Full Disk Access: what that costs, in one sentence. The banner's link to the steps follows it.
ui-full-disk-access-banner = macOS hasn't given { -brand-name } { -full-disk-access }, so backups leave out Mail, Messages, Safari and other programs' data.

# The banner's link to the start page, where the steps to turn Full Disk Access on are.
ui-full-disk-access-banner-link = How to fix this

# The start page's warning, when no notification rule would tell anyone that a backup of any scheduled plan failed. The link to how notifications are set up follows it.
ui-untold-failures = No notification rule tells anyone when a backup fails.

# The same warning when some scheduled plans' failed backups would be told and others' wouldn't: it names the others.
# $plans (text): the plans whose failures no rule tells, at most three, such as home, docs.
ui-untold-failures-plans = No notification rule tells anyone when a backup of { $plans } fails.

# The same warning when more than three plans' failed backups would go untold, while some other plan's would be told.
# $count (number): how many scheduled plans' failures no rule tells.
ui-untold-failures-count = { $count ->
    [one] No notification rule tells anyone when a backup of { $count } plan fails.
   *[other] No notification rule tells anyone when a backup of { $count } plans fails.
}

# The same warning when every scheduled plan's failed backups would be told, but some only through notification channels whose URL, token or password is in the system keyring. On Linux the service can run while the person is logged out, or where no keyring can ever be read (a system service, root, a container), so those failures may go untold then or always. It names those plans.
# $plans (text): the plans whose failures are told only through the keyring, at most three, such as home, docs.
ui-untold-failures-keyring-plans = Failures of { $plans } are told only through notification channels whose secrets are in the keyring, which { -brand-name } may not be able to read when you're not logged in. Keep those secrets in a file instead.

# The same warning when more than three plans' failures are told only through the keyring.
# $count (number): how many scheduled plans' failures are told only through the keyring.
ui-untold-failures-keyring-count = { $count ->
    [one] Failures of { $count } plan are told only through notification channels whose secrets are in the keyring, which { -brand-name } may not be able to read when you're not logged in. Keep those secrets in a file instead.
   *[other] Failures of { $count } plans are told only through notification channels whose secrets are in the keyring, which { -brand-name } may not be able to read when you're not logged in. Keep those secrets in a file instead.
}

# The warning's link to where setting up notifications in config.toml is described: the project's technical design, on GitHub, outside this app.
ui-untold-failures-link = Set up notifications

# The heading of the start page's steps, shown on macOS while Ladderback hasn't been given Full Disk Access, under the banner that warns of it. It names the steps' region.
ui-full-disk-access-heading = { -full-disk-access } is missing

# What the warning says under its heading, before its steps.
ui-full-disk-access-body = macOS hasn't given { -brand-name } { -full-disk-access }, so backups leave out Mail, Messages, Safari and other programs' data. Nothing can ask macOS for it: only you can turn it on, in System Settings.

# The warning's steps to turn Full Disk Access on, in order, as a numbered list. The first.
ui-full-disk-access-step-open = Open System Settings, then choose Privacy & Security.

# The second step.
ui-full-disk-access-step-pane = Choose { -full-disk-access }.

# The third step. "ladderback" is the name of the program's file, which Finder shows.
ui-full-disk-access-step-turn-on = Turn { -full-disk-access } on for { -brand-name }. If it isn't in the list, choose the add button, then the program { "ladderback" } that runs { -brand-name }.

# The fourth step: the button that asks Ladderback to look again is below the steps.
ui-full-disk-access-step-check = Come back to this page and check again.

# The warning's button, offered only to a browser on the same Mac as Ladderback: it opens System Settings at the Full Disk Access pane and shows Ladderback's program in Finder.
ui-full-disk-access-open = Open { -full-disk-access } settings

# Said once that button has opened System Settings.
ui-full-disk-access-opened = System Settings is open at { -full-disk-access }, and Finder shows the program { "ladderback" }, ready to drag into the list.

# The warning's button that asks Ladderback to look again whether it has Full Disk Access.
ui-full-disk-access-check = Check again

# Said when Ladderback looked again and still hasn't Full Disk Access: the warning stays.
ui-full-disk-access-still-missing = { -full-disk-access } is still missing.

# Said when Ladderback looked again and now has Full Disk Access: the warning is gone.
ui-full-disk-access-granted = { -brand-name } has { -full-disk-access } now.

# Said when Ladderback looked again and couldn't tell whether it has Full Disk Access, so the warning is gone.
ui-full-disk-access-unknown = { -brand-name } can't tell whether it has { -full-disk-access }, so the warning is gone.

# Said when a button of the warning got no answer from the daemon, so nothing changed.
ui-full-disk-access-unreachable = The daemon that serves this page did not answer, so nothing changed. Try again in a moment.

# The heading of the start page's notice, shown when the machine identifier the operating system gives this computer isn't the one recorded beside its machine ID: its data folder was made on another computer. It names the notice's region.
ui-copied-data-folder-heading = This data folder came from another computer

# What the notice says under its heading while the data folder is a copy. Forget, prune and adoption are the maintenance a copy doesn't run.
ui-copied-data-folder-body = { -brand-name } found that this computer isn't the one its data folder was made on: the folder was restored from a backup, or copied with a disk or a virtual machine. Backups run as usual. Forget, prune and adoption are stopped, so this computer can't remove the other computer's snapshots as if they were its own.

# What the notice says under its heading instead, while the copied data folder is a hub's: a hub takes no new machine ID, and only the recovery handover, run at this computer's terminal with the Recovery Kit's seed, records this computer (decision 137). `ladderback hub-recover` is typed as it is: keep it a string literal.
ui-copied-hub-body = { -brand-name } found that this computer isn't the one this { -hub }'s data folder was made on: the folder was restored from a backup, or copied with a disk or a virtual machine. Until the old { -hub } is known to be stopped or gone, this { -hub } is in recovery mode and grants and renews no lease, so two copies of the { -hub } can't give one repository to two { -machine(form: "other") }. If the old { -hub } is stopped or gone, stop this { -hub }'s daemon and run { "ladderback hub-recover" } at this computer's terminal with the seed of your Recovery Kit.

# The heading of the start page's notice, shown when the hub this computer paired with refused it, signed, as a second computer under its machine ID: the hub took another computer as this machine first. This computer may be the original, so the notice never says it is a copy. It names the notice's region.
ui-refused-machine-heading = Your { -hub } took another computer as this one

# What the notice says under its heading while the hub refuses this computer: the two ways back, as the hub's refusal names them. `ladderback pairing-token --forget-computer` is typed as it is: keep it a string literal.
ui-refused-machine-body = Your { -hub } refused this computer: it took another computer as this { -machine } first, as happens when a data folder is copied or the system is reinstalled. Backups run as usual, and their reports wait here until the { -hub } takes this computer. If this computer is the copy, take a new ID, restart { -brand-name } and pair it again. If it is the computer that should keep this ID, stop { -brand-name } on the other one or give that one a new ID, then stop the { -hub }'s daemon and run { "ladderback pairing-token --forget-computer" } with this { -machine }'s name on the { -hub }.

# The heading of the start page's notice, shown when the hub this computer paired with removed it, or someone rejected it on the hub while it waited for approval, signed. The hub never accepts this machine ID again. It names the notice's region.
ui-removed-machine-heading = Your { -hub } removed this computer

# What the notice says under its heading while the hub holds this computer removed: the way back is a new machine ID, paired again with a new token and approved again on the hub.
ui-removed-machine-body = Your { -hub } removed this computer, or someone rejected it while it waited for approval, and it no longer accepts this { -machine }'s ID. Backups run as usual, and their reports wait here. To report to the { -hub } again, take a new ID, restart { -brand-name } and pair it again with a new token.

# The notice's button for a machine its hub removed, which asks first, in a dialog. It is the same computer, so the button doesn't call it a new one.
ui-removed-machine-new-id = Take a new machine ID

# What that dialog says for a machine its hub removed: what happens to this computer's plans, its maintenance and the snapshots under the old machine ID, and what comes after the restart.
ui-removed-machine-review-body = This computer keeps its plans, and its backups carry the new ID once { -brand-name } restarts. It stops maintaining every repository it maintained: turn maintenance back on for each repository this computer should maintain. The snapshots under the old ID stay under it until you adopt them. Then pair this computer again with a new token from the { -hub }, whose owner approves it again.

# The notice's button, which asks first, in a dialog, before taking a new machine ID.
ui-copied-data-folder-new-id = This is a new computer: take a new ID

# The title of the dialog that asks before taking a new machine ID.
ui-copied-data-folder-review-title = Take a new machine ID?

# What that dialog says: what happens to this computer's plans, its maintenance and the snapshots taken under the old machine ID.
ui-copied-data-folder-review-body = This computer keeps its plans, and its backups carry the new ID once { -brand-name } restarts. It stops maintaining every repository it maintained: turn maintenance back on for each repository this computer should maintain. The snapshots under the old ID stay the other computer's.

# The dialog's button that takes the new machine ID.
ui-copied-data-folder-review-confirm = Take a new ID

# Said in the dialog while the new machine ID is being taken.
ui-copied-data-folder-review-taking = Taking a new machine ID…

# The heading of the notice once the new machine ID is taken, for a copied data folder or a computer its hub refused. It names the notice's region.
ui-copied-data-folder-taken-heading = New machine ID taken

# What the notice says under that heading: the new machine ID is used from the next start, and until then maintenance is stopped. A machine its hub refused maintained until the new ID was taken, so this never says it stays stopped.
ui-copied-data-folder-taken = Restart { -brand-name } to start using it: until then, forget, prune and adoption are stopped.

# Said politely once the new machine ID is taken, on its own, while focus moves to the notice's heading: the heading's words and the sentence under it, whole.
ui-copied-data-folder-taken-said = New machine ID taken. Restart { -brand-name } to start using it: until then, forget, prune and adoption are stopped.

# Said under that: taking the new ID turned maintenance off on each repository this computer maintained.
ui-copied-data-folder-maintenance-off = Maintenance is off on every repository this computer maintained. Once { -brand-name } has restarted, turn it back on for each repository this computer should maintain.

# The notice's link to the Settings page's restart, once the new machine ID is taken.
ui-copied-data-folder-restart = Restart { -brand-name }

# Said in the dialog when the request for a new machine ID got no answer from the daemon, so nothing changed.
ui-copied-data-folder-unreachable = The daemon that serves this page did not answer, so no new machine ID was taken. Try again in a moment.

# The title of the page shown for an address nothing serves: the browser's tab
# and history show it.
ui-not-found-title = Page not found – { -brand-name }

# The heading of that page: its one main heading.
ui-not-found-heading = Page not found

# The text of that page.
ui-not-found-body = There is nothing at this address.

# The link on that page back to the start page.
ui-not-found-link = Go to the start page

## The navigation every page shares.

# The accessible name of the navigation in the header, the list of links to the pages.
ui-nav-label = Pages

# The accessible name of the header's icon-only hamburger button, on a screen narrower than 58rem, that shows and hides the menu: every page's link and Sign out. The same name whether the menu shows or not.
ui-menu-button = Menu

# On a hub alone, the navigation's first link, to the dashboard of the machines the hub serves (its start page); current there and on each machine's page. "Machines" as in the glossary's term for a computer running Ladderback.
ui-nav-machines = Machines

# On a hub alone, the navigation's first link (ui-nav-machines) while machines need attention, by the dashboard's rule (ui-dashboard-summary): its words and its accessible name, the one count the header carries, in words. Keep "Machines" first.
# $attention (number): how many machines need attention, one or more.
ui-nav-machines-attention =
    { $attention ->
        [one] Machines ({ $attention } needs attention)
       *[other] Machines ({ $attention } need attention)
    }

# The navigation's link to the operations page.
ui-nav-operations = Operations

# The navigation's link to the Plans page.
ui-nav-plans = Plans

# The navigation's link to the "Pending changes" page, where a person approves or rejects the configuration changes an AI agent proposed.
ui-nav-proposals = Pending changes

# The navigation's link to the snapshots page.
ui-nav-snapshots = Snapshots

# The navigation's link to the repositories page.
ui-nav-repositories = Repositories

# The navigation's link to the Log page.
ui-nav-log = Log

# The navigation's link to the Settings page.
ui-nav-settings = Settings

# The words of the header's button that shows and hides the Settings menu, after the pages' links: a panel holding the links to the Settings and Log pages and, while signed in, Sign out. The name of that group of pages; the same whether the menu shows or not.
ui-settings-menu-button = Settings

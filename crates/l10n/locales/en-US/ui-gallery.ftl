## The component gallery, a development build's page for trying the shared
## components with the keyboard (technical design §4.5). A release build has no
## gallery, but its catalog carries these messages all the same.

# The gallery's title, as the browser's tab and history show it.
ui-gallery-title = Component gallery – { -brand-name }

# The gallery's heading: the one main heading of the page.
ui-gallery-heading = Component gallery

# The heading of the gallery's section on the announcer, the part of the page
# that tells a screen reader about changes.
ui-gallery-announcer-heading = Announcer

# The link from the gallery to the start page.
ui-gallery-start-link = Back to the start page

# The link from the gallery to an address nothing serves.
ui-gallery-missing-link = Open a page that does not exist

# The button that queues a polite message: one a screen reader says when it is
# idle.
ui-gallery-polite-button = Say politely: backup finished

# The button that queues a second, different polite message.
ui-gallery-polite-other-button = Say politely: { -machine } back online

# The button that sends an assertive message: one a screen reader says at once.
ui-gallery-assertive-button = Say urgently: restore failed

# The button that opens the modal stand-in, a dialog that makes the rest of the
# page inert.
ui-gallery-open-modal = Open the modal stand-in

# The button that closes the modal stand-in.
ui-gallery-close-modal = Close the modal stand-in

# The heading of the modal stand-in.
ui-gallery-modal-heading = Modal stand-in

# What the polite button announces.
ui-gallery-backup-finished = Backup finished.

# What the second polite button announces. The same word as the term -machine, written out because the sentence starts with a capital letter.
ui-gallery-agent-online = Machine back online.

# What the assertive button announces.
ui-gallery-restore-failed = Restore failed.

# The button inside the modal stand-in that queues a polite message while the
# modal is open.
ui-gallery-modal-polite-button = Say politely in the modal: backup finished

# The button inside the modal stand-in that queues an urgent message while the
# modal is open.
ui-gallery-modal-assertive-button = Say urgently in the modal: restore failed

## The component set's demos, below the announcer's section: one section per
## component (§4.5), each with demo data only.

# The heading of the gallery's dialog demo.
ui-gallery-dialog-heading = Dialog

# The button that opens the demo dialog.
ui-gallery-open-demo-dialog = Open the demo dialog

# The demo dialog's accessible name and heading.
ui-gallery-demo-dialog = Demo dialog

# A line of body text inside the demo dialog.
ui-gallery-demo-dialog-body = A dialog traps focus and returns it on close.

# The button inside the demo dialog that closes it.
ui-gallery-close-demo-dialog = Close the demo dialog

# The button that opens the demo warning, a dialog that hands Escape to the
# page, as the warning before a session ends unused does.
ui-gallery-open-demo-warning = Open the demo warning

# The demo warning's accessible name and heading.
ui-gallery-demo-warning = Demo warning

# What the demo warning says, which describes it.
ui-gallery-demo-warning-body = Escape keeps this warning open, as Keep the demo warning does. Answer the demo warning, and the page closes it.

# What the demo warning says when Escape or Keep the demo warning has kept it
# open.
ui-gallery-demo-warning-kept = The page keeps the demo warning open.

# The demo warning's button that has the page close it.
ui-gallery-answer-demo-warning = Answer the demo warning

# The demo warning's button that keeps it open, which it opens on.
ui-gallery-keep-demo-warning = Keep the demo warning

# The button that opens the demo setting's dialog while the setting is off.
# Changing the setting draws the button anew, and focus returns to the new one.
ui-gallery-turn-demo-setting-on = Turn the demo setting on

# The button that opens the demo setting's dialog while the setting is on.
ui-gallery-turn-demo-setting-off = Turn the demo setting off

# The demo setting dialog's accessible name and heading, at level 3.
ui-gallery-demo-setting = Demo setting

# What the demo setting dialog says, which describes it.
ui-gallery-demo-setting-body = Its button is drawn anew once the setting changes, and focus returns to the new one.

# The demo setting dialog's button that closes it and changes nothing, which it
# opens on.
ui-gallery-keep-demo-setting = Keep the demo setting

# The demo setting dialog's button that turns the setting on or off and closes
# it.
ui-gallery-change-demo-setting = Change the demo setting

# The heading of the gallery's table demo.
ui-gallery-table-heading = Table

# The legend of the table demo's choice of what its table shows.
ui-gallery-table-shows = Demo table shows

# A choice of the table demo: its rows.
ui-gallery-table-shows-rows = Demo rows

# A choice of the table demo: the rows on their way.
ui-gallery-table-shows-loading = Demo loading

# A choice of the table demo: no rows.
ui-gallery-table-shows-empty = Demo empty

# A choice of the table demo: rows that can't be read.
ui-gallery-table-shows-unreachable = Demo unreachable

# The caption of the table demo's table.
ui-gallery-table-caption = Demo folders

# The caption of the table demo's table in a narrow frame.
ui-gallery-table-narrow-caption = Demo folders in a narrow frame

# The caption of the table demo's table set right to left.
ui-gallery-table-rtl-caption = Demo folders, right to left

# Said in the table demo's place while its rows are on their way.
ui-gallery-table-loading = Loading the demo folders…

# Said in the table demo's place when it has no rows.
ui-gallery-table-empty = No demo folders yet.

# Said in the table demo's place when its rows can't be read.
ui-gallery-table-unreachable = Ladderback can't be reached, so no demo folders show.

# A demo folder's name, a row of the table demo.
ui-gallery-table-photos = photos

# A demo folder's name, a row of the table demo.
ui-gallery-table-music = music

# A demo folder's name, a row of the table demo.
ui-gallery-table-documents = documents

# A demo folder's name, a row of the table demo.
ui-gallery-table-notes = notes

# The table demo's column of folder names, each row's header.
ui-gallery-table-name = Name

# The table demo's column of what each folder is, which the table always shows: the reader can't hide it.
ui-gallery-table-kind = Kind

# What each demo folder is, in the table demo's Kind column.
ui-gallery-table-folder = Folder

# The table demo's column of folder sizes.
ui-gallery-table-size-column = Size

# The table demo's column of when each folder changed.
ui-gallery-table-changed = Changed

# The table demo's column of each folder's number of files.
ui-gallery-table-files-column = Files

# The table demo's column of each row's action.
ui-gallery-table-actions = Actions

# The header of the table demo's footer row, which adds up its columns.
ui-gallery-table-total = Total

# A demo folder's size.
# $size (size): the size, such as 4.2 GiB.
ui-gallery-table-size = { $size }

# When a demo folder changed, a day.
# $when (instant): when it changed.
ui-gallery-table-changed-on = { DATETIME($when, dateStyle: "medium") }

# A demo folder's number of files.
# $count (number): how many files.
ui-gallery-table-files = { $count }

# A row's action in the table demo, named with its row: it adds a file to the folder.
# $folder (text): the folder's name.
ui-gallery-table-add-file = Add a file to { $folder }

# A note under a demo folder's row in the narrow and right-to-left table demos: a line across the table, its words too long for any column. It names its folder first.
# $folder (text): the folder's name.
ui-gallery-table-note = { $folder } is copied to a second drive each night, so a file added to it today reaches that drive by tomorrow morning.

# The button in the table demo's Name header that sorts the rows by name.
ui-gallery-table-sort-name = Sort by name

# Announced politely when the table demo is sorted by name, A first.
ui-gallery-table-sorted-name-up = Sorted by name, A to Z.

# Announced politely when the table demo is sorted by name, Z first.
ui-gallery-table-sorted-name-down = Sorted by name, Z to A.

# The button in the table demo's Size header that sorts the rows by size.
ui-gallery-table-sort-size = Sort by size

# Announced politely when the table demo is sorted by size, the smallest first.
ui-gallery-table-sorted-size-up = Sorted by size, smallest first.

# Announced politely when the table demo is sorted by size, the largest first.
ui-gallery-table-sorted-size-down = Sorted by size, largest first.

# The button in the table demo's Changed header that sorts the rows by when they changed.
ui-gallery-table-sort-changed = Sort by changed

# Announced politely when the table demo is sorted by when its folders changed, the oldest first.
ui-gallery-table-sorted-changed-up = Sorted by changed, oldest first.

# Announced politely when the table demo is sorted by when its folders changed, the newest first.
ui-gallery-table-sorted-changed-down = Sorted by changed, newest first.

# The button in the table demo's Files header that sorts the rows by their number of files.
ui-gallery-table-sort-files = Sort by files

# Announced politely when the table demo is sorted by files, the fewest first.
ui-gallery-table-sorted-files-up = Sorted by files, fewest first.

# Announced politely when the table demo is sorted by files, the most first.
ui-gallery-table-sorted-files-down = Sorted by files, most first.

# The heading of the gallery's live table demo (§4.5): a table whose status
# column a live update changes, so a changed row is marked until it is seen.
ui-gallery-live-table-heading = Live table

# The caption of the live table demo, and the name of its frame.
ui-gallery-live-table-caption = Demo jobs

# The header of the live table demo's row header column: each row's job.
ui-gallery-live-table-job = Job

# The header of the live table demo's status column, the one a change marks.
ui-gallery-live-table-status = Status

# A demo job's status before it starts.
ui-gallery-live-table-waiting = Waiting

# A demo job's status while it runs.
ui-gallery-live-table-running = Running

# A demo job's status once it has finished.
ui-gallery-live-table-done = Done

# The button that moves the next demo job's status on, as a live update
# would: waiting, then running, then done.
ui-gallery-live-table-change = Change a demo status

# The toggle button in each row of the live table demo, a control a keyboard
# can move focus into the row with.
# $job (string): the demo job's name, "photos".
ui-gallery-live-table-star = Star { $job }

# The button in each row of the live table demo that moves its own job's
# status on, which, sorted by status, moves the row.
# $job (string): the demo job's name, "photos".
ui-gallery-live-table-move-on = Move { $job } on

# The button in each row of the live table demo that takes the row out of
# the table.
# $job (string): the demo job's name, "photos".
ui-gallery-live-table-remove = Remove { $job }

# The button in the live table demo's Status header that sorts the rows by
# status.
ui-gallery-live-table-sort-status = Sort by status

# Announced politely when the live table demo is sorted by status, waiting
# first.
ui-gallery-live-table-sorted-status-up = Sorted by status, waiting first.

# Announced politely when the live table demo is sorted by status, done
# first.
ui-gallery-live-table-sorted-status-down = Sorted by status, done first.

# The heading of the live table demo's last column, a link to another site
# in each row.
ui-gallery-live-table-guide = Guide

# The link to another site in each row of the live table demo, rustic's
# documentation.
# $job (string): the demo job's name, "photos".
ui-gallery-live-table-guide-link = rustic's guide for { $job }

# The heading of the gallery's link demo (§4.5): a link to a page of the
# app, to the page it is on, to another site, inside a sentence and inside a
# status sentence, and right to left.
ui-gallery-link-heading = Link

# The demo link to the start page, a page of the app.
ui-gallery-link-start = Demo link to the start page

# The demo link to the gallery itself, the page the reader is on.
ui-gallery-link-here = Demo link to this page

# The demo link to another site, rustic's documentation.
ui-gallery-link-outside = Demo rustic documentation

# The demo link to another site, in a line set right to left.
ui-gallery-link-outside-rtl = Demo rustic documentation, right to left

# A sentence with a link inside it; $link is the link's words
# (ui-gallery-link-in-sentence-link).
ui-gallery-link-in-sentence = Read { $link } before you write a demo plan.

# The words of the link inside ui-gallery-link-in-sentence.
ui-gallery-link-in-sentence-link = the demo plan format

# A status sentence in the Error tone with a link inside it, drawn in the
# sentence's color; $link is the link's words (ui-gallery-link-status-link).
ui-gallery-link-status = The demo check failed: { $link } says why.

# The words of the link inside ui-gallery-link-status.
ui-gallery-link-status-link = the demo log

# A link standing alone in the link demo's list of links, to the gallery
# itself, the page the reader is on.
ui-gallery-link-standing-here = Demo standing link to this page

# A link standing alone in the link demo's list of links, to the start page.
ui-gallery-link-standing-start = Demo standing link to the start page

# The heading of the gallery's alert demo (§4.5): an inline message in each
# tone, one with a link inside it and one the reader can dismiss.
ui-gallery-alert-heading = Alert

# The demo alert in the Primary tone, information.
ui-gallery-alert-information = The demo plan backs up the demo folder every night.

# The demo alert in the Success tone.
ui-gallery-alert-success = The demo backup finished and added 12 files.

# The demo alert in the Warning tone, with a link inside it, drawn in the
# alert's text color; $link is the link's words
# (ui-gallery-alert-warning-link).
ui-gallery-alert-warning = The demo repository hasn't been checked in 30 days: { $link } lists its last runs.

# The words of the link inside ui-gallery-alert-warning.
ui-gallery-alert-warning-link = the demo operations

# The demo alert in the Error tone, with a long path in it that wraps on a
# small screen.
ui-gallery-alert-error = The demo repository at /srv/demo-backups/ladderback-demo-repository couldn't be read, so nothing was backed up.

# The demo alert the reader can dismiss with its button.
ui-gallery-alert-dismissible = This demo notice goes when you dismiss it.

# A demo button that brings the dismissed demo notice back, unavailable
# while the notice shows; focus moves to it when the notice is dismissed.
ui-gallery-alert-show = Show the demo notice again

# The heading of the gallery's text field demo (§4.5): every kind, size and
# state of the shared text field.
ui-gallery-text-field-heading = Text field

# The label of the demo text field whose error a button shows and clears.
ui-gallery-repository-name = Repository name

# The hint under that demo text field, describing its input.
ui-gallery-repository-hint = The name of the repository to check.

# The button that checks that demo text field.
ui-gallery-check-repository = Check the repository name

# The error that demo text field shows when its input is empty.
ui-gallery-repository-required = A repository name is required.

# The label of the demo text field of many lines, which takes one entry a
# line.
ui-gallery-demo-folders = Demo folders

# The hint under the demo text field of many lines, describing its input.
ui-gallery-demo-folders-hint = One folder or file a line.

# The button that checks the demo text field of many lines.
ui-gallery-check-folders = Check the demo folders

# The error the demo text field of many lines shows.
ui-gallery-folders-required = Enter at least one folder.

# The heading of the gallery's checkbox demo.
ui-gallery-checkbox-heading = Checkbox

# The label of the demo checkbox that starts off.
ui-gallery-demo-notification = Send a demo notification

# The description under the demo checkbox that starts off.
ui-gallery-demo-notification-hint = A demo choice: turning it on changes nothing.

# The label of the demo checkbox that starts on. It has no description.
ui-gallery-demo-log = Keep the demo log

# The label of the third demo checkbox, which shows a checkbox's error: it starts off.
ui-gallery-demo-terms = Accept the demo terms

# The description under the third demo checkbox.
ui-gallery-demo-terms-hint = The demo terms change nothing.

# The error the third demo checkbox shows under its description, as a form would once checked.
ui-gallery-demo-terms-error = Accept the demo terms to go on.

# The heading of the gallery's radio group demo.
ui-gallery-radio-heading = Radio group

# The legend of the demo radio group, which names the group.
ui-gallery-demo-frequency = Demo check frequency

# The description under the demo radio group's legend.
ui-gallery-demo-frequency-hint = A demo choice: choosing one changes nothing.

# The first choice of the demo radio group.
ui-gallery-demo-daily = Every day

# The second choice of the demo radio group, the one chosen as the demo opens.
ui-gallery-demo-weekly = Every week

# The third choice of the demo radio group.
ui-gallery-demo-monthly = Every month

# The legend of the second demo radio group, whose choices are named in other languages.
ui-gallery-demo-language = Demo language

# A choice of the second demo radio group: the name of English, written in English. Not translated.
ui-gallery-demo-english = { "English" }

# A choice of the second demo radio group: the name of Japanese, written in Japanese, which the group marks as Japanese. Not translated.
ui-gallery-demo-japanese = { "日本語" }

# A choice of the second demo radio group: the name of Arabic, written in Arabic, which the group marks as Arabic, running right to left. Not translated.
ui-gallery-demo-arabic = { "العربية" }

# The legend of the third demo radio group, which shows a group's error: no choice is made in it.
ui-gallery-demo-window = Demo backup window

# The first choice of the third demo radio group.
ui-gallery-demo-mornings = Mornings

# The second choice of the third demo radio group.
ui-gallery-demo-evenings = Evenings

# The error the third demo radio group shows under its legend, as a form would once checked.
ui-gallery-demo-window-error = Choose a demo backup window.

# The heading of the gallery's status badge demo.
ui-gallery-badge-heading = Status badge

# The empty badge of the status badge demo: a badge with nothing to tell.
ui-gallery-badge-empty = Empty

# The heading of the gallery's badge demo: the shared badge, a count or a tag on a pill.
ui-gallery-badges-heading = Badge

# A badge of the badge demo that counts something: the changes a demo plan has waiting. The words say what the number counts.
# $count (number): how many changes wait, 3 in the demo.
ui-gallery-badges-pending = Pending changes { $count }

# A badge of the badge demo that names something: a tag a demo snapshot carries.
ui-gallery-badges-tag = Demo tag

# A badge of the badge demo whose words are long enough to wrap on a small screen with larger text.
ui-gallery-badges-long = Kept by the demo plan's retention rules

# The heading of the gallery's demo of the shared vocabulary (§4.5): the
# tones, sizes and placements every shared component takes.
ui-gallery-vocabulary-heading = Shared vocabulary

# The headings of the vocabulary demo's four lists, which name the lists
# too. Status pairs lists Success, Warning and Error again, each in its words
# on its fill: the two colors a part tinted in that status takes.
ui-gallery-tones-heading = Tones
ui-gallery-status-pairs-heading = Status pairs
ui-gallery-sizes-heading = Sizes
ui-gallery-placements-heading = Placements

# The tones, each written in its own color beside a swatch of it: Primary is
# the accent for action, Secondary the neutral one, Success, Warning and
# Error the three status colors, and Inherit the color of the text around a
# part, such as a spinner in a button.
ui-gallery-tone-primary = Primary
ui-gallery-tone-secondary = Secondary
ui-gallery-tone-success = Success
ui-gallery-tone-warning = Warning
ui-gallery-tone-error = Error
ui-gallery-tone-inherit = Inherit

# The sizes, each beside a swatch drawn at that size, smallest first.
ui-gallery-size-small = Small
ui-gallery-size-medium = Medium
ui-gallery-size-large = Large
ui-gallery-size-xlarge = Extra large

# The placements, each beside a swatch placed so in its line: in the line of
# text, or on a line of its own at its start, in its middle or at its end,
# in the page's direction.
ui-gallery-placement-inline = Inline
ui-gallery-placement-start = Start
ui-gallery-placement-center = Center
ui-gallery-placement-end = End

# The heading of the gallery's progress demo.
ui-gallery-progress-heading = Progress

# The demo progress bar's accessible name.
ui-gallery-demo-backup-progress = Demo backup progress

# The button that advances the demo progress.
ui-gallery-advance-progress = Advance the demo progress

# The accessible name of the demo progress bar whose size isn't known.
ui-gallery-demo-unknown-progress = Demo progress of unknown size

# The accessible name of the demo progress bar whose text names the step a
# running operation is in.
ui-gallery-demo-step-progress = Demo progress of a step

# The names of the demo's progress bars, each 60% done, one for each size of
# the shared vocabulary (Small, Medium, Large, Extra large), then one for each
# of its tones. The size and tone names match the vocabulary demo's.
ui-gallery-progress-small = Demo progress at the Small size
ui-gallery-progress-medium = Demo progress at the Medium size
ui-gallery-progress-large = Demo progress at the Large size
ui-gallery-progress-xlarge = Demo progress at the Extra large size
ui-gallery-progress-primary = Demo progress in the Primary tone
ui-gallery-progress-secondary = Demo progress in the Secondary tone
ui-gallery-progress-success = Demo progress in the Success tone
ui-gallery-progress-warning = Demo progress in the Warning tone
ui-gallery-progress-error = Demo progress in the Error tone
ui-gallery-progress-inherit = Demo progress in the Inherit tone

# What two demo progress bars show in their step's place and are named by:
# the words their page gives of what runs, one 60% done and one of unknown size.
ui-gallery-progress-doing = Backing up the demo documents
ui-gallery-progress-doing-unknown = Backing up the demo photos

# The name the page gives those two bars, which their words of what runs
# stand in for, so the demo shows the words win.
ui-gallery-progress-doing-label = Demo progress of what runs

# The heading of the gallery's toast demo.
ui-gallery-toast-heading = Toast

# The button that saves the demo settings and shows a toast.
ui-gallery-save-settings = Save the demo settings

# The toast shown after the demo settings are saved.
ui-gallery-settings-saved = Settings saved.

# The button that queues a demo check and shows an information toast.
ui-gallery-queue-check = Queue a demo check

# The information toast shown after the demo check is queued.
ui-gallery-check-queued = Demo check queued.

# The button that backs up the demo plan and shows a warning toast.
ui-gallery-back-up-plan = Back up the demo plan

# The warning toast shown after the demo backup finishes with warnings.
ui-gallery-backup-warned = Demo backup finished with warnings: 2 files couldn't be read.

# The button that restores the demo snapshot and shows an error toast.
ui-gallery-restore-snapshot = Restore the demo snapshot

# The error toast shown after the demo restore fails.
ui-gallery-demo-restore-failed = The demo restore failed.

# The alert that keeps the demo restore's failure on the page, under its
# toast: what failed, why, and what to do.
ui-gallery-demo-restore-failed-detail = The demo restore failed: its target folder can't be written to. Choose another folder and restore again.

# The heading of the gallery's review dialog demo.
ui-gallery-review-heading = Review dialog

# The button that opens the review demo that has something to confirm.
ui-gallery-open-review = Open a demo review

# The button that opens the review demo that has nothing to do.
ui-gallery-open-empty-review = Open an empty demo review

# The accessible name and heading of the review demo that has something to confirm.
ui-gallery-demo-review = Demo review to confirm

# What the review demo that has something to confirm says it is about.
ui-gallery-demo-review-body = Nothing changes until you confirm this demo review.

# The button inside that review demo that confirms it.
ui-gallery-confirm-demo-review = Confirm the demo review

# The second confirm button inside that review demo, after the first: a
# review with two ways to go ahead, as Settings' restart has (once they
# finish, or now).
ui-gallery-also-demo-review = Confirm the demo review now

# Announced politely when the demo review is confirmed.
ui-gallery-demo-review-confirmed = Demo review confirmed.

# The accessible name and heading of the review demo that has nothing to do.
ui-gallery-demo-empty-review = Demo review with nothing to do

# What the review demo that has nothing to do says.
ui-gallery-demo-empty-review-body = There is nothing to change.

# The button that opens the review demo that starts on a button of its own.
ui-gallery-open-secret-review = Open a demo secret

# The accessible name and heading of the review demo that starts on a button of its own, as a dialog that shows a secret once does.
ui-gallery-demo-secret-review = Demo secret shown once

# What the review demo that starts on a button of its own says.
ui-gallery-demo-secret-review-body = This demo secret is shown only once.

# The button inside that review demo that focus starts on. The demo shows only where focus starts: pressing it does nothing.
ui-gallery-copy-demo-secret = Copy the demo secret

# The button that opens the review demo that is held: it can't be confirmed yet, and says why.
ui-gallery-open-held-review = Open a held demo review

# The accessible name and heading of the held review demo.
ui-gallery-demo-held-review = Demo review on hold

# What the held review demo says first.
ui-gallery-demo-held-review-body = This demo review can't be confirmed yet. Nothing runs.

# The held review demo's confirm button, which says why it is held when pressed.
ui-gallery-confirm-held-review = Confirm the held demo review

# Why the held review demo can't be confirmed, shown beside its confirm button and said when it is pressed.
ui-gallery-demo-held-review-reason = The demo review waits for something that never comes.

# The button that opens the review demo with a step of its own inside, which Escape goes back from before it closes the review.
ui-gallery-open-step-review = Open a demo review with a step

# The accessible name and heading of the review demo with a step of its own.
ui-gallery-demo-step-review = Demo review with a step

# What the review demo with a step of its own says first.
ui-gallery-demo-step-review-body = Escape goes back from the demo step before it closes this demo review.

# The button inside the review demo with a step of its own that takes the step.
ui-gallery-take-demo-step = Take the demo step

# What the review demo with a step of its own says while the step is taken.
ui-gallery-demo-step-taken = You took the demo step. Escape goes back from it.

# The heading of the pause control's demo.
ui-gallery-pause-heading = Pause control

# The demo's pause control: it pauses the demo's own updates.
ui-gallery-pause-demo = Pause the demo updates

# A button that ends a demo run: said at once while updates are not paused,
# counted while they are.
ui-gallery-finish-demo-run = Finish a demo run

# The heading of the gallery's demo of the tree (§4.5): a snapshot's folders
# and files, each folder read as it is opened.
ui-gallery-tree-heading = Tree

# The name of the demo tree.
ui-gallery-demo-tree = Demo snapshot

# The names of the demo tree's folders and files: made-up names, as a
# snapshot's would be.
ui-gallery-tree-documents = documents
ui-gallery-tree-empty = empty
ui-gallery-tree-many = many
ui-gallery-tree-slow = slow
ui-gallery-tree-unreadable = unreadable
ui-gallery-tree-readme = readme.txt
ui-gallery-tree-notes = notes.txt
ui-gallery-tree-report = report.txt
ui-gallery-tree-alpha = alpha.txt
ui-gallery-tree-bravo = bravo.txt
ui-gallery-tree-charlie = charlie.txt
ui-gallery-tree-delta = delta.txt
ui-gallery-tree-echo = echo.txt
ui-gallery-tree-latest = latest
ui-gallery-tree-pipe = pipe

# The shown name of a demo file whose name holds U+202E, which would show
# its "txt.exe" reversed: the daemon makes the character visible (decision
# 102), and the row is named by this, not by the file's key.
ui-gallery-tree-shown = abc[U+202E]txt.exe

# The name of a demo file written right to left: "notes.txt" in Hebrew.
ui-gallery-tree-written-rtl = הערות.txt

# What the demo tree says when its folder "unreadable" is opened.
ui-gallery-tree-unreadable-said = The demo folder could not be read.

# The heading of the gallery's spinner demo (§4.5): the drawing that turns
# while a page waits for something it can't show yet.
ui-gallery-spinner-heading = Spinner

# The text of a line in the gallery's spinner demo, a step of a longer task,
# which the first spinner and its label follow on the same line.
ui-gallery-spinner-step = Step 2 of 3:

# The label beside the demo's first spinner, as a page would show it while it
# reads a list.
ui-gallery-spinner-loading = Loading the demo snapshots…

# The names of the demo's spinners that show no label, one for each size of
# the shared vocabulary (Small, Medium, Large, Extra large): a screen reader
# reads them as images. The size names match the vocabulary demo's.
ui-gallery-spinner-small = Demo spinner at the Small size
ui-gallery-spinner-medium = Demo spinner at the Medium size
ui-gallery-spinner-large = Demo spinner at the Large size
ui-gallery-spinner-xlarge = Demo spinner at the Extra large size

# The names of the demo's spinners that show no label, one for each tone of
# the shared vocabulary. The tone names match the vocabulary demo's.
ui-gallery-spinner-primary = Demo spinner in the Primary tone
ui-gallery-spinner-secondary = Demo spinner in the Secondary tone
ui-gallery-spinner-success = Demo spinner in the Success tone
ui-gallery-spinner-warning = Demo spinner in the Warning tone
ui-gallery-spinner-error = Demo spinner in the Error tone
ui-gallery-spinner-inherit = Demo spinner in the Inherit tone

# The labels of the demo's spinners on lines of their own, each saying where
# on its line it sits.
ui-gallery-spinner-start = Loading at the start of the line…
ui-gallery-spinner-center = Loading in the middle of the line…
ui-gallery-spinner-end = Loading at the end of the line…

# A demo button busy with the save it started: its label names the action,
# as a busy button's does, and a spinner a screen reader skips stands before
# it.
ui-gallery-spinner-save = Save the demo notes

# The heading of the gallery's fingerprint demo (§4.5): a key's fingerprint
# in groups of four, spoken a character at a time.
ui-gallery-fingerprint-heading = Fingerprint

# The name of the demo's fingerprint, the shape of a hub key's.
ui-gallery-fingerprint-name = Demo { -hub } key fingerprint

# The heading of the gallery's time text demo (§4.5): instants shown as their ages
# against a fixed clock, one that can't be read as it came.
ui-gallery-time-text-heading = Time text

# The heading of the gallery's footer demo (§4.5): the running version at
# the foot of every page.
ui-gallery-footer-heading = Footer

# The heading of the gallery's machine card demo (§4.5): a machine at a
# glance, as the hub's dashboard shows one.
ui-gallery-machine-card-heading = Machine card

# The heading of the gallery's card demo (§4.5): the shared frame of a
# summary of one thing, under The Summary Card Rule.
ui-gallery-card-heading = Card

# The heading of the demo's first card, which holds words alone.
ui-gallery-card-plain = Demo summary

# The words of the demo's first card.
ui-gallery-card-plain-words = How one thing stands, at a glance.

# The heading of the demo's second card, a link to the start page, whose
# controls follow its words.
ui-gallery-card-controls = Demo summary with controls

# The words of the demo's second card.
ui-gallery-card-controls-words = Its controls follow its words, each named by what it acts on.

# The words of the second card's button, which does nothing, named by the
# card it acts on.
ui-gallery-card-action = Act on the demo summary with controls

# Why the demo's second card needs attention, after its Failed badge.
ui-gallery-card-attention = Its demo check failed.

# The button of the second card's disclosure menu, which ends its actions,
# named by the card it acts on.
ui-gallery-card-menu = More for the demo summary with controls

# The one row of the second card's menu, a button that does nothing.
ui-gallery-card-menu-row = Demo row of the card's menu

# The heading of the demo's third card, at level 2, as the dashboard's cards are.
ui-gallery-card-level-two = Demo summary at level 2

# The words of the demo's third card.
ui-gallery-card-level-two-words = Its title stands at level 2, as on a dashboard.

# The heading of the gallery's disclosure menu demo (§4.5): buttons that
# show and hide a panel of links under them, as the header's Settings menu.
ui-gallery-disclosure-menu-heading = Disclosure menu

# The words of the demo's second menu's button, whose panel holds a link to
# the gallery itself, the page the reader is on.
ui-gallery-disclosure-menu-pages = Demo pages

# The words of the demo's first menu's button, whose panel holds a link to
# another page.
ui-gallery-disclosure-menu-other = Demo other pages

# A row of the second menu: a link to the gallery itself.
ui-gallery-disclosure-menu-here = Demo menu link to this page

# A row of the second menu: a link to the start page.
ui-gallery-disclosure-menu-start = Demo menu link to the start page

# The second menu's last row: a button, which does nothing in the demo.
ui-gallery-disclosure-menu-action = Demo menu action

# The first menu's row: a link to the Log page.
ui-gallery-disclosure-menu-log = Demo menu link to the log

# A button after the demo's menus, where focus goes when it leaves them;
# it does nothing.
ui-gallery-disclosure-menu-after = Demo after the menu

# The heading of the gallery's busy disclosure menu demo (§4.5): a menu at
# work for a row pressed, as the hub card's Back up menu is while a start is
# on its way.
ui-gallery-disclosure-menu-busy-heading = Busy disclosure menu

# The words of the busy demo menu's button.
ui-gallery-disclosure-menu-busy = Demo busy pages

# The busy demo menu's row: a button, which does nothing in the demo.
ui-gallery-disclosure-menu-busy-action = Demo busy menu action

# What describes the busy demo menu's button, as a page says what a row's
# press is doing.
ui-gallery-disclosure-menu-busy-note = Demo menu at work.

# The heading of the gallery's navigation bar demo (§4.5): a brand, a few
# pages' links and a group of rows behind a button, one line where they fit
# and behind a hamburger where they don't, as the header's.
ui-gallery-navigation-bar-heading = Navigation bar

# The name of the demo's navigation, told apart from the header's.
ui-gallery-navigation-bar-label = Demo navigation

# The demo's brand: a link to the start page.
ui-gallery-navigation-bar-brand = Demo brand

# The name of the demo's hamburger button, told apart from the header's
# Menu button.
ui-gallery-navigation-bar-menu = Demo menu

# A page of the demo's navigation: a link to the gallery itself, the page
# the reader is on.
ui-gallery-navigation-bar-here = Demo bar link to this page

# A page of the demo's navigation: a link to the Plans page.
ui-gallery-navigation-bar-plans = Demo bar link to the plans

# The words of the button of the demo's group of rows, as the header's
# Settings button.
ui-gallery-navigation-bar-group = Demo more pages

# The group's page: a link to the Log page.
ui-gallery-navigation-bar-log = Demo bar link to the log

# The group's last row, under a hairline: a button, which does nothing in
# the demo.
ui-gallery-navigation-bar-action = Demo bar action

# A button after the demo's navigation bar, where focus goes when it leaves
# the bar; it does nothing.
ui-gallery-navigation-bar-after = Demo after the bar

# The heading of the gallery's steps demo (§4.5): a process's steps in
# order, each with its state, and where the process has reached.
ui-gallery-steps-heading = Steps

# The name of the demo's first list of steps: a demo of moving the hub, with
# its five steps, one of them a long name that wraps.
ui-gallery-steps-move = Demo { -hub } move
ui-gallery-steps-check = Check
ui-gallery-steps-copy = Copy
ui-gallery-steps-commit = Commit the demo move once every demo snapshot has reached the new { -hub }
ui-gallery-steps-switch = Switch the { -machine(form: "other") }
ui-gallery-steps-clean-up = Clean up

# The button that moves the demo hub move on to its next step, and from its
# end back to its first.
ui-gallery-steps-advance = Advance the demo { -hub } move

# The name of the demo's second list of steps: a demo of pairing a machine,
# which failed at its second step.
ui-gallery-steps-pairing = Demo pairing
ui-gallery-steps-token = Token
ui-gallery-steps-connect = Connect
ui-gallery-steps-approval = Approval

# The heading of the gallery's skeleton demo (§4.5): the still shape of
# content on its way, which a screen reader skips.
ui-gallery-skeleton-heading = Skeleton
ui-gallery-card-skeleton-heading = Card skeleton

# The words the demo's busy region shows beside its skeleton while its
# content, a demo backup plan, is on its way: the wait said in words.
ui-gallery-skeleton-loading = Loading the demo plan…

# The demo plan once it has come, in place of the words above: its name,
# then three short lines, which take the place of the skeleton's three.
ui-gallery-skeleton-plan = Demo plan: home
ui-gallery-skeleton-folder = Backs up the demo folder.
ui-gallery-skeleton-schedule = Runs every night.
ui-gallery-skeleton-keeps = Keeps a week of snapshots.

# A demo toggle button that brings the demo plan in place of its skeleton,
# pressed while the plan shows; pressing it again shows the wait again.
ui-gallery-skeleton-show = Show the demo plan

# The heading of the gallery's banner demo (§4.5): a page-wide notice in
# each tone it takes, one with a long path in it and one the reader can
# dismiss, which this browser then remembers.
ui-gallery-banner-heading = Banner

# The demo banner in the Primary tone, information.
ui-gallery-banner-information = The demo daemon looks for a newer release once a day.

# The demo banner in the Warning tone, with a long path in it that wraps on
# a small screen.
ui-gallery-banner-warning = The demo data folder at /srv/demo-data/ladderback-demo-data-folder is almost full, so the demo backups may soon stop.

# The demo banner the reader can dismiss with its button. The browser keeps
# the last edition dismissed, and the demo shows any other edition again.
ui-gallery-banner-dismissible = A demo update is ready. This browser remembers the last edition dismissed, and shows any other.

# A demo button that shows a newer edition of the dismissible demo notice,
# which a dismissal of the one before doesn't hide; focus moves to it when
# the notice is dismissed.
ui-gallery-banner-newer = Show a newer demo notice

# The heading of the gallery's icon demo (§4.5): one Lucide glyph, beside
# words or inside a control.
ui-gallery-icon-heading = Icon

# The words of a line in the gallery's icon demo, which a clock icon
# stands before as decoration.
ui-gallery-icon-line = The next demo backup starts at 02:00 every night.

# The names of the demo's icons that a label names, one for each size of
# the shared vocabulary (Small, Medium, Large, Extra large): a screen reader
# reads them as images. The size names match the vocabulary demo's.
ui-gallery-icon-small = Demo icon at the Small size
ui-gallery-icon-medium = Demo icon at the Medium size
ui-gallery-icon-large = Demo icon at the Large size
ui-gallery-icon-xlarge = Demo icon at the Extra large size

# The name of a demo toggle button that shows only an icon (a bell, crossed
# out while it is off): the button's own label, which a screen reader reads
# as its name, pressed or not. Pressing it turns the demo's notifications
# on or off, and nothing else.
ui-gallery-icon-notifications = Demo notifications

# The heading of the gallery's button demo (§4.5).
ui-gallery-button-heading = Button

# The demo's buttons in each appearance (Filled, Outlined, Ghost) and each
# tone of the shared vocabulary, each named by the two in words, so its
# color never says them alone. A Filled button has no Inherit tone. The
# appearance and tone names are the component's and the vocabulary's.
ui-gallery-button-filled-primary = Filled Primary
ui-gallery-button-filled-secondary = Filled Secondary
ui-gallery-button-filled-success = Filled Success
ui-gallery-button-filled-warning = Filled Warning
ui-gallery-button-filled-error = Filled Error
ui-gallery-button-outlined-primary = Outlined Primary
ui-gallery-button-outlined-secondary = Outlined Secondary
ui-gallery-button-outlined-success = Outlined Success
ui-gallery-button-outlined-warning = Outlined Warning
ui-gallery-button-outlined-error = Outlined Error
ui-gallery-button-outlined-inherit = Outlined Inherit
ui-gallery-button-ghost-primary = Ghost Primary
ui-gallery-button-ghost-secondary = Ghost Secondary
ui-gallery-button-ghost-success = Ghost Success
ui-gallery-button-ghost-warning = Ghost Warning
ui-gallery-button-ghost-error = Ghost Error
ui-gallery-button-ghost-inherit = Ghost Inherit

# The demo's buttons at each size of the shared vocabulary (Small, Medium,
# Large, Extra large). The size names match the vocabulary demo's.
ui-gallery-button-small = Demo button at the Small size
ui-gallery-button-medium = Demo button at the Medium size
ui-gallery-button-large = Demo button at the Large size
ui-gallery-button-xlarge = Demo button at the Extra large size

# A demo button with an icon (a calendar with a plus) before its label.
ui-gallery-button-schedule = Schedule a demo backup

# The names of the demo's icon-only buttons (an "i" in a circle), one at
# each size: a screen reader reads each as the button's name.
ui-gallery-button-details-small = Demo details at the Small size
ui-gallery-button-details-medium = Demo details at the Medium size
ui-gallery-button-details-large = Demo details at the Large size
ui-gallery-button-details-xlarge = Demo details at the Extra large size

# Three demo buttons that turn busy together: one with only its label, one
# with an icon (a circle with a check) and one with only an icon (an arrow
# turning round a clock), which this names.
ui-gallery-button-save = Save the demo plan
ui-gallery-button-check = Check the demo repository
ui-gallery-button-refresh = Refresh the demo

# A demo toggle button that makes the three buttons above busy while it is
# pressed, and lets them go when it is pressed again.
ui-gallery-button-working = Demo work in progress

# A demo button whose words change each time it is pressed, from the first
# to the second and back, keeping the room of the longer.
ui-gallery-button-relabel-start = Start a demo backup
ui-gallery-button-relabel-queue = Queue a demo backup after the one that runs now

# A demo button that can't be used: it stays in the Tab order and ignores
# presses.
ui-gallery-button-delete = Delete the demo snapshot

# A demo toggle button, pressed or not, which changes nothing but its own
# state.
ui-gallery-button-hidden-files = Show the demo's hidden files

# A demo button that is the current one of a group of buttons.
ui-gallery-button-current = Demo current page

# A demo form's submit button, and what the page says politely when the
# form is sent.
ui-gallery-button-send = Send the demo form
ui-gallery-button-sent = Demo form sent.

# How many times the demo's buttons were pressed (the toggles not counted),
# a sentence under them; $count is that number.
ui-gallery-button-presses =
    { $count ->
        [0] The demo buttons haven't been pressed yet.
        [one] The demo buttons were pressed once.
       *[other] The demo buttons were pressed { $count } times.
    }

# The demo password field, which a button beside it shows and hides, and
# its hint.
ui-gallery-text-field-password = Demo password
ui-gallery-text-field-password-hint = A demo field: what is typed here goes nowhere.

# The demo number field, which asks for the keyboard of digits, and its hint.
ui-gallery-text-field-copies = Demo copies to keep
ui-gallery-text-field-copies-hint = A whole number, such as { "7" }.

# The demo text field with an icon (a clock) at its start, and its hint.
ui-gallery-text-field-time = Demo backup time
ui-gallery-text-field-time-hint = When the demo backup starts, such as { "02:00" }.

# The demo text field that must be filled in, and its hint. Its label says
# "(required)" after it (ui-text-field-required).
ui-gallery-text-field-plan = Demo plan name
ui-gallery-text-field-plan-hint = A demo field that must be filled in.

# The demo text field shown with its error, its hint and the error.
ui-gallery-text-field-host = Demo host
ui-gallery-text-field-host-hint = The demo machine's host name.
ui-gallery-text-field-host-error = Enter a host name, such as { "backup.example" }.

# The demo read-only text field, holding a demo snapshot's short ID, and its
# hint.
ui-gallery-text-field-snapshot = Demo snapshot ID
ui-gallery-text-field-snapshot-hint = The demo snapshot's short ID.

# The demo disabled text field, holding a demo folder, and its hint.
ui-gallery-text-field-location = Demo repository location
ui-gallery-text-field-location-hint = Set when the demo repository was made.

# The demo disabled password field, which has no button to show it, and
# its hint.
ui-gallery-text-field-keyring = Demo keyring password
ui-gallery-text-field-keyring-hint = Kept in the demo keyring, and changed there.

# The demo text fields at each size of the shared vocabulary (Small, Medium,
# Large, Extra large), each beside a button of its size, which the next four
# name. The size names match the vocabulary demo's.
ui-gallery-text-field-small = Demo tag at the Small size
ui-gallery-text-field-medium = Demo tag at the Medium size
ui-gallery-text-field-large = Demo tag at the Large size
ui-gallery-text-field-xlarge = Demo tag at the Extra large size
ui-gallery-text-field-add-small = Add the demo tag at the Small size
ui-gallery-text-field-add-medium = Add the demo tag at the Medium size
ui-gallery-text-field-add-large = Add the demo tag at the Large size
ui-gallery-text-field-add-xlarge = Add the demo tag at the Extra large size

# The heading of the gallery's tabs demo (§4.5): a row of tabs, each showing
# its panel below the row, one stop for Tab.
ui-gallery-tabs-heading = Tabs

# A set of demo tabs that selects each tab the arrow keys arrive at, named by
# the heading above it. Its middle panel holds a field, to show that what is
# typed in it stays while another tab shows.
ui-gallery-tabs-repository = Demo repository
ui-gallery-tabs-overview = Demo overview
ui-gallery-tabs-overview-text = The demo repository holds 12 snapshots of two demo plans.
ui-gallery-tabs-note = Demo note
ui-gallery-tabs-note-field = Demo note text
ui-gallery-tabs-note-hint = What you type here stays while another tab shows.
ui-gallery-tabs-history = Demo history
ui-gallery-tabs-history-text = The last demo check found nothing wrong.

# A set of demo tabs chosen by hand, as tabs whose panels read from the daemon
# would be: the paragraph says how, and the set is named by its own label. The
# line after the set names the tab it says is chosen, as a page that reads that
# tab's panel from the daemon would follow it; $tab is one of the tabs' names.
ui-gallery-tabs-manual-hint = These demo tabs are chosen with Enter or Space. The arrow keys only move between them.
ui-gallery-tabs-agent = Demo { -machine }
ui-gallery-tabs-log = Demo log
ui-gallery-tabs-log-text = A demo panel that a page would read from the daemon once its tab is chosen.
ui-gallery-tabs-stats = Demo stats
ui-gallery-tabs-stats-text = The demo stats, read once their tab is chosen.
ui-gallery-tabs-plans = Demo plans
ui-gallery-tabs-plans-text = The demo plans, read once their tab is chosen.

# The gallery's manual tabs demo says which tab is chosen.
# $tab (text): the chosen tab's name.
ui-gallery-tabs-chosen = Chosen demo tab: { $tab }

# A set of demo tabs in a part of the page that runs right to left: the first
# tab is at the right, and the left arrow goes to the next.
ui-gallery-tabs-rtl = Demo tabs, right to left
ui-gallery-tabs-first = First demo tab
ui-gallery-tabs-first-text = The first demo panel.
ui-gallery-tabs-second = Second demo tab
ui-gallery-tabs-second-text = The second demo panel.
ui-gallery-tabs-third = Third demo tab
ui-gallery-tabs-third-text = The third demo panel.

# The heading of the gallery's vertical tabs demo (§4.5): a column of tabs
# at the start of their panel, which the up and down arrows move between.
ui-gallery-tabs-vertical-heading = Vertical tabs

# A set of demo vertical tabs, named by its own label.
ui-gallery-tabs-plan = Demo plan
ui-gallery-tabs-sources = Demo sources
ui-gallery-tabs-sources-text = The demo plan backs up two demo folders.
ui-gallery-tabs-times = Demo times
ui-gallery-tabs-times-text = The demo plan runs every night.
ui-gallery-tabs-hooks = Demo hooks
ui-gallery-tabs-hooks-text = The demo plan runs no hooks.

# The same kind of tabs in a part of the page that runs right to left: a
# column at the start of the panel, on the right.
ui-gallery-tabs-vertical-rtl = Demo plan, right to left
ui-gallery-tabs-vertical-rtl-first = First vertical tab
ui-gallery-tabs-vertical-rtl-first-text = The first vertical panel.
ui-gallery-tabs-vertical-rtl-second = Second vertical tab
ui-gallery-tabs-vertical-rtl-second-text = The second vertical panel.
ui-gallery-tabs-vertical-rtl-third = Third vertical tab
ui-gallery-tabs-vertical-rtl-third-text = The third vertical panel.

# The heading of the gallery's responsive tabs demo (§4.5): tabs in a column
# where their container has room for it beside the panel, and in a row
# above the panel where it hasn't.
ui-gallery-tabs-responsive-heading = Responsive tabs

# A set of demo responsive tabs as wide as the page. Its middle panel holds
# a field, to show that what is typed in it stays while the tabs change
# layout.
ui-gallery-tabs-settings = Demo settings
ui-gallery-tabs-general = Demo general
ui-gallery-tabs-general-text = The demo settings shown here change nothing.
ui-gallery-tabs-address = Demo address
ui-gallery-tabs-address-field = Demo address text
ui-gallery-tabs-address-hint = What you type here stays while the tabs change layout.
ui-gallery-tabs-about = Demo about
ui-gallery-tabs-about-text = The demo { -machine } runs on this computer.

# The same kind of tabs in a narrow column of the page that runs right to
# left: a row, as the column has no room for the list beside the panel.
ui-gallery-tabs-column = Demo settings in a narrow column, right to left
ui-gallery-tabs-column-first = First column tab
ui-gallery-tabs-column-first-text = The first column panel.
ui-gallery-tabs-column-second = Second column tab
ui-gallery-tabs-column-second-text = The second column panel.
ui-gallery-tabs-column-third = Third column tab
ui-gallery-tabs-column-third-text = The third column panel.

# The heading of the gallery's demo of tabs that start on a tab their caller
# marks (§4.5), as Settings marks the tab its address names.
ui-gallery-tabs-marked-heading = Tabs starting on a marked tab

# A set of demo tabs, named by its own label, that starts on its middle tab.
# The ar-XB rows of features/ui/components/tabs.feature name these tabs as
# that pseudolocale writes them: a change to a tab's words changes those rows.
ui-gallery-tabs-marked = Demo snapshot
ui-gallery-tabs-marked-summary = Demo summary
ui-gallery-tabs-marked-summary-text = A demo plan took the demo snapshot.
ui-gallery-tabs-marked-files = Demo files
ui-gallery-tabs-marked-files-text = These demo tabs start on this one, which the gallery marks.
ui-gallery-tabs-marked-tags = Demo tags
ui-gallery-tabs-marked-tags-text = The demo snapshot has no tags.

# The heading of the gallery's tooltip demo (§4.5): a short note beside a
# control, shown on keyboard focus or a resting pointer.
ui-gallery-tooltip-heading = Tooltip

# A demo button and the tooltip that describes it, which a screen reader
# reads after the button's name. Pressing it changes nothing.
ui-gallery-tooltip-prune = Prune the demo repository
ui-gallery-tooltip-prune-note = Frees the space no snapshot uses any longer. A demo: pressing it changes nothing.

# The name of a demo button that shows only an icon (a calendar with a
# clock): its own label, which its tooltip shows too, from this one string.
ui-gallery-tooltip-schedule = Demo schedule

# Demo buttons whose tooltips ask to stand on one side of them: above,
# below, at the start of their line and at its end, where the line's start
# is the left in English and the right in a right-to-left language. Their
# notes are short, so each has room on its side.
ui-gallery-tooltip-above = Demo note above
ui-gallery-tooltip-above-note = Above its button.
ui-gallery-tooltip-below = Demo note below
ui-gallery-tooltip-below-note = Below its button.
ui-gallery-tooltip-start = Demo note at the start
ui-gallery-tooltip-start-note = At its start.
ui-gallery-tooltip-end = Demo note at the end
ui-gallery-tooltip-end-note = At its end.

# The same two buttons in a line set right to left, where the start is the
# right.
ui-gallery-tooltip-start-rtl = Demo note at the start, right to left
ui-gallery-tooltip-end-rtl = Demo note at the end, right to left

# A demo button whose tooltip is long, to show it wrapping onto lines of its
# own, never cut.
ui-gallery-tooltip-long = Demo long note
ui-gallery-tooltip-long-note = A longer note, for a control that needs a little more said: it wraps onto lines of its own at about twenty of its letters' widths, or at the window's width on a small screen, and none of its words is ever cut.

# The last button of the gallery, at the foot of the page, whose tooltip asks
# to stand below it and has no room there.
ui-gallery-tooltip-foot = Demo note at the foot of the page
ui-gallery-tooltip-foot-note = Asked to stand below its button, with no room there, it stands above.

# The heading of the gallery's demo of the step-up field (§4.5): the field a
# restore is confirmed with, in a review dialog.
ui-gallery-step-up-heading = Step-up field

# The button that opens the step-up demo.
ui-gallery-open-step-up = Open the demo step-up

# The title of the step-up demo's dialog.
ui-gallery-demo-step-up = Demo step-up

# What the step-up demo's dialog says first. Nothing is checked or sent.
ui-gallery-demo-step-up-body = A demo of the field a restore is confirmed with. Nothing is checked or sent.

# The step-up demo's confirm button, which shows the field's error.
ui-gallery-check-demo-step-up = Check the demo password

# The error the step-up demo shows, whatever was typed.
ui-gallery-demo-step-up-wrong = That is not the demo password. Type it again, or paste it.

# The button that opens the step-up demo that asks for a short ID, as with sign-in off.
ui-gallery-open-step-up-id = Open the demo short-ID step-up

# The title of the dialog of the step-up demo that asks for a short ID.
ui-gallery-demo-step-up-id = Demo short-ID step-up

# The label of the short-ID step-up demo's field.
ui-gallery-demo-step-up-id-label = Demo ID

# What the short-ID step-up demo's field says under its label, before the demo short ID it shows.
ui-gallery-demo-step-up-id-hint = Type or paste the demo ID to confirm:

# The short-ID step-up demo's confirm button, which shows the field's error.
ui-gallery-check-demo-step-up-id = Check the demo ID

# The error the short-ID step-up demo shows, whatever was typed.
ui-gallery-demo-step-up-id-wrong = That is not the demo ID. Type or paste the 8 characters shown above.

## The review dialog (§4.5): what a run would do, shown in a dialog before it
## runs. The gallery's demos and the snapshots page both use its buttons.

# The button of a review dialog that has something to confirm, which closes it
# without running anything.
ui-review-cancel = Cancel

# The only button of a review dialog that has nothing to run.
ui-review-close = Close

## The link (§4.5): what it says of itself, the same on every page.

# What a link to another site says after its own words, heard by a screen
# reader and not shown: an icon shows it. It begins with the space between
# it and the link's words, { " " }, which a language that writes none there
# leaves out. A whole phrase of its own, never part of the link's words.
ui-link-outside = { " " }(goes to another site)

## The alert (§4.5): what it says of itself, the same on every page.

# The name of an alert's icon, heard by a screen reader before the alert's
# words: the alert's tone in one word, which its icon's shape shows.
ui-alert-information = Information
ui-alert-success = Success
ui-alert-warning = Warning
ui-alert-error = Error

# The name of the icon-only button that takes an alert away, which its
# tooltip shows.
ui-alert-dismiss = Dismiss

## The card (§4.5, decision 189): what it says of itself, the same on every page.

# A card's attention mark, after its status badge: that the thing it sums up needs attention, then why. The words around the reason show in bold.
# $reason (string): the sentence that says why, such as one of the ui-machine-card-* reasons.
ui-card-attention = Needs attention: { $reason }

## The text field (§4.5): what it says of itself, the same on every page.

# The marker after a required text field's label, which says it must be
# filled in. A screen reader skips it: the field says it is required itself.
# It begins with the space between it and the label, { " " }, which a
# language that writes none there leaves out.
ui-text-field-required = { " " }(required)

# The name of the toggle button beside a password field, pressed while the
# password is shown. It keeps this one name pressed or not.
ui-text-field-show-password = Show password

# Under a read-only text field's label: it can be read and copied, not
# changed.
ui-text-field-read-only = Read only: you can select and copy it, but not change it.

# Under a disabled text field's label: it can't be used now. The field's
# own hint says why, where there is a reason.
ui-text-field-disabled = Unavailable: it can't be changed now.

## The banner (§4.5): what it says of itself, the same on every page.

# The name of a banner's icon, heard by a screen reader before the banner's
# words: the banner's tone in one word, which its icon's shape shows.
ui-banner-information = Information
ui-banner-warning = Warning

# The name of the icon-only button that takes a banner away, which its
# tooltip shows. The browser remembers the choice.
ui-banner-dismiss = Dismiss

## The steps (§4.5): what a list of a process's steps says of each step, and
## what is said when the process reaches another, the same on every page.

# A step's state, in words under its name, which its icon's shape shows too:
# the process has gone past it, is at it now, hasn't reached it yet, or
# stopped at it, failed.
ui-steps-done = Done
ui-steps-current = Current
ui-steps-to-do = To do
ui-steps-failed = Failed

# Said politely when a process reaches another of its steps, such as the
# copy of a hub move.
# $number (count): the step's place in the process, from 1.
# $total (count): how many steps the process has, at least 1.
# $name (text): the step's name, as its page shows it.
ui-steps-reached = Step { $number } of { $total }: { $name }

# Said politely when a step of a process fails, which stops the process
# there.
# $number (count): the failed step's place in the process, from 1.
# $total (count): how many steps the process has, at least 1.
# $name (text): the failed step's name, as its page shows it.
ui-steps-failed-at = Step { $number } of { $total } failed: { $name }

# Said politely when a process has done every one of its steps.
# $total (count): how many steps the process has, at least 1.
ui-steps-finished =
    { $total ->
        [one] The step is done.
       *[other] All { $total } steps are done.
    }

## The step-up field (§4.5, §10.4): what a restore is confirmed with, the
## admin password with sign-in on, the short ID of what it confirms with
## sign-in off. Paste and password managers work in it.

# The label of the step-up field with sign-in on.
ui-step-up-password-label = Admin password

# What the step-up field says under its label with sign-in on.
ui-step-up-password-hint = Type the admin password again, or fill it in from your password manager. Paste works here.

# The button beside a short ID that copies it to the clipboard.
ui-step-up-copy = Copy the ID

# Said beside that button once the ID is on the clipboard.
ui-step-up-copied = Copied.

# Said beside that button when the browser would not let the page write to the clipboard, as on a page not served over HTTPS or from this computer.
ui-step-up-copy-failed = The browser would not let the page copy it. Select the ID and copy it yourself.

# The button beside a key's fingerprint in the step-up field that copies it to the clipboard.
ui-step-up-copy-fingerprint = Copy the fingerprint

# Said beside that button when the browser would not let the page write to the clipboard, as on a page not served over HTTPS or from this computer.
ui-step-up-copy-fingerprint-failed = The browser would not let the page copy it. Select the fingerprint and copy it yourself.

## Pausing live updates (§4.5, WCAG 2.2.2): a page that changes by itself
## holds still until the reader resumes it.

# The toggle button that pauses a page's live updates. Its name stays the same
# while it is pressed; a screen reader says that it is.
ui-live-pause = Pause live updates

# Said politely, once, when live updates are paused.
ui-live-paused = Live updates are paused.

# The banner beside the paused button, which describes it. It is not said by
# itself: a screen reader reads it with the button.
# $count (number): how many things on the page have changed since updates were
# paused, which the page shows when they resume.
ui-live-paused-banner =
    { $count ->
        [0] Live updates are paused. Nothing has changed since.
        [one] Live updates are paused. One change is waiting.
       *[other] Live updates are paused. { $count } changes are waiting.
    }

# The button in a page's row of actions that marks every row of its live
# table that a live update changed as seen, shown while any row is marked.
ui-mark-all-seen = Mark all as seen

# Read by a screen reader after the status of a row a live update changed
# and the reader hasn't seen yet, as a mark it carries; never shown. It
# reads on its own, after the cell's own words ("Failed").
ui-table-cue-unseen = Changed, not yet seen

# The button before a table that opens and closes its Columns panel, where
# the reader hides, shows and reorders the table's columns. The panel's
# list of columns is named by it too.
ui-table-columns = Columns

# The Columns panel's button that moves a column one place toward the
# start of the table, shown as an arrow; its name.
# $column (text): the column's header, as the table shows it.
ui-table-columns-move-up = Move { $column } up

# The Columns panel's button that moves a column one place toward the end
# of the table, shown as an arrow; its name.
# $column (text): the column's header, as the table shows it.
ui-table-columns-move-down = Move { $column } down

# The Columns panel's button that shows every column again, in the order
# the page gives them.
ui-table-columns-reset = Reset columns

# Said politely, once, when the reader hides a column in the Columns panel.
# $column (text): the column's header, as the table shows it.
ui-table-columns-hidden = { $column } hidden.

# Said politely, once, when the reader shows a hidden column again in the
# Columns panel.
# $column (text): the column's header, as the table shows it.
ui-table-columns-shown = { $column } shown.

# Said politely, once, when the reader moves a column in the Columns panel,
# by a Move button or by dragging it.
# $column (text): the column's header, as the table shows it.
# $position (number): its place in the panel's list now, from 1.
# $count (number): how many columns the list holds.
ui-table-columns-moved = { $column } moved to position { $position } of { $count }.

# Said politely, once, when "Reset columns" is pressed.
ui-table-columns-was-reset = Columns reset: every column shown, in the order given.

# Said politely, once, when "Mark all as seen" is pressed.
# $count (number): how many rows it marked as seen.
ui-marked-seen =
    { $count ->
        [one] One changed row marked as seen.
       *[other] { $count } changed rows marked as seen.
    }

# Said politely, once, when live updates resume, in place of one announcement
# for each run that ended while they were paused.
# $ended (number): how many runs ended while updates were paused.
# $failed (number): how many of those runs failed.
ui-live-resumed =
    { $ended ->
        [0] Live updates are on again. No run ended while they were paused.
        [one] { $failed ->
            [0] Live updates are on again. One run ended while they were paused, and it did not fail.
           *[other] Live updates are on again. One run ended while they were paused, and it failed.
        }
       *[other] { $failed ->
            [0] Live updates are on again. { $ended } runs ended while they were paused, and none of them failed.
            [one] Live updates are on again. { $ended } runs ended while they were paused, and one of them failed.
           *[other] Live updates are on again. { $ended } runs ended while they were paused, and { $failed } of them failed.
        }
    }

## The time text (§4.5, #1882): an instant shown as its age against the
## page's clock, in whole minutes, hours or days, never seconds. Each reads
## alone as a card's value ("Last good backup: 2 days ago") and inside a
## sentence ("Last connected 2 days ago."), so it starts in lower case.

# An instant less than half a minute before the page's clock, or at it.
ui-time-text-just-now = just now

# An instant less than half a minute after the page's clock.
ui-time-text-in-a-moment = in less than a minute

# An instant before the page's clock, under an hour.
# $count (number): how many whole minutes before, rounded to the nearest.
ui-time-text-minutes-ago =
    { $count ->
        [one] { $count } minute ago
       *[other] { $count } minutes ago
    }

# An instant before the page's clock, under a day.
# $count (number): how many whole hours before, rounded to the nearest.
ui-time-text-hours-ago =
    { $count ->
        [one] { $count } hour ago
       *[other] { $count } hours ago
    }

# An instant before the page's clock, a day or more.
# $count (number): how many whole days before, rounded to the nearest.
ui-time-text-days-ago =
    { $count ->
        [one] { $count } day ago
       *[other] { $count } days ago
    }

# An instant after the page's clock, under an hour.
# $count (number): how many whole minutes after, rounded to the nearest.
ui-time-text-in-minutes =
    { $count ->
        [one] in { $count } minute
       *[other] in { $count } minutes
    }

# An instant after the page's clock, under a day.
# $count (number): how many whole hours after, rounded to the nearest.
ui-time-text-in-hours =
    { $count ->
        [one] in { $count } hour
       *[other] in { $count } hours
    }

# An instant after the page's clock, a day or more.
# $count (number): how many whole days after, rounded to the nearest.
ui-time-text-in-days =
    { $count ->
        [one] in { $count } day
       *[other] in { $count } days
    }

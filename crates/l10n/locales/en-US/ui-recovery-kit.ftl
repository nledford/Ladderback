## The Recovery Kit's pages (§16, decisions 120, "The recovery key", and 121,
## "The Recovery Kit"): the kit, a sheet meant to be printed that holds the
## hub's recovery seed, opened with the admin password; its confirmation, a
## page of its own where the person types back one group of the seed; and,
## until it is confirmed, a banner on the hub's pages and a section of
## Settings. The commands in quotes are typed as they are, in every language.

# The kit's page's title, as the browser's tab and history show it.
ui-recovery-kit-title = Recovery Kit – { -brand-name }

# The kit's confirmation's title, as the browser's tab and history show it.
ui-recovery-kit-confirm-title = Confirm the Recovery Kit – { -brand-name }

# The kit's page's heading, and the heading of its section in Settings.
ui-recovery-kit-heading = Recovery Kit

# Under the kit's page's heading, before the password that opens it. The notification rules are those of Settings, which a view of the kit reaches as hub.recovery_kit_viewed.
ui-recovery-kit-intro = The Recovery Kit holds this { -hub }'s recovery seed, which takes the { -hub } back if its key is lost or leaked. Type the admin password to open it, then print it. Each time it opens, the { -hub } tells your notification rules how, by whom and from where.

# The button that opens the kit once the admin password is typed.
ui-recovery-kit-open = Open the Recovery Kit

# The admin password's field's error when the password typed to open the kit was wrong.
ui-recovery-kit-step-up-failed = That isn't right, so the Recovery Kit wasn't shown. Try again.

# A heading of the kit's page, in place of the password, with sign-in off, since with it off anyone who reaches the page could open the kit. ui-recovery-kit-command and the command follow it.
ui-recovery-kit-sign-in-off = The Recovery Kit is shown in a browser only with sign-in on

# A heading of the kit's page, in place of the password, over a connection that may not carry the seed: the hub's built-in TLS without the hybrid key exchange, or plain HTTP from another computer. ui-recovery-kit-command and the command follow it.
ui-recovery-kit-connection = The Recovery Kit is shown in a browser only over a connection that keeps it from being recorded now and read later

# A heading of the kit's page, in place of the password, once the seed is 7 days old. ui-recovery-kit-command and the command follow it.
ui-recovery-kit-lapsed = The Recovery Kit is shown in a browser only for 7 days after the { -hub } made its recovery seed

# Under each of those headings, before the command `ladderback recovery-kit`, shown on a line of its own.
ui-recovery-kit-command = On the { -hub }'s own computer, this command shows it:

# First on the kit, and printed with it: where a copy of the kit can be kept without anyone meaning to.
ui-recovery-kit-warning = Print this kit and keep the paper somewhere safe, away from this computer: anyone who holds it can take this { -hub } over. A copy can stay where the kit passed, such as a printer's queue, a PDF saved on a disk, a screenshot or a photo.

# The heading of the seed on the kit, and the name of its list of 13 groups.
ui-recovery-kit-seed = Recovery seed

# The name a screen reader gives one group of four characters of the seed on the kit, and the label of the field of the confirmation that asks for one.
# $number (number): the group's place in the seed, from 1.
# $groups (number): how many groups the seed has, 13.
ui-recovery-kit-group = Group { $number } of { $groups }

# The text alternative of the QR code of the seed on the kit, which a phone's camera reads. It never holds the seed: the groups above it do.
ui-recovery-kit-qr = QR code of the recovery seed above, for a phone's camera

# The button under the kit that saves it as one HTML file, which prints as the kit. It isn't printed.
ui-recovery-kit-download = Download the Recovery Kit

# Said under the kit when the hub recorded its Download but the browser didn't save the file.
ui-recovery-kit-download-not-saved = The browser didn't save the Recovery Kit's file. Download it again.

# A line of the kit: the fingerprint of the recovery key, which `ladderback hub-recover` shows from the seed for the person to compare.
ui-recovery-kit-recovery-key = Recovery key fingerprint

# A line of the kit: the fingerprint of the hub's key when the kit was shown. A rotation of the hub key changes it and keeps the seed.
ui-recovery-kit-hub-key = Fingerprint of the { -hub }'s key when this kit was made

# A line of the kit: the address the page reached the hub at.
ui-recovery-kit-address = Address of the { -hub } when this kit was made

# A line of the kit: the day its seed was made, as 2026-11-18.
ui-recovery-kit-made-on = Made on

# A line of the kit: the number of the recovery that made its seed, which `ladderback hub-recover` asks for on an empty data folder; 0 on a hub's first kit.
ui-recovery-kit-number = Recovery number

# The heading of the kit's three steps, and their list's name.
ui-recovery-kit-steps = How to recover the { -hub }

# The kit's first step.
ui-recovery-kit-step-recover = On the computer that is to be the { -hub }, run { "ladderback hub-recover" } with an empty data folder, and type this seed when it asks.

# The kit's second step.
ui-recovery-kit-step-compare = Check that the recovery key's fingerprint it shows is the one on this kit, and type the recovery number when it asks.

# The kit's third step, and how machines reach a hub recovered at another address (decision 186). `ladderback pair` is typed as it is: keep it a string literal.
ui-recovery-kit-step-new-kit = Once the { -hub } runs, open its new Recovery Kit, print it and confirm it, then destroy this one: the recovery made a new seed. Point the { -hub }'s name at its new computer, and { -machine(form: "other") } reach it by themselves; if they reached it at an IP address that changed, run { "ladderback pair" } with the new address on each { -machine }.

# On the kit's page, not printed, before the link to its confirmation.
ui-recovery-kit-confirm-note = Once the kit is printed, confirm it by typing back one group of its seed.

# After that sentence.
ui-recovery-kit-confirm-password = Confirming asks for your password again.

# The link to the kit's confirmation, the confirmation's heading, and the button that confirms the kit.
ui-recovery-kit-confirm = Confirm the Recovery Kit

# Under the confirmation's heading: what confirming catches, and what it doesn't.
ui-recovery-kit-confirm-intro = Type the group of the seed this page asks for, from your printed copy of the Recovery Kit, and the admin password. Confirming catches a kit that is missing, cut short or mistyped; it doesn't check that the kit is kept away from this computer. Once the kit is confirmed, the { -hub } deletes its copy of the seed and can't show the kit again.

# The description of the group's field of the confirmation. The letters and digits in quotes are typed as they are, in every language.
# $number (number): the place of the group asked for in the seed, from 1.
ui-recovery-kit-group-hint = The four characters of group { $number }, from where you saved the kit. Paste works. Capital or small letters are fine, and { "O" }, { "I" } and { "L" } are read as { "0" }, { "1" } and { "1" }.

# The admin password's field's error when the password typed to confirm the kit was wrong.
ui-recovery-kit-confirm-step-up-failed = That isn't right, so the Recovery Kit wasn't confirmed. Try again.

# The confirmation's heading once the hub confirmed the kit and deleted its copy of the seed; ui-recovery-kit-confirmed-detail follows it.
ui-recovery-kit-confirmed = The Recovery Kit is confirmed

# Under that heading.
ui-recovery-kit-confirmed-detail = This { -hub } deleted its copy of the recovery seed. Keep your printed copy somewhere safe.

# The banner on the hub's pages, but the kit's own, until the kit is confirmed.
ui-recovery-kit-banner = The Recovery Kit is waiting to be printed and confirmed, so the { -hub } can be recovered if its key is lost or leaked.

# The link in that banner, to the kit's page.
ui-recovery-kit-banner-link = Open the Recovery Kit

# The banner on the hub's pages, once the 7 days in which a browser shows the kit are over and until it is confirmed. The command is typed as it is, in every language; the link that follows it is ui-recovery-kit-confirm.
ui-recovery-kit-banner-lapsed = The Recovery Kit is waiting to be confirmed. Only { "ladderback recovery-kit" } on the { -hub }'s own computer shows it now.

# The kit's section of Settings, until the kit is confirmed.
ui-recovery-kit-status-waiting = The Recovery Kit is waiting to be printed and confirmed. Open it from the banner at the top of this page.

# The kit's section of Settings, once the 7 days in which a browser shows the kit are over and until it is confirmed. The command is typed as it is, in every language.
ui-recovery-kit-status-lapsed = The Recovery Kit is waiting to be confirmed. Only { "ladderback recovery-kit" } on the { -hub }'s own computer shows it now; confirm it from the banner at the top of this page.

# The kit's section of Settings, once the kit is confirmed.
ui-recovery-kit-status-confirmed = The Recovery Kit is confirmed, so this { -hub } no longer holds its recovery seed.

# The kit's section of Settings, before the kit was first viewed.
ui-recovery-kit-never-viewed = Nobody has viewed the Recovery Kit yet.

# The kit's section of Settings, when the file that records the kit's views can't be read. The file's name is typed as it is, in every language.
ui-recovery-kit-views-damaged = The file { "hub-recovery-kit-views" } in the { -hub }'s data folder, where each view of the Recovery Kit is recorded, can't be read, so the kit isn't shown or confirmed in a browser. Move it aside, for instance by renaming it.

# The kit's section of Settings: its last view was on its page.
# $peer (text): the address the page was opened from.
# $when (text): how long ago, as "3 minutes ago".
ui-recovery-kit-viewed-page = Last viewed on its page by the admin, from { $peer }, { $when }.

# The kit's section of Settings: its last view was its download.
# $peer (text): the address the file was downloaded from.
# $when (text): how long ago, as "3 minutes ago".
ui-recovery-kit-viewed-download = Last downloaded by the admin, from { $peer }, { $when }.

# The kit's section of Settings: its last view was by the command on the hub's computer.
# $user (text): the operating-system user who ran the command.
# $when (text): how long ago, as "3 minutes ago".
ui-recovery-kit-viewed-command = Last viewed with { "ladderback recovery-kit" } by { $user }, { $when }.

# The button under a kit's page, or the kit's section of Settings, when the hub didn't say how the kit stands: it asks again.
ui-recovery-kit-read-again = Try again

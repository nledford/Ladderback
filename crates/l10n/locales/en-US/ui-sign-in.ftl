## Sign-in (security §10.1): the sign-in page, the dialog shown when a session
## ends while the page is in use, and the start page's notice that sign-in is off.

# The sign-in page's title, as the browser's tab and history show it.
ui-sign-in-title = Sign in – { -brand-name }

# The sign-in page's heading: the one main heading of the page.
ui-sign-in-heading = Sign in to { -brand-name }

# The label of the one field of the sign-in form, on the page and in the dialog.
ui-sign-in-password-label = Admin password

# The hint under that field: the two ways the admin password is set, the Admin password tab of Settings first. "Admin password" is that tab's name, as `ui-admin-password-heading` words it. `ladderback set-password` is typed as it is: keep it a string literal.
ui-sign-in-password-hint = The password set in the Admin password tab of Settings, or with { "ladderback set-password" }. Paste and password managers work here.

# The button that sends the admin password.
ui-sign-in-submit = Sign in

# The checkbox under the admin password that lifts the 12-hour limit on a session left unused. The form leaves it out when the session length is Until I close the browser.
ui-sign-in-keep = Keep me signed in on this device

# The description under that checkbox.
ui-sign-in-keep-hint = Only on a device no one else uses: this browser then stays signed in however long it goes unused, until the session length chosen in Settings ends it.

# Shown when the form is sent with the field empty, in the error summary and under the field.
ui-sign-in-password-required = Enter the admin password.

# The heading of the sign-in form's error summary, which takes focus when the form is refused.
# $count (number): how many problems the list names.
ui-sign-in-problems = { $count ->
    [one] There is { $count } problem with the form
   *[other] There are { $count } problems with the form
  }

# The name and heading of the dialog shown when the session ends while the page is in use.
ui-session-ended-title = Sign in again

# What that dialog says. The page under it stays as it was, so nothing typed there is lost; the request that found the session ended is sent again once signed in.
ui-session-ended-body = Your session has ended. Sign in again to go on: what you typed on this page is kept, and what you asked for is done once you are signed in.

# The start page's notice when no admin password is set and Ladderback listens on loopback only, so anyone with an account on this machine can use it. Sign-in is decided only when Ladderback starts, so a password set takes a restart. The notice's link to Settings, `ui-sign-in-off-link`, follows it.
ui-sign-in-off = Sign-in is off: anyone on this machine can use { -brand-name }. To turn sign-in on, set an admin password, then restart { -brand-name }.

# The notice on every page when no admin password is set and Ladderback listens on the network (an address beyond loopback), so anyone who can reach that address can use it. Sign-in is decided only when Ladderback starts, so a password set takes a restart. The notice's link to Settings, `ui-sign-in-off-link`, follows it.
ui-sign-in-off-network = Sign-in is off, and { -brand-name } answers on the network: anyone who can reach it can run and change backups. To turn sign-in on, set an admin password, then restart { -brand-name }.

# The link after either notice that sign-in is off, to the Admin password tab of Settings, where the admin password is set.
ui-sign-in-off-link = Set an admin password in Settings

# The name and heading of the warning shown 2 minutes before a session would end because the page has not used it for 12 hours (WCAG 2.2.1). It is not shown when the session's 30-day lifetime ends it first.
ui-idle-warning-title = You will be signed out soon

# What the warning says. Being signed out keeps what was typed on the page: the dialog that asks to sign in again opens over it.
ui-idle-warning-body = This page has not been used for nearly 12 hours, so { -brand-name } will sign you out in 2 minutes. Choose Stay signed in to go on. If you are signed out, what you typed here is kept, and you can sign in again.

# The warning's one button, which keeps the session another 12 hours unused, up to its 30-day lifetime. Escape keeps it too.
ui-idle-warning-stay = Stay signed in

# The control at the end of the navigation that ends the session, shown while sign-in is on and the page is signed in.
ui-sign-out = Sign out

# Shown beside Sign out, or in the warning, when the daemon did not answer the request, so the session is as it was.
ui-session-unreachable = The daemon that serves this page did not answer, so nothing changed. Try again in a moment.

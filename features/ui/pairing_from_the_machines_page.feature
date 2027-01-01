@ui
Feature: Pairing a machine from its own page
  On a machine that isn't a hub, Settings' "Pair with a hub" tab takes a
  pasted pairing token, shows the hub it names, its address and the
  fingerprint of its key, in a review before anything is sent, and pairs
  once the person confirms there (§16, decision 193). The review starts on
  Cancel, and says what pairing changes on this machine, or that it can't
  tell, when Pair can't be pressed (#2219). With sign-in off, confirming it
  sends the hub key fingerprint it showed; with sign-in on, it asks for the
  admin password.
  The page then says the machine waits for the hub's approval, with this
  machine's key fingerprint to compare on the hub's page, and the announcer
  says it, and says it again when it changes. "Pause live updates" holds
  what the tab shows, as the reads go on, until it is pressed again; the
  resume shows every change at once and says once what changed (A3; §16,
  decision 65).
  A pairing made while paused, its answer lost or not, shows and is said
  at once, since it answers the press.
  Everything is reached by the keyboard alone.

  Scenario: With only a keyboard, a pasted token shows its hub before anything is sent, and confirming pairs the machine
    Given a daemon with sign-in off
    And a hub on another port that made a pairing token for its own address
    When I open the address "/settings#pair-with-a-hub"
    Then the page has no live region but the announcer's
    And I skip to the content
    And I press Tab until focus is on the textbox "Pairing token"
    And I paste the hub's pairing token
    And I press Tab until focus is on the button "Read the token"
    And I press Enter
    Then the dialog "Pair with this hub?" opens with focus inside it
    And focus is on the button "Cancel"
    And the dialog "Pair with this hub?" shows the hub's address and the fingerprint of its key
    And the hub lists no machine
    And the page has no accessibility violations
    When I press Tab until focus is on the button "Pair" in the dialog
    And I press Enter
    Then the dialog "Pair with this hub?" is closed
    And the page says "Waiting for approval" with the key fingerprint the hub lists for the machine
    And the polite region comes to contain "Waiting for approval"
    And the page has no live region but the announcer's
    And the page has no accessibility violations

  Scenario: The review says what pairing changes on this machine before confirming
    Given a daemon with sign-in off
    And a hub on another port that made a pairing token for its own address
    And the machine's config.toml asks to maintain "photos" itself and leaves "spare" out
    When I open the address "/settings#pair-with-a-hub"
    And I skip to the content
    And I press Tab until focus is on the textbox "Pairing token"
    And I paste the hub's pairing token
    And I press Tab until focus is on the button "Read the token"
    And I press Enter
    Then the dialog "Pair with this hub?" opens with focus inside it
    And the dialog "Pair with this hub?" has the heading "What pairing changes on this machine" one level under its title
    And the dialog "Pair with this hub?" says "Once paired, this machine maintains photos only while the hub grants it, which the hub does only for a machine a person approved there and a repository this machine's report names."
    And the dialog "Pair with this hub?" says "This machine leaves spare out of its report to the hub. The hub grants no maintenance of a repository while it is left out."
    And the dialog "Pair with this hub?" doesn't say "This hub may run and cancel backups on this machine and read their run logs."
    And the checkbox "Let this hub run and cancel backups on this machine and read their run logs" is checked
    And the hub lists no machine
    And the page has no accessibility violations

  # The review says the answer pairing keeps on the hub's commands, so a
  # config.toml changed while it is open changes nothing (decision 260).
  Scenario: Pairing keeps the answer the review showed on the hub's commands
    Given a daemon with sign-in off
    And a hub on another port that made a pairing token for its own address
    When I open the address "/settings#pair-with-a-hub"
    And I skip to the content
    And I press Tab until focus is on the textbox "Pairing token"
    And I paste the hub's pairing token
    And I press Tab until focus is on the button "Read the token"
    And I press Enter
    Then the dialog "Pair with this hub?" says "While this machine is approved on the hub, the hub can run and cancel its backups and read their run logs."
    When the machine's config.toml turns the hub's commands off
    And I press Tab until focus is on the button "Pair" in the dialog
    And I press Enter
    Then the dialog "Pair with this hub?" is closed
    And the page says "Waiting for approval" with the key fingerprint the hub lists for the machine
    And the machine's hub-pin holds consent to the hub's commands

  Scenario: A machine whose hub-pin has no room for its consent says it wasn't kept
    Given a daemon with sign-in off
    And a hub on another port that made a pairing token for its own address
    And the daemon is paired with that hub, refusing its commands
    And the machine's hub-pin has no room left
    And that hub made another pairing token for its own address
    When I open the address "/settings#pair-with-a-hub"
    And I skip to the content
    And I press Tab until focus is on the textbox "Pairing token"
    And I paste the hub's pairing token
    And I press Tab until focus is on the button "Read the token"
    And I press Enter
    Then the dialog "Pair with this hub?" opens with focus inside it
    When I press Tab until focus is on the button "Pair" in the dialog
    And I press Enter
    Then the dialog "Pair with this hub?" is closed
    And the page says "This machine paired, but its hub-pin file has no room to keep that the hub can run and cancel its backups and read their run logs, so this machine refuses the hub's commands."
    And the polite region comes to contain "so this machine refuses the hub's commands"
    And the page has no accessibility violations
    And the machine's hub-pin holds no consent to the hub's commands

  Scenario Outline: The page stops saying that a consent wasn't kept <when>
    Given a daemon with sign-in off
    And a hub on another port that made a pairing token for its own address
    And the daemon is paired with that hub, refusing its commands
    And the machine's hub-pin has no room left
    And that hub made another pairing token for its own address
    When I open the address "/settings#pair-with-a-hub"
    And I skip to the content
    And I press Tab until focus is on the textbox "Pairing token"
    And I paste the hub's pairing token
    And I press Tab until focus is on the button "Read the token"
    And I press Enter
    Then the page says that the machine kept no consent to the hub's commands
    When <happens>
    Then the page no longer says that the machine kept no consent to the hub's commands

    Examples:
      | when                              | happens                                     |
      | once another pairing begins       | I pair again with the token I pasted before |
      | once the machine has left its hub | the machine leaves its hub meanwhile        |

  Scenario: The review holds Pair while the machine can't tell what pairing changes, as its configuration can't be read
    Given a daemon with sign-in off
    And a hub on another port that made a pairing token for its own address
    And the machine's config.toml can't be read
    When I open the address "/settings#pair-with-a-hub"
    And I skip to the content
    And I press Tab until focus is on the textbox "Pairing token"
    And I paste the hub's pairing token
    And I press Tab until focus is on the button "Read the token"
    And I press Enter
    Then the dialog "Pair with this hub?" opens with focus inside it
    And the dialog "Pair with this hub?" says "This machine can't tell what pairing changes on it, because it can't read its config.toml or the leases it keeps."
    And the dialog "Pair with this hub?" says "You can pair once this machine can read its config.toml and the leases it keeps. Then read the token again."
    And the page has no accessibility violations
    When I press Tab until focus is on the button "Pair" in the dialog
    Then the button "Pair" says it is unavailable, and is not disabled
    When I press Enter
    Then the dialog "Pair with this hub?" politely says "You can pair once this machine can read its config.toml and the leases it keeps. Then read the token again."
    And the hub lists no machine

  Scenario: The pairing dialog asks whether the hub may run commands, and the person can refuse by keyboard
    Given a daemon with sign-in off
    And a hub on another port that made a pairing token for its own address
    When I open the address "/settings#pair-with-a-hub"
    And I skip to the content
    And I press Tab until focus is on the textbox "Pairing token"
    And I paste the hub's pairing token
    And I press Tab until focus is on the button "Read the token"
    And I press Enter
    Then the dialog "Pair with this hub?" opens with focus inside it
    And the checkbox "Let this hub run and cancel backups on this machine and read their run logs" is checked
    And the page has no accessibility violations
    When I press Tab until focus is on the checkbox "Let this hub run and cancel backups on this machine and read their run logs" in the dialog
    And I press Space
    Then the checkbox "Let this hub run and cancel backups on this machine and read their run logs" is not checked
    And the dialog "Pair with this hub?" doesn't say "This hub may run and cancel backups on this machine and read their run logs."
    When I press Tab until focus is on the button "Pair" in the dialog
    And I press Enter
    Then the dialog "Pair with this hub?" is closed
    And the machine's hub-pin holds no consent to its hub's commands
    And the page says "Waiting for approval" with the key fingerprint the hub lists for the machine
    And the page has no accessibility violations

  Scenario: A config that refuses hub commands offers no consent, and the person can allow it by keyboard
    Given a daemon with sign-in off
    And a hub on another port that made a pairing token for its own address
    And the machine's config.toml sets "allow-hub-commands" to false
    When I open the address "/settings#pair-with-a-hub"
    And I skip to the content
    And I press Tab until focus is on the textbox "Pairing token"
    And I paste the hub's pairing token
    And I press Tab until focus is on the button "Read the token"
    And I press Enter
    Then the dialog "Pair with this hub?" opens with focus inside it
    And the checkbox "Let this hub run and cancel backups on this machine and read their run logs" is not checked
    And the dialog "Pair with this hub?" doesn't say "This machine refuses this hub's commands."
    When I press Tab until focus is on the checkbox "Let this hub run and cancel backups on this machine and read their run logs" in the dialog
    And I press Space
    Then the checkbox "Let this hub run and cancel backups on this machine and read their run logs" is checked
    When I press Tab until focus is on the button "Pair" in the dialog
    And I press Enter
    Then the dialog "Pair with this hub?" is closed
    And the machine's hub-pin holds consent to its hub's commands, bound to the hub's key
    And the page has no accessibility violations

  Scenario: An unreadable configuration offers no consent in the pairing dialog
    Given a daemon with sign-in off
    And a hub on another port that made a pairing token for its own address
    And the machine's config.toml can't be read
    When I open the address "/settings#pair-with-a-hub"
    And I skip to the content
    And I press Tab until focus is on the textbox "Pairing token"
    And I paste the hub's pairing token
    And I press Tab until focus is on the button "Read the token"
    And I press Enter
    Then the dialog "Pair with this hub?" opens with focus inside it
    And the checkbox "Let this hub run and cancel backups on this machine and read their run logs" is not checked
    And the page has no accessibility violations
    When I press Tab until focus is on the button "Pair" in the dialog
    And I press Enter
    Then the dialog "Pair with this hub?" is closed
    And the machine's hub-pin holds no consent to its hub's commands

  Scenario: Pairing again with a token from the same hub updates the consent
    Given a daemon with sign-in off
    And a hub on another port that made a pairing token for its own address
    When I open the address "/settings#pair-with-a-hub"
    And I skip to the content
    And I press Tab until focus is on the textbox "Pairing token"
    And I paste the hub's pairing token
    And I press Tab until focus is on the button "Read the token"
    And I press Enter
    And I press Tab until focus is on the button "Pair" in the dialog
    And I press Enter
    Then the dialog "Pair with this hub?" is closed
    And the machine's hub-pin holds consent to its hub's commands, bound to the hub's key
    When the hub makes another pairing token for its own address
    And I press Shift+Tab until focus is on the textbox "Pairing token"
    And I paste the hub's pairing token
    And I press Tab until focus is on the button "Read the token"
    And I press Enter
    Then the dialog "Pair with this hub?" opens with focus inside it
    And the checkbox "Let this hub run and cancel backups on this machine and read their run logs" is checked
    When I press Tab until focus is on the checkbox "Let this hub run and cancel backups on this machine and read their run logs" in the dialog
    And I press Space
    And I press Tab until focus is on the button "Pair" in the dialog
    And I press Enter
    Then the dialog "Pair with this hub?" is closed
    And the machine's hub-pin holds no consent to its hub's commands

  Scenario Outline: The page stops saying that a consent wasn't kept <when>
    Given a daemon with sign-in off
    And a hub on another port that made a pairing token for its own address
    And the daemon is paired with that hub, refusing its commands
    And the machine's hub-pin has no room left
    And that hub made another pairing token for its own address
    When I open the address "/settings#pair-with-a-hub"
    And I skip to the content
    And I press Tab until focus is on the textbox "Pairing token"
    And I paste the hub's pairing token
    And I press Tab until focus is on the button "Read the token"
    And I press Enter
    Then the page says that the machine kept no consent to the hub's commands
    When <happens>
    Then the page no longer says that the machine kept no consent to the hub's commands

    Examples:
      | when                              | happens                                     |
      | once another pairing begins       | I pair again with the token I pasted before |
      | once the machine has left its hub | the machine leaves its hub meanwhile        |

  Scenario: The review holds Pair while the machine can't tell what pairing changes, as its configuration can't be read
    Given a daemon with sign-in off
    And a hub on another port that made a pairing token for its own address
    And the machine's config.toml can't be read
    When I open the address "/settings#pair-with-a-hub"
    And I skip to the content
    And I press Tab until focus is on the textbox "Pairing token"
    And I paste the hub's pairing token
    And I press Tab until focus is on the button "Read the token"
    And I press Enter
    Then the dialog "Pair with this hub?" opens with focus inside it
    And the dialog "Pair with this hub?" says "This machine can't tell what pairing changes on it, because it can't read its config.toml or the leases it keeps."
    And the dialog "Pair with this hub?" says "You can pair once this machine can read its config.toml and the leases it keeps. Then read the token again."
    And the page has no accessibility violations
    When I press Tab until focus is on the button "Pair" in the dialog
    Then the button "Pair" says it is unavailable, and is not disabled
    When I press Enter
    Then the dialog "Pair with this hub?" politely says "You can pair once this machine can read its config.toml and the leases it keeps. Then read the token again."
    And the hub lists no machine

  Scenario: With sign-in on, the review asks for the admin password
    Given a daemon with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    And a hub on another port that made a pairing token for its own address
    When I open the address "/settings#pair-with-a-hub"
    And I skip to the content
    And I press Tab until focus is on the textbox "Pairing token"
    And I paste the hub's pairing token
    And I press Tab until focus is on the button "Read the token"
    And I press Enter
    Then the dialog "Pair with this hub?" opens with focus inside it
    When I press Tab until focus is on the textbox "Admin password" in the dialog
    And I type "demo-admin-pass"
    And I press Tab until focus is on the button "Pair" in the dialog
    And I press Enter
    Then the page says "Waiting for approval" with the key fingerprint the hub lists for the machine

  Scenario: A machine paired with another hub is told of both hubs and of ladderback unpair
    Given a daemon with sign-in off
    And a hub on another port that made a pairing token for its own address
    And the daemon is paired with that hub
    And a second hub on another port that made a pairing token for its own address
    When I open the address "/settings#pair-with-a-hub"
    And I skip to the content
    And I press Tab until focus is on the textbox "Pairing token"
    And I paste the hub's pairing token
    And I press Tab until focus is on the button "Read the token"
    And I press Enter
    Then the page's alert names the key fingerprints of both hubs and "ladderback unpair"
    And the page has no accessibility violations

  Scenario: A machine that saw two hubs recovered from one Recovery Kit says so, and the way out is reached by keyboard
    Given a daemon with sign-in off
    And the daemon says its machine follows the hub under recovery 3 and saw another under recovery 7, from one Recovery Kit
    When I open the address "/settings#pair-with-a-hub"
    Then the page's warning names the key fingerprints of both hubs, "recovery 3", "recovery 7" and "a token from the hub you keep"
    And the polite region comes to contain "this machine runs nothing in its repositories but checks"
    And I skip to the content
    And I press Tab until focus is on the textbox "Pairing token"
    And the page has no live region but the announcer's
    And the page has no accessibility violations

  Scenario: A machine its hub refuses for its build says which side to upgrade
    Given a daemon with sign-in off
    And the daemon says its hub, running Ladderback "0.7.0", refuses its machine's "0.6.0"
    When I open the address "/settings#pair-with-a-hub"
    Then the page's warning says "older than the hub's 0.7.0" and "Upgrade this machine to 0.7.0."
    And the polite region comes to contain "Upgrade this machine to 0.7.0."
    And the page has no live region but the announcer's
    And the page has no accessibility violations

  Scenario: A machine that follows neither hub says so
    Given a daemon with sign-in off
    And the daemon says its machine saw hubs under recoveries 3 and 9 from one Recovery Kit and follows neither
    When I open the address "/settings#pair-with-a-hub"
    Then the page's warning says this machine follows neither hub, naming "recovery 3" and "recovery 9"
    And the polite region comes to contain "this machine follows neither hub"

  Scenario: A page that isn't a secure context takes no token
    Given a daemon with sign-in off
    And the browser doesn't treat the page as a secure context
    When I open the address "/settings#pair-with-a-hub"
    Then the page says "This page can't take a pairing token: it didn't come over https:// or from this machine's own address, so the browser doesn't treat it as secure. Open Ladderback at an https:// address, or at localhost on this machine, to pair it."
    And the page offers no textbox "Pairing token"
    And the page offers no button "Read the token"
    And the page has no accessibility violations

  Scenario: A token changed while it is read opens no review of the hub it named
    Given a daemon with sign-in off
    And a hub on another port that made a pairing token for its own address
    And the daemon holds its answer to the page's first read of a pairing token
    When I open the address "/settings#pair-with-a-hub"
    And I skip to the content
    And I press Tab until focus is on the textbox "Pairing token"
    And I paste the hub's pairing token
    And I press Tab until focus is on the button "Read the token"
    And I press Enter
    And I press Shift+Tab until focus is on the textbox "Pairing token"
    And I type "changed"
    And the daemon answers the read it held
    Then the button "Read the token" can be pressed again
    And the dialog "Pair with this hub?" stays closed
    And the hub lists no machine

  Scenario: A paired machine's tab says how its pairing stands, and says so again once the hub approves it
    Given a daemon with sign-in off
    And a hub on another port that made a pairing token for its own address
    And the daemon is paired with that hub
    When I open the address "/settings#pair-with-a-hub"
    Then the page says "Waiting for approval" with the key fingerprint the hub lists for the machine
    And the polite region comes to contain "Waiting for approval"
    When the hub approves the machine
    Then the page says "Paired and approved" with the key fingerprint the hub lists for the machine
    And the polite region comes to contain "Paired and approved"
    And the page has no live region but the announcer's
    And the page has no accessibility violations

  Scenario: Paused, the hub's approval leaves the tab as it was, and the resume shows it and says it once
    Given a daemon with sign-in off
    And a hub on another port that made a pairing token for its own address
    And the daemon is paired with that hub
    When I open the address "/settings#pair-with-a-hub"
    Then the page says "Waiting for approval" with the key fingerprint the hub lists for the machine
    And the polite region comes to contain "Waiting for approval"
    When I skip to the content
    And I press Tab until focus is on the button "Pause live updates"
    And I press Enter
    Then the button "Pause live updates" is pressed
    And the polite region comes to contain "Live updates are paused."
    And the button "Pause live updates" is described by "Live updates are paused. Nothing has changed since."
    When the hub approves the machine
    Then the button "Pause live updates" is described by "Live updates are paused. One change is waiting."
    And the tab says "Waiting for approval" and not "Paired and approved"
    And the polite region never says "Paired and approved"
    And focus stays on the button "Pause live updates"
    And the page has no accessibility violations
    When I press Enter
    Then the button "Pause live updates" is not pressed
    And the page says "Paired and approved" with the key fingerprint the hub lists for the machine
    And the polite region reads "Live updates are on again. One change came in while they were paused. Paired and approved. The hub has approved this machine, so it reports to the hub."
    And the polite region keeps reading "Live updates are on again. One change came in while they were paused. Paired and approved. The hub has approved this machine, so it reports to the hub."
    And focus stays on the button "Pause live updates"
    And the page has no live region but the announcer's
    And the page has no accessibility violations

  Scenario: Paused, the hub's refusal stays on the tab after a connection passes, until the resume
    Given a daemon with sign-in off
    And the daemon says its hub, running Ladderback "0.7.0", refuses its machine's "0.6.0"
    When I open the address "/settings#pair-with-a-hub"
    Then the page's warning says "older than the hub's 0.7.0" and "Upgrade this machine to 0.7.0."
    When I skip to the content
    And I press Tab until focus is on the button "Pause live updates"
    And I press Enter
    And the machine's next connection to its hub passes
    Then the button "Pause live updates" is described by "Live updates are paused. One change is waiting."
    And the page's warning says "older than the hub's 0.7.0" and "Upgrade this machine to 0.7.0."
    And the page has no accessibility violations
    When I press Enter
    Then the tab shows no warning
    And the polite region reads "Live updates are on again. One change came in while they were paused."

  Scenario: A pairing whose answer is lost says so, then shows the pairing the daemon holds
    Given a daemon with sign-in off
    And a hub on another port that made a pairing token for its own address
    And the daemon's answer to the page's pairing is lost on its way back
    When I open the address "/settings#pair-with-a-hub"
    And I skip to the content
    And I press Tab until focus is on the textbox "Pairing token"
    And I paste the hub's pairing token
    And I press Tab until focus is on the button "Read the token"
    And I press Enter
    And I press Tab until focus is on the button "Pair" in the dialog
    And I press Enter
    Then the dialog "Pair with this hub?" is closed
    And the page's alert says "so whether this machine paired isn't known"
    And the page says "Waiting for approval" with the key fingerprint the hub lists for the machine

  Scenario: Paused, a pairing made by keyboard shows and is said at once, and the resume says nothing more of it
    Given a daemon with sign-in off
    And a hub on another port that made a pairing token for its own address
    When I open the address "/settings#pair-with-a-hub"
    And I skip to the content
    And I press Tab until focus is on the button "Pause live updates"
    And I press Enter
    Then the button "Pause live updates" is pressed
    When I press Tab until focus is on the textbox "Pairing token"
    And I paste the hub's pairing token
    And I press Tab until focus is on the button "Read the token"
    And I press Enter
    And I press Tab until focus is on the button "Pair" in the dialog
    And I press Enter
    Then the dialog "Pair with this hub?" is closed
    And the page says "Waiting for approval" with the key fingerprint the hub lists for the machine
    And the polite region comes to contain "Waiting for approval"
    And the button "Pause live updates" is pressed
    And the button "Pause live updates" is described by "Live updates are paused. Nothing has changed since."
    When I press Shift+Tab until focus is on the button "Pause live updates"
    And I press Enter
    Then the button "Pause live updates" is not pressed
    And the polite region reads "Live updates are on again. Nothing changed while they were paused."
    And the polite region keeps reading "Live updates are on again. Nothing changed while they were paused."

  Scenario: Paused, a pairing whose answer is lost shows and says the pairing the daemon holds at once
    Given a daemon with sign-in off
    And a hub on another port that made a pairing token for its own address
    And the daemon's answer to the page's pairing is lost on its way back
    When I open the address "/settings#pair-with-a-hub"
    And I skip to the content
    And I press Tab until focus is on the button "Pause live updates"
    And I press Enter
    Then the button "Pause live updates" is pressed
    When I press Tab until focus is on the textbox "Pairing token"
    And I paste the hub's pairing token
    And I press Tab until focus is on the button "Read the token"
    And I press Enter
    And I press Tab until focus is on the button "Pair" in the dialog
    And I press Enter
    Then the dialog "Pair with this hub?" is closed
    And the page's alert says "so whether this machine paired isn't known"
    And the page says "Waiting for approval" with the key fingerprint the hub lists for the machine
    And the polite region comes to contain "Waiting for approval"
    And the button "Pause live updates" is pressed
    And the button "Pause live updates" is described by "Live updates are paused. Nothing has changed since."
    When I press Shift+Tab until focus is on the button "Pause live updates"
    And I press Enter
    Then the button "Pause live updates" is not pressed
    And the polite region reads "Live updates are on again. Nothing changed while they were paused."

  Scenario: While a prune deletes, the page doesn't pair and names the prune, by keyboard
    Given a daemon with sign-in off
    And a hub on another port that made a pairing token for its own address
    And a prune of "demo" is deleting on the daemon's machine
    When I open the address "/settings#pair-with-a-hub"
    And I skip to the content
    And I press Tab until focus is on the textbox "Pairing token"
    And I paste the hub's pairing token
    And I press Tab until focus is on the button "Read the token"
    And I press Enter
    Then the dialog "Pair with this hub?" opens with focus inside it
    When I press Tab until focus is on the button "Pair" in the dialog
    And I press Enter
    Then the page's alert says a prune of "demo" is deleting, names its operation, and says to pair once it ends
    And the hub lists no machine
    And the page has no accessibility violations

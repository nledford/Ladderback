@ui
Feature: Approving a waiting machine on the hub's page
  On a running hub, Settings → Machines lists the machines waiting for
  approval: each one's hostname, agent ID, key fingerprint in full and how
  long it has waited, with a note when its hostname looks like another
  machine's. Approve opens a review that names the machine and shows its key
  fingerprint in full, to compare with the machine's own screen, and asks for
  the step-up; it starts on Cancel. Once approved, the machine is listed
  with the approved machines (§16, decision 121, "Waiting for approval").
  "Pause live updates" holds both lists as they were at the press, durations
  too, until it is pressed again (A3; §16, decision 65).

  Scenario: A waiting machine is approved by keyboard alone, after its key is compared
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    When I open the address "/settings#machines"
    And I skip to the content
    Then the table "Waiting for approval" lists "demo-laptop" with the key fingerprint the machine showed
    When I press Tab until focus is on the button "Approve demo-laptop"
    And a machine named "demo-desktop" waits for approval on the hub
    Then the table "Waiting for approval" lists "demo-desktop" with the key fingerprint the machine showed
    And focus is on the button "Approve demo-laptop"
    When I press Enter
    Then focus is on the button "Cancel"
    And the dialog "Approve demo-laptop?" shows the key fingerprint the machine showed
    And the page has no accessibility violations
    When I press Tab until focus is on the textbox "Hub key fingerprint" in the dialog
    And I type the hub key's fingerprint
    And I press Tab until focus is on the button "Approve demo-laptop" in the dialog
    And I press Enter
    Then the dialog "Approve demo-laptop?" is closed
    And the page says "demo-laptop is approved."
    And the table "Approved machines" lists "demo-laptop" with the key fingerprint the machine showed
    And the table "Waiting for approval" lists "demo-desktop" with the key fingerprint the machine showed
    And the machine "demo-laptop" is told the hub approved it

  # The browser may raise the dialog's `close` event late (#2039). Focus goes
  # to the waiting machines' heading as the approved machine's row leaves,
  # before that event, so it never falls to the page while the event waits
  # (#2052).
  Scenario: Focus is on the waiting machines' heading as an approved machine's row leaves, before the dialog's close event comes
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And a machine named "demo-desktop" waits for approval on the hub
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Approve demo-laptop"
    And I press Enter
    And I press Tab until focus is on the textbox "Hub key fingerprint" in the dialog
    And I type the hub key's fingerprint
    And I press Tab until focus is on the button "Approve demo-laptop" in the dialog
    And I press Enter while the browser holds back the dialog's close event, watching row "demo-laptop" of table "Waiting for approval"
    Then the table "Approved machines" lists "demo-laptop" with the key fingerprint the machine showed
    And focus is on the heading "Waiting for approval" before the dialog's held close event comes, and stays there

  Scenario: The approve dialog says what approving the machine changes on it
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub and says what pairing changes on it
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Approve demo-laptop"
    And I press Enter
    Then the dialog "Approve demo-laptop?" has the heading "What pairing changes on demo-laptop" one level under its title
    And the dialog "Approve demo-laptop?" says "Maintenance of photos from this machine is paused until this hub grants it. Once the machine is approved, the hub can grant it for each repository its report names."
    And the dialog "Approve demo-laptop?" says "Once approved, this machine lets this hub run and cancel its backups and read their run logs. To stop that, set allow-hub-commands = false in the [agent] table of the machine's config.toml."
    And the dialog "Approve demo-laptop?" says "This machine leaves spare out of its report to this hub. The hub grants no maintenance of a repository while it is left out."
    And the page has no accessibility violations

  # The hub lists a machine as it pairs, before the machine first connects and
  # says what pairing changes on it.
  Scenario: A machine that first says what pairing changes on it while its review is open says it there and on its row
    Given a hub with sign-in off
    When I open the address "/settings#machines"
    Then the page lists no machine waiting for approval
    When a machine named "demo-laptop" waits for approval on the hub
    Then the table "Waiting for approval" says "Hasn't said what pairing changes on it"
    When I skip to the content
    And I press Tab until focus is on the button "Approve demo-laptop"
    And I press Enter
    Then the dialog "Approve demo-laptop?" says "This machine hasn't said what pairing changes on it."
    When the machine "demo-laptop" says what pairing changes on it
    Then the dialog "Approve demo-laptop?" says "Maintenance of photos from this machine is paused until this hub grants it."
    And the dialog "Approve demo-laptop?" doesn't say "hasn't said"
    And the dialog "Approve demo-laptop?" politely says "What pairing changes on demo-laptop has changed. Read it again before you approve."
    And the dialog "Approve demo-laptop?" says "Changed once since this review opened."
    And focus stays on the button "Cancel"
    And the table "Waiting for approval" doesn't say "Hasn't said what pairing changes on it"
    When I listen to what the dialog "Approve demo-laptop?" politely says
    And the machine "demo-laptop" says it maintains "docs" itself too
    Then the dialog "Approve demo-laptop?" says "Maintenance of docs, photos from this machine is paused until this hub grants it."
    And the dialog "Approve demo-laptop?" says "Changed 2 times since this review opened. Read it again before you approve."
    And since I listened, the dialog politely said "What pairing changes on demo-laptop has changed. Read it again before you approve." once
    And focus stays on the button "Cancel"
    And the page has no accessibility violations

  Scenario: The most a machine can say pairing changes on it fits a small window with large text
    Given a viewport of 320 by 256 pixels
    And the reader sets the text size to 200 percent
    And a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub and says the most of what pairing changes on it
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Approve demo-laptop"
    And I press Enter
    Then the dialog "Approve demo-laptop?" says "and 2 more repositories from this machine is paused until this hub grants it."
    And the dialog "Approve demo-laptop?" says "and 2 more repositories out of its report to this hub."
    And the page doesn't scroll sideways
    And the dialog "Approve demo-laptop?" doesn't scroll sideways

  Scenario: An older machine's row says it hasn't said what approving changes on it
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    When I open the address "/settings#machines"
    And I skip to the content
    Then the table "Waiting for approval" says "Hasn't said what pairing changes on it"
    When I press Tab until focus is on the button "Approve demo-laptop"
    And I press Enter
    Then the dialog "Approve demo-laptop?" says "This machine hasn't said what pairing changes on it."

  Scenario: A wrong fingerprint approves nothing, and the review says so
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    When I open the address "/settings#machines"
    And I approve "demo-laptop" on the Machines tab, typing a fingerprint that doesn't match
    Then the dialog "Approve demo-laptop?" says "That isn't right, so the machine wasn't approved."
    And the table "Waiting for approval" lists "demo-laptop" with the key fingerprint the machine showed

  Scenario: With sign-in on, the review approves nothing with the password left empty, even in the sitting that made the token
    Given a hub with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Tab until focus is on the button "Make a pairing token"
    And I press Enter
    Then the dialog "Copy the pairing token" shows the hub key's fingerprint in full
    When a machine named "demo-laptop" pairs with the token the dialog showed
    Then the group "demo-laptop, paired with this token" shows the key fingerprint "demo-laptop" showed
    When I press Escape
    Then the dialog "Copy the pairing token" is closed
    And focus is on the button "Make a pairing token"
    When I press Shift+Tab until focus is on the button "Approve demo-laptop"
    And I press Enter
    And I press Tab until focus is on the button "Approve demo-laptop" in the dialog
    And I press Enter
    Then the dialog "Approve demo-laptop?" says "That isn't right, so the machine wasn't approved."
    And focus is on the textbox "Admin password" in the dialog
    And the table "Waiting for approval" lists "demo-laptop" with the key fingerprint the machine showed

  Scenario: A waiting machine whose hostname looks like an approved one's is noted on its row
    Given a hub with sign-in off
    And a machine named "demo-macbook" is approved on the hub
    And a machine named "demo-rnacbook" waits for approval on the hub
    When I open the address "/settings#machines"
    Then the table "Waiting for approval" says "Looks like demo-macbook"
    And the page has no accessibility violations

  Scenario: Pausing live updates holds the machines' lists still until they resume
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Pause live updates"
    And I press Enter
    Then the button "Pause live updates" is pressed
    And the button "Pause live updates" is described by "Live updates are paused. Nothing has changed since."
    When I note what the table "Waiting for approval" shows
    And a machine named "demo-desktop" waits for approval on the hub
    Then the button "Pause live updates" is described by "Live updates are paused. One change is waiting."
    And the table "Waiting for approval" shows what it showed when I noted it
    And focus stays on the button "Pause live updates"
    And the page has no accessibility violations
    When I press Enter
    Then the button "Pause live updates" is not pressed
    And focus stays on the button "Pause live updates"
    And the table "Waiting for approval" lists "demo-desktop" with the key fingerprint the machine showed

  Scenario: Resuming the machines' lists is said through the announcer, and the tab has no live region of its own
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Pause live updates"
    And I press Enter
    Then the polite region reads "Live updates are paused."
    When a machine named "demo-desktop" waits for approval on the hub
    Then the button "Pause live updates" is described by "Live updates are paused. One change is waiting."
    When I press Enter
    Then the polite region reads "Live updates are on again. One machine started waiting while they were paused."
    And the page has no live region but the announcer's

  Scenario: Leaving Settings ends the pause of the machines' lists
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Pause live updates"
    And I press Enter
    And the button "Pause live updates" is pressed
    And I press Shift+Tab until focus is on the link "Operations"
    And I press Enter
    And I press Shift+Tab until focus is on the button "Settings"
    And I press Enter
    And I press Tab until focus is on the link "Settings"
    And I press Enter
    And I change the address's fragment to "#machines"
    Then the button "Pause live updates" is not pressed
    When a machine named "demo-desktop" waits for approval on the hub
    Then the table "Waiting for approval" lists "demo-desktop" with the key fingerprint the machine showed

  Scenario: A machine that asks to pair while the Machines tab is open is listed at once and announced politely
    Given a hub with sign-in off
    When I open the address "/settings#machines"
    Then the page lists no machine waiting for approval
    When a machine named "demo-laptop" waits for approval on the hub
    Then the table "Waiting for approval" lists "demo-laptop" with the key fingerprint the machine showed
    And the polite region reads "demo-laptop is waiting for approval."

  Scenario: A Machines tab the hub didn't answer says so, and asks again until it does
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And the hub fails its first two answers about its machines
    When I open the address "/settings#machines"
    Then the page says "The hub didn't answer, so its machines can't be listed. The page asks again in a few seconds."
    And the table "Waiting for approval" lists "demo-laptop" with the key fingerprint the machine showed

  Scenario: A machine approved on another page of the hub moves to the Machines tab's approved machines at once
    Given a hub with sign-in off
    And the page's clock stands still from the start until a step moves it on
    And a machine named "demo-laptop" waits for approval on the hub
    When I open the address "/settings#machines"
    Then the table "Waiting for approval" lists "demo-laptop" with the key fingerprint the machine showed
    When a person approves "demo-laptop" on another page of the hub
    Then the table "Approved machines" lists "demo-laptop" with the key fingerprint the machine showed
    And the page lists no machine waiting for approval

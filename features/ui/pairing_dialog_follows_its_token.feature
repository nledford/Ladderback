@ui
Feature: The pairing dialog follows its token
  Once a machine pairs with the token the dialog shows, the dialog puts that
  machine in the token's place: its hostname, machine ID and key fingerprint
  in full, to compare with the machine's own screen, beside Approve and
  Reject named for it. With sign-in on, the admin password that made the
  token also approves its machine, so Approve approves at once; with
  sign-in off, Approve asks for the hub key's fingerprint in the same
  place. Reject asks again in place, starting on Keep waiting; Escape or
  Cancel goes back to the choice. The dialog's status line says
  each outcome. Once another page approves, rejects or removes the machine,
  the dialog keeps its fingerprint, says it no longer waits, and its
  Approve and Reject no longer act. A machine that paired with another
  token waits in the Machines tab's table, and the dialog goes on showing
  its own token (§16, decisions 121 and 193).

  Scenario: A machine that pairs with the shown token takes its place, and is approved in the dialog by keyboard alone
    Given a hub with sign-in off
    When I make a pairing token on the Machines tab
    And a machine named "demo-laptop" pairs with the token the dialog showed
    Then focus is on the group "demo-laptop, paired with this token"
    And the group "demo-laptop, paired with this token" shows the key fingerprint "demo-laptop" showed
    And the group "demo-laptop, paired with this token" holds the buttons "Approve demo-laptop" and "Reject demo-laptop"
    And the dialog "Copy the pairing token" says "demo-laptop paired with this token at"
    And the dialog "Copy the pairing token" doesn't hold the pairing token it showed
    And the dialog "Copy the pairing token" doesn't say "Closing this dialog"
    And the page has no accessibility violations
    When I press Tab until focus is on the button "Approve demo-laptop" in the dialog
    And I press Enter
    Then focus is on the textbox "Hub key fingerprint" in the dialog
    When I type the hub key's fingerprint
    And I press Tab until focus is on the button "Approve demo-laptop" in the dialog
    And I press Enter
    Then the dialog "Copy the pairing token" says "demo-laptop is approved."
    And the group "demo-laptop, paired with this token" holds no button
    And the table "Approved machines" lists "demo-laptop" with the key fingerprint the machine showed
    And the machine "demo-laptop" is told the hub approved it

  Scenario: With sign-in on, the password that made the token approves its machine in the dialog without asking again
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
    When I press Tab until focus is on the button "Approve demo-laptop" in the dialog
    And I press Enter
    Then the dialog "Copy the pairing token" says "demo-laptop is approved."
    And the group "demo-laptop, paired with this token" holds no button
    And the table "Approved machines" lists "demo-laptop" with the key fingerprint the machine showed
    And the machine "demo-laptop" is told the hub approved it
    And the page has no accessibility violations

  Scenario: With sign-in on, once the password that made the token no longer stands, Approve asks for it in place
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
    When the hub starts again
    And I press Tab until focus is on the button "Approve demo-laptop" in the dialog
    And I press Enter
    Then focus is on the textbox "Admin password" in the dialog
    And the dialog "Copy the pairing token" shows no alert
    When I type "demo-admin-pass"
    And I press Tab until focus is on the button "Approve demo-laptop" in the dialog
    And I press Enter
    Then the dialog "Copy the pairing token" says "demo-laptop is approved."
    And the table "Approved machines" lists "demo-laptop" with the key fingerprint the machine showed

  Scenario: A wrong fingerprint approves nothing, and the dialog says so in place
    Given a hub with sign-in off
    When I make a pairing token on the Machines tab
    And a machine named "demo-laptop" pairs with the token the dialog showed
    And I press Tab until focus is on the button "Approve demo-laptop" in the dialog
    And I press Enter
    And I type a fingerprint that isn't the hub key's
    And I press Tab until focus is on the button "Approve demo-laptop" in the dialog
    And I press Enter
    Then the dialog "Copy the pairing token" says "That isn't right, so the machine wasn't approved."
    And focus is on the textbox "Hub key fingerprint" in the dialog
    And the table "Waiting for approval" lists "demo-laptop" with the key fingerprint the machine showed

  Scenario: Escape takes the step-up back to Approve, and Reject asks again in place, starting on Keep waiting
    Given a hub with sign-in off
    When I make a pairing token on the Machines tab
    And a machine named "demo-laptop" pairs with the token the dialog showed
    And I press Tab until focus is on the button "Approve demo-laptop" in the dialog
    And I press Enter
    And I press Escape
    Then focus is on the button "Approve demo-laptop" in the dialog
    When I press Tab until focus is on the button "Reject demo-laptop" in the dialog
    And I press Enter
    Then focus is on the button "Keep waiting" in the dialog
    And the page has no accessibility violations
    When I press Shift+Tab until focus is on the button "Reject demo-laptop" in the dialog
    And I press Enter
    Then the dialog "Copy the pairing token" says "demo-laptop is rejected."
    And the page lists no machine waiting for approval

  Scenario: Escape in the dialog asking to sign in again closes that dialog while a rejection waits for it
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
    And I press Tab until focus is on the button "Reject demo-laptop" in the dialog
    And I press Enter
    And I press Shift+Tab until focus is on the button "Reject demo-laptop" in the dialog
    And the admin password is set anew to "another-admin-pass"
    And I press Enter
    Then the dialog "Sign in again" opens with focus inside it
    When I press Escape
    Then the dialog "Sign in again" is closed
    And the page no longer holds the dialog "Sign in again"
    And the dialog "Copy the pairing token" stays open

  Scenario: A machine that pairs with another token is left to the Machines tab, and the dialog goes on showing its own token
    Given a hub with sign-in off
    When I make a pairing token on the Machines tab
    And a machine named "demo-desktop" pairs with another token of the hub
    Then the table "Waiting for approval" lists "demo-desktop" with the key fingerprint the machine showed
    And the dialog "Copy the pairing token" doesn't say "demo-desktop"
    And the textbox "The pairing token" holds the pairing token the dialog showed
    And focus is on the button "Copy the token"

  Scenario: A machine another page removes keeps its fingerprint in the dialog, and Approve and Reject no longer act
    Given a hub with sign-in off
    When I make a pairing token on the Machines tab
    And a machine named "demo-laptop" pairs with the token the dialog showed
    And a person removes "demo-laptop" on another page of the hub
    Then the dialog "Copy the pairing token" says "demo-laptop no longer waits for approval"
    And the group "demo-laptop, paired with this token" holds the buttons "Approve demo-laptop" and "Reject demo-laptop", both unavailable
    And the group "demo-laptop, paired with this token" shows the key fingerprint "demo-laptop" showed

  Scenario: Escape pressed twice while a rejection waits leaves the dialog open, and the outcome is then said
    Given a hub with sign-in off
    And the hub holds its answer to the page's next rejection of a machine
    When I make a pairing token on the Machines tab
    And a machine named "demo-laptop" pairs with the token the dialog showed
    And I press Tab until focus is on the button "Reject demo-laptop" in the dialog
    And I press Enter
    And I press Shift+Tab until focus is on the button "Reject demo-laptop" in the dialog
    And I press Enter
    And I press Escape
    And I press Escape
    Then the dialog "Copy the pairing token" stays open
    When the hub answers the rejection of a machine it held
    Then the dialog "Copy the pairing token" says "demo-laptop is rejected."

  Scenario: A machine another page approves keeps its fingerprint in the dialog, and Approve and Reject no longer act
    Given a hub with sign-in off
    When I make a pairing token on the Machines tab
    And a machine named "demo-laptop" pairs with the token the dialog showed
    And a person approves "demo-laptop" on another page of the hub
    Then the dialog "Copy the pairing token" says "demo-laptop no longer waits for approval"
    And the group "demo-laptop, paired with this token" holds the buttons "Approve demo-laptop" and "Reject demo-laptop", both unavailable
    And the group "demo-laptop, paired with this token" shows the key fingerprint "demo-laptop" showed

  # With sign-in on Approve approves at once, so a click or double click
  # aimed at Copy the token must not land on it once the machine takes the
  # token's place, before its fingerprint is compared (decision 121).
  Scenario Outline: Approve doesn't take the place of Copy the token, at <width> pixels wide with <size> percent text
    Given a viewport of <width> by <height> pixels
    And the reader sets the text size to <size> percent
    And a hub with sign-in off
    When I make a pairing token on the Machines tab
    And I note where the button "Copy the token" is in the dialog
    And a machine named "demo-laptop" pairs with the token the dialog showed
    Then the group "demo-laptop, paired with this token" shows the key fingerprint "demo-laptop" showed
    And focus is on the group "demo-laptop, paired with this token"
    And the button "Approve demo-laptop" in the dialog stands clear of where "Copy the token" was

    Examples:
      | width | height | size |
      | 1280  | 720    | 100  |
      | 320   | 640    | 200  |

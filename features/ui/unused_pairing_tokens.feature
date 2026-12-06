@ui
Feature: The unused pairing tokens on the hub's page
  Closing the pairing token's dialog keeps the token until it lapses, so a
  machine can still pair with it. Settings' Machines tab lists the unused
  tokens under "Unused pairing tokens", each by its token ID, with when it
  was made and when it lapses, and never its text (I4). A token a machine
  used, or one that lapsed, isn't listed. Revoke ends a token at once, after
  a review that starts on Cancel, and a machine that pairs with it afterward
  is refused. Listing changes nothing and revoking only takes authority
  away, so neither asks for a step-up (§16, decisions 120, 121, 154 and 193).
  "Pause live updates" holds the list still with the machines' tables (A3).

  Scenario: Closing the dialog keeps the token, and a machine can still pair with it
    Given a hub with sign-in off
    When I make a pairing token on the Machines tab
    And I press Escape
    Then the dialog "Copy the pairing token" is closed
    And the table "Unused pairing tokens" lists the token the dialog showed
    And nothing on the page holds the pairing token the dialog showed
    When a machine named "laptop" pairs with the token the dialog showed
    Then the table "Waiting for approval" lists "laptop"
    And the table "Unused pairing tokens" no longer lists the token the dialog showed

  Scenario: The list shows an unused token, with when it was made and when it lapses, and not one a machine used
    Given a hub with sign-in off
    And a machine named "desktop" waits for approval on the hub
    When I make a pairing token on the Machines tab
    And I press Escape
    Then the table "Unused pairing tokens" lists only the token the dialog showed, with when it was made and when it lapses
    And the page has no accessibility violations

  Scenario: A token is revoked by keyboard alone, and a machine that pairs with it afterward is refused
    Given a hub with sign-in off
    When I make a pairing token on the Machines tab
    And I press Escape
    And I press Tab until focus is on the button that revokes the token the dialog showed
    And I press Enter
    Then the review of revoking the token the dialog showed starts on its button "Cancel"
    And the page has no accessibility violations
    When I press Tab until focus is on the review's button that revokes the token the dialog showed
    And I press Enter
    Then focus is on the heading "Unused pairing tokens"
    And the polite region reads that the token the dialog showed was revoked
    And the table "Unused pairing tokens" no longer lists the token the dialog showed
    And the page says "No unused pairing token is waiting for a machine."
    When a machine named "laptop" pairs with the token the dialog showed
    Then the machine "laptop" is refused because the token was canceled on the hub

  # The browser may raise the review's `close` event late (#2039). Focus goes
  # to the list's heading as the revoked token's row leaves, before that
  # event, so it never falls to the page while the event waits (#2052). A
  # second token stays, so its row leaves a table that still shows.
  Scenario: Focus is on the unused tokens' heading as a revoked token's row leaves, before the review's close event comes
    Given a hub with sign-in off
    When I make a pairing token on the Machines tab
    And I press Escape
    And I make another pairing token
    And I press Escape
    And I press Tab until focus is on the button that revokes the token the dialog showed
    And I press Enter
    And I press Tab until focus is on the review's button that revokes the token the dialog showed
    And I press Enter while the browser holds back the dialog's close event
    Then the table "Unused pairing tokens" no longer lists the token the dialog showed
    And focus is on the heading "Unused pairing tokens" before the dialog's held close event comes, and stays there

  Scenario: Cancel in the review of revoking keeps the token
    Given a hub with sign-in off
    When I make a pairing token on the Machines tab
    And I press Escape
    And I press Tab until focus is on the button that revokes the token the dialog showed
    And I press Enter
    And I press Escape
    Then focus is on the button that revokes the token the dialog showed
    And the table "Unused pairing tokens" lists the token the dialog showed

  Scenario: The list never holds a token's text, even while its dialog shows it
    Given a hub with sign-in off
    When I make a pairing token on the Machines tab
    Then the table "Unused pairing tokens" lists the token the dialog showed
    And the table "Unused pairing tokens" holds none of the pairing token the dialog showed

  Scenario: Pausing live updates holds the unused tokens' list still until they resume
    Given a hub with sign-in off
    When I make a pairing token on the Machines tab
    And I press Escape
    Then the table "Unused pairing tokens" lists the token the dialog showed
    When I press Shift+Tab until focus is on the button "Pause live updates"
    And I press Enter
    Then the button "Pause live updates" is pressed
    When a machine named "laptop" pairs with the token the dialog showed
    Then the button "Pause live updates" is described by "Live updates are paused. 2 changes are waiting."
    And the table "Unused pairing tokens" lists the token the dialog showed
    When I press Enter
    Then the button "Pause live updates" is not pressed
    And the table "Unused pairing tokens" no longer lists the token the dialog showed

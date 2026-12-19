@ui
Feature: Rejecting a waiting machine, or removing an approved one, on the hub's page
  On a running hub, Settings → Machines gives each waiting machine a Reject
  button beside Approve, and each approved machine a Remove button. Either
  opens a review that names the machine and shows its key fingerprint in
  full; it starts on Cancel and asks for no step-up, since it only takes
  authority away (decision 154). Once confirmed, the machine leaves its
  table, the page says so, and every other page of the hub drops it at once.

  Scenario: A waiting machine is rejected by keyboard alone, and the machine beside it stays
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And a machine named "demo-desktop" waits for approval on the hub
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Reject demo-laptop"
    And I press Enter
    Then focus is on the button "Cancel"
    And the dialog "Reject demo-laptop?" shows the key fingerprint the machine showed
    And the page has no accessibility violations
    When I press Tab until focus is on the button "Reject demo-laptop" in the dialog
    And I press Enter
    Then the dialog "Reject demo-laptop?" is closed
    And the page says "demo-laptop is rejected."
    And focus is on the heading "Waiting for approval"
    And the table "Waiting for approval" no longer lists "demo-laptop"
    And the table "Waiting for approval" lists "demo-desktop" with the key fingerprint the machine showed

  Scenario: An approved machine is removed by keyboard alone, and focus goes to the approved machines' heading
    Given a hub with sign-in off
    And a machine named "demo-macbook" is approved on the hub
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Remove demo-macbook"
    And I press Enter
    Then focus is on the button "Cancel"
    And the dialog "Remove demo-macbook?" shows the key fingerprint the machine showed
    And the page has no accessibility violations
    When I press Tab until focus is on the button "Remove demo-macbook" in the dialog
    And I press Enter
    Then the dialog "Remove demo-macbook?" is closed
    And the page says "demo-macbook is removed."
    And the page says "No machine is approved yet."
    And focus is on the heading "Approved machines"

  # The browser queues a dialog's `close` event, and may raise it late, after
  # the reader's next key press, or after the row has left (#2039). Focus goes
  # to the table's heading as the machine's row leaves, before that event, so
  # it never falls to the page while the event waits (#2052). A machine stays
  # beside it, so its row leaves a table that still shows.
  Scenario: Focus is on the waiting machines' heading as a rejected machine's row leaves, before the dialog's close event comes
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And a machine named "demo-desktop" waits for approval on the hub
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Reject demo-laptop"
    And I press Enter
    And I press Tab until focus is on the button "Reject demo-laptop" in the dialog
    And I press Enter while the browser holds back the dialog's close event, watching row "demo-laptop" of table "Waiting for approval"
    Then the table "Waiting for approval" no longer lists "demo-laptop"
    And focus is on the heading "Waiting for approval" before the dialog's held close event comes, and stays there

  Scenario: Focus is on the approved machines' heading as a removed machine's row leaves, before the dialog's close event comes
    Given a hub with sign-in off
    And a machine named "demo-macbook" is approved on the hub
    And a machine named "demo-laptop" is approved on the hub
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Remove demo-macbook"
    And I press Enter
    And I press Tab until focus is on the button "Remove demo-macbook" in the dialog
    And I press Enter while the browser holds back the dialog's close event, watching row "demo-macbook" of table "Approved machines"
    Then the table "Approved machines" no longer lists "demo-macbook"
    And focus is on the heading "Approved machines" before the dialog's held close event comes, and stays there

  # Only the row focus is in hands focus on as it leaves: a machine removed
  # on another page takes a row focus isn't in, and focus stays where the
  # reader put it, on a row that stays or outside the table (#2052).
  Scenario: A machine removed on another page leaves focus where it was, on a staying machine's button or on Pause live updates
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And a machine named "demo-desktop" waits for approval on the hub
    And a machine named "demo-tablet" waits for approval on the hub
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Reject demo-desktop"
    And a person removes "demo-laptop" on another page of the hub
    Then the table "Waiting for approval" no longer lists "demo-laptop"
    And focus is kept on the button "Reject demo-desktop"
    When I press Shift+Tab until focus is on the button "Pause live updates"
    And a person removes "demo-tablet" on another page of the hub
    Then the table "Waiting for approval" no longer lists "demo-tablet"
    And focus is kept on the button "Pause live updates"

  Scenario: A machine removed on another page of the hub leaves the Machines tab at once
    Given a hub with sign-in off
    And the page's clock stands still from the start until a step moves it on
    And a machine named "demo-laptop" is approved on the hub
    When I open the address "/settings#machines"
    Then the table "Approved machines" lists "demo-laptop" with the key fingerprint the machine showed
    When a person removes "demo-laptop" on another page of the hub
    Then the page says "No machine is approved yet."

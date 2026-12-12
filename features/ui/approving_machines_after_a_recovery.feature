@ui
Feature: Approving a machine waiting after the hub's recovery, on the hub's page
  A machine that came back by itself after the hub was rebuilt from its
  Recovery Kit is noted on its row, and its review says where to compare its
  key fingerprint, since no pairing token vouches for it. Two rows under one
  name or one machine ID are noted so, and their buttons are told apart by
  the first group of each key's fingerprint (§16, decision 185).

  Scenario: A machine back after the recovery is noted, and its review says where to compare its fingerprint
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And the hub lists "demo-laptop" as waiting after the recovery
    When I open the address "/settings#machines"
    And I skip to the content
    Then the table "Waiting for approval" says "Back after the recovery"
    When I press Tab until focus is on the button "Approve demo-laptop"
    And I press Enter
    Then focus is on the button "Cancel"
    And the dialog "Approve demo-laptop?" says "came back by itself after this hub was rebuilt from its Recovery Kit"
    And the dialog "Approve demo-laptop?" shows the key fingerprint the machine showed
    And the page has no accessibility violations

  Scenario: Two machines waiting under one machine ID are told apart by key, and focus returns to the one reviewed
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And the hub lists a second "demo-laptop" under its machine ID with another key, both waiting after the recovery
    When I open the address "/settings#machines"
    And I skip to the content
    Then the table "Waiting for approval" says "Shares its machine ID" on 2 rows
    When I press Tab until focus is on the button "Approve demo-laptop, key" of the second key
    And I press Enter
    Then the dialog "Approve demo-laptop?" says "Another machine waits under this machine ID"
    When I press Escape
    Then focus is on the button "Approve demo-laptop, key" of the second key
    And the page has no accessibility violations

  Scenario: A waiting machine's buttons are renamed by key when a machine paired with a token takes its name, focus staying on them
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And the hub lists "demo-laptop" as waiting after the recovery
    And the hub lists "demo-desktop" under the name "demo-laptop", paired with a token
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Approve demo-laptop"
    And a machine named "demo-desktop" waits for approval on the hub
    Then the table "Waiting for approval" says "Shares its name" on 1 rows
    And focus is on the button "Approve demo-laptop, key" with the first group of the key "demo-laptop" showed
    And no two of the 4 buttons of the table "Waiting for approval" share a name

  Scenario: Two machines waiting under one name are noted, and approving one says it drops the other
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And a machine named "demo-desktop" waits for approval on the hub
    And the hub lists both as waiting after the recovery under the name "demo-laptop"
    When I open the address "/settings#machines"
    And I skip to the content
    Then the table "Waiting for approval" says "Shares its name" on 2 rows
    When I approve the first "demo-laptop" on the Machines tab, up to its review
    Then the dialog "Approve demo-laptop?" says "drops every other machine waiting under this name"

  Scenario: Rejecting one of two machines under one machine ID says it may wait again
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And the hub lists a second "demo-laptop" under its machine ID with another key, both waiting after the recovery
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Reject demo-laptop, key" of the second key
    And I press Enter
    Then the dialog "Reject demo-laptop?" says "may connect and wait again"
    When I press Escape
    Then focus is on the button "Reject demo-laptop, key" of the second key

  Scenario: The flagged rows fit a narrow window
    Given a viewport of 320 by 640 pixels
    And a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And the hub lists a second "demo-laptop" under its machine ID with another key, both waiting after the recovery
    When I open the address "/settings#machines"
    Then the table "Waiting for approval" says "Shares its machine ID" on 2 rows
    And the page doesn't scroll sideways

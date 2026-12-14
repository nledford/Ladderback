@ui
Feature: The hub's pages say it refuses a machine of another build
  A machine whose build the hub's can't read is refused at its handshake
  (#2031). Until a later connection goes live or sends any frame after the
  hub's Welcome (a waiting machine's: until the hub sends its Welcome), the
  hub's dashboard card says it is refused, its page says which builds don't
  read each other and which to upgrade, and a waiting machine's row on
  Settings → Machines says so too. Each says it in words, never by color
  alone.

  Scenario: A refused machine's card says Refused, and its page says to upgrade it
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And the hub refused the connection of "demo-laptop", which runs "0.6.0", older than the hub's "0.7.0"
    When I open the web UI
    Then the card "demo-laptop" tells "Connection": "Refused"
    When I open the page of the machine "demo-laptop"
    Then the page shows an error alert containing "The hub refuses demo-laptop's connections: it runs Ladderback 0.6.0, older than the hub's 0.7.0. Upgrade demo-laptop to 0.7.0."
    And the page has no accessibility violations

  Scenario: A machine refused by an older hub is told to wait for the hub's upgrade
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And the hub refused the connection of "demo-laptop", which runs "0.8.0", newer than the hub's "0.7.0"
    When I open the page of the machine "demo-laptop"
    Then the page shows an error alert containing "The hub refuses demo-laptop's connections: it runs Ladderback 0.8.0, newer than the hub's 0.7.0. Upgrade the hub to 0.8.0."
    And the page has no accessibility violations

  Scenario: A waiting machine the hub refused says so on its row, reached by keyboard alone
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And the hub refused the connection of "demo-laptop", which runs "0.6.0", older than the hub's "0.7.0"
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Approve demo-laptop"
    Then the row of "demo-laptop" in the table "Waiting for approval" says "The hub refuses demo-laptop's connections: it runs Ladderback 0.6.0, older than the hub's 0.7.0. Upgrade demo-laptop to 0.7.0."
    And the page has no accessibility violations

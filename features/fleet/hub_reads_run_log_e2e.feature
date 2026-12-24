@e2e
Feature: A person on the hub's page reads a run's log from a connected machine
  A run's log stays on the machine that ran it. A person signed in on the
  hub's page reads it a page at a time over the machine's connection: the
  hub sends the read, the machine answers with the newest lines that fit
  one frame, masked as its own page shows them, and the hub passes the
  page on and keeps none of it. A machine that withdrew its consent to its
  hub's commands sends no log, and the hub says so without asking it (§16,
  decision 204).

  Background:
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And a machine named "e2e-laptop" paired with the token from its terminal
    And the machine has the plan "documents" over a real repository
    And the hub has stopped
    And the person approved "e2e-laptop" at the hub's terminal
    And the hub's admin password is "demo-admin-pass"
    And the hub serves again on the same address
    And the person signed in on the hub's page with "demo-admin-pass"

  Scenario: A person reads a backup's log on the hub's page
    Given the machine's daemon starts
    And the hub soon shows "e2e-laptop" online
    When the person runs "documents" on "e2e-laptop" from the hub's page
    Then the machine's backup soon succeeds
    And the hub's page reads that backup's log from "e2e-laptop", newest first, as the machine's own page reads it

  Scenario: A machine that withdrew its consent sends no log
    Given the machine withdrew its consent to its hub's commands
    And the machine's daemon starts
    And the hub soon shows "e2e-laptop" online
    When the person reads the log of a run of "e2e-laptop" from the hub's page
    Then the hub refuses with the code "run-log-not-sent"

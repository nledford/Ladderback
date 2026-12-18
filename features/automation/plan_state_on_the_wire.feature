@e2e
Feature: A plan's state in the daemon's status summary
  The daemon computes each plan's state by one rule (decision 243) and says
  it in its status summary, beside whether a backup of the plan is running
  or waiting its turn, so the web UI, the tray and a script can read the
  same answer rather than derive it. The plan here has no schedule.

  Scenario: A plan's state follows a failed and then a succeeded backup
    Given Ladderback is serving on loopback with the plan "home"
    Then the status summary says the plan "home" is "never-run" and "idle"
    When the plan's repository folder is moved aside
    And the daemon has finished 1 backup of the plan "home"
    Then the status summary says the plan "home" is "failed" and "idle"
    When the plan's repository folder is put back
    And the daemon has finished 1 backup of the plan "home"
    Then the status summary says the plan "home" is "no-schedule" and "idle"

  # The after hook that waits until it is let go holds the backup running
  # however soon the engine finishes its part, so the summary is read while
  # the plan's backup runs.
  Scenario: A plan's activity is running while its backup runs
    Given Ladderback is serving on loopback with the plan "home"
    And the plan's after hook waits until it is let go
    When the daemon starts a backup of the plan "home"
    Then the history page shows the operation running
    And the status summary says the plan "home" is "never-run" and "running"
    When the plan's after hook is let go
    Then the history page shows the operation succeeded
    And the status summary says the plan "home" is "no-schedule" and "idle"

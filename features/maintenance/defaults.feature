Feature: The maintenance schedules a new repository starts with
  A repository created in Ladderback under a name is maintained here, and
  starts with a check on Sunday at 03:00 that reads 5% of its data, and a
  prune an hour later that keeps what it marks for 6 days before a later
  prune deletes it. The prune waits while a scheduled check of the
  repository waits or is queued, even when both wait behind backups
  (#1907); a check skipped, at its turn or for want of AC power, lets the
  prune run with no check that week. Both run in the machine's own time.
  A repository connected or imported starts with neither, since another
  machine may already maintain it; nor does a repository created where an
  entry the configuration already held says, whose entry stays as it was
  (decision 184, point 8; #974).

  Scenario: A repository created under a name is checked, then pruned, every week
    Given a repository the engine identifies
    When the agent initializes the repository as "demo"
    Then the repository "demo" is checked on the schedule "0 3 * * 0", reading "5%"
    And the repository "demo" is pruned on the schedule "0 4 * * 0", keeping what it marks for "6d"

  Scenario: A repository connected to be maintained here starts with no schedule
    Given a repository the engine identifies
    When the agent connects it as "demo" to maintain it from this agent
    Then the repository "demo" asks this agent to maintain it
    And the repository "demo" is neither checked nor pruned on a schedule

  Scenario: A repository connected to be maintained here, its password kept in the keyring, starts with no schedule
    Given a repository the engine identifies
    When the agent connects it as "demo" to maintain it from this agent, keeping the password in the keyring
    Then the keyring entry "ladderback/demo" holds the typed password
    And the repository "demo" asks this agent to maintain it
    And the repository "demo" is neither checked nor pruned on a schedule

  Scenario: Creating a saved repository adds no schedule to its entry
    Given a location the engine finds empty
    And the agent has the repository "demo" configured with its settings, backed up to by the plan "demo-home"
    And the repository "demo" was set by hand to be maintained from this agent
    And the latest operation of the plan "demo-home" failed because no repository is there
    When the agent creates the saved repository "demo"
    Then the creation reports the repository's ID
    And the repository "demo" asks this agent to maintain it
    And the repository "demo" is neither checked nor pruned on a schedule

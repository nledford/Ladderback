Feature: The maintenance schedules a new repository starts with
  A repository created in Ladderback under a name is maintained here, and
  starts with a check on Sunday at 03:00 that reads 5% of its data, and a
  prune an hour later that keeps what it marks for 6 days before a later
  prune deletes it. The check comes first, so a damaged repository is found
  before a prune repacks it. Both run in the machine's own time. A
  repository connected or imported starts with neither, since another
  machine may already maintain it; nor does a repository created where an
  entry the configuration already held says, whose entry stays as it was
  (decision 184, point 8; #974).

  Scenario: A repository created under a name is checked, then pruned, every week
    Given a repository the engine identifies
    When the agent initializes the repository as "demo"
    Then the repository "demo" is checked on the schedule "0 3 * * 0", reading "5%"
    And the repository "demo" is pruned on the schedule "0 4 * * 0", keeping what it marks for "6d"

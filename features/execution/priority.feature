@e2e @serial @needs-priority-tools
Feature: Background work steps aside for the rest of the machine
  A backup, the maintenance that follows it and the hooks around it run at
  the agent's priority, so a game or a film on the same machine keeps the
  processor and the disk first. An agent given no nice works in the
  background: the politest nice, and for a backup the disk's background
  class, the idle class on Linux and the background policy on macOS.
  Maintenance holds the repository's lock, and a hook has a fixed timeout,
  so their disk keeps its turn. Each worker lowers itself before it reads anything, each hook is
  started at the priority, and the priority is read from the system, never
  from the setting. A process that already runs politer than asked stays as
  it is.

  # The 128 GiB file keeps the backup running while its priority is read.
  Scenario: A backup's worker runs in the background unless told otherwise
    Given the agent is given no nice
    And a new repository
    And a plan "home" backing up a folder with a 128 GiB file
    When the agent backs up the plan and the user cancels it once its worker's priority is read
    Then its worker ran at nice 19
    And its worker ran with background I/O

  Scenario: A backup's worker runs at the nice the agent is given
    Given the agent's nice is 7
    And a new repository
    And a plan "home" backing up a folder with a 128 GiB file
    When the agent backs up the plan and the user cancels it once its worker's priority is read
    Then its worker ran at nice 7
    And its worker ran without background I/O

  Scenario: A hook runs at the agent's priority
    Given the agent is given no nice
    And a before hook at the plan level that writes its own priority to the scratch dir
    When the agent runs the operation
    Then the operation ends as succeeded
    And the hook ran at nice 19
    And the hook's disk kept its turn, last among the rest

  Scenario: A hook runs at the nice the agent is given
    Given the agent's nice is 7
    And a before hook at the plan level that writes its own priority to the scratch dir
    When the agent runs the operation
    Then the operation ends as succeeded
    And the hook ran at nice 7
    And the hook ran without background I/O

  # Where the system's tools can't lower it, the hook runs as it started,
  # and the operation names each part of the priority it didn't get, with
  # a closed reason rather than the system's own words.
  Scenario: A hook the system can't lower runs anyway, and the operation says so
    Given the agent's nice is 7
    And the system's tools to lower a process aren't installed
    And a before hook at the plan level that writes its own priority to the scratch dir
    When the agent runs the operation
    Then the operation ends as succeeded with warnings
    And the operation warns that the hook's processor priority wasn't lowered because a tool is missing

  # Through the daemon itself: the nice comes from its config.toml, read at
  # each start, so a change applies from the next backup without a restart.
  Scenario: The daemon lowers its workers and hooks as its config file says at each start
    Given the agent's nice is 7
    And a before hook at the plan level that writes its own priority to the scratch dir
    And Ladderback is serving on loopback with the plan "home"
    And the folder also holds a 128 GiB file
    When the daemon backs up the plan "home" and its worker's priority is read
    Then its worker ran at nice 7
    And the hook ran at nice 7
    When the agent's nice is changed to 12 in the daemon's config file
    And the daemon backs up the plan "home" and its worker's priority is read
    Then its worker ran at nice 12
    And the hook ran at nice 12

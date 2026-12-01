Feature: A machine whose scheduler stops passing lets go of its hub connection
  A heartbeat proves the machine's sync is alive, not its scheduler. So the
  scheduler marks each pass of its loop, at least every 30 seconds, and the
  machine holds a connection to its hub only while its scheduler has passed
  in the last 5 minutes and 30 seconds, counted on its monotonic clock. A
  machine whose scheduler hung lets go of its connection, so its hub shows
  it offline and, 15 minutes later, alerts it (`machine.offline`); once the
  scheduler passes again, the machine connects again. A machine connects
  only after its scheduler's first pass (technical design §5, §7.2; §16,
  decisions 168 and 196).

  Background:
    Given an agent paired with a hub
    And a person approved the agent on the hub

  Scenario: A machine whose scheduler stopped passing lets go of its hub connection
    Given the agent's scheduler passes every 30 seconds
    And the agent keeps syncing with its hub while it runs
    And the agent is connected to its hub
    When the agent's scheduler stops passing
    And 5 minutes pass on the agent's clock
    Then the hub shows the agent online
    When 1 more minute passes on the agent's clock
    Then the hub holds no connection of the agent
    And the hub shows the agent offline

  Scenario: A machine connects to its hub only once its scheduler has passed
    Given the agent's scheduler hasn't passed yet
    And the agent keeps syncing with its hub while it runs
    When 1 minute passes on the agent's clock
    Then the agent never connected to its hub
    When the agent's scheduler passes every 30 seconds
    Then the agent connects to its hub within 2 seconds

  Scenario: A machine connects again once its scheduler passes again
    Given the agent's scheduler passes every 30 seconds
    And the agent keeps syncing with its hub while it runs
    And the agent is connected to its hub
    When the agent's scheduler stops passing
    And 6 minutes pass on the agent's clock
    And the agent's scheduler passes every 30 seconds
    Then the agent connects to its hub within 2 seconds
    And the agent connected to its hub twice
    And the hub shows the agent online

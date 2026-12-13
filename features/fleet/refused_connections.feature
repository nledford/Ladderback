Feature: The hub says when it refuses a machine's connection, and why
  A machine and its hub may run builds that don't read each other's frames,
  as when one of them was upgraded and the other wasn't (#2031). Each side
  names its build in the handshake's first frame, `Connect` and
  `Challenge`. When a machine's frame doesn't read, the hub closes the
  connection with `version-mismatch` and its own build if the machine named
  another build or none, and with `protocol-error` if it named the hub's
  own: then the frame is a fault, not a skew. While the handshake goes on,
  the hub keeps the refusal of a machine it registered, approved or
  waiting, with both builds and which side runs the older release, so its
  pages say which to upgrade. A later connection of that machine clears
  it once it goes live, or, for a waiting machine, once the hub sends its
  `Welcome`. The hub keeps nothing of a machine ID it
  never registered, nor of a frame that doesn't read after its `Welcome`.
  A machine that can't read a frame from the hub its `Challenge` proved
  closes the connection with `version-mismatch` and its own build, and the
  hub keeps that as it keeps its own refusals, so a hub newer than its
  machine says so too (#2210).

  Scenario: A proof the hub can't read from an older release closes the connection, and the hub says the machine is older
    Given a hub running Ladderback "0.7.0"
    And an agent paired with a hub
    And a person approved the agent on the hub
    When the agent, running Ladderback "0.6.0", sends its hub a proof the hub can't read
    Then the hub closes the connection with "version-mismatch 0.7.0"
    And the hub shows the agent's connection refused, its build "0.6.0" older than the hub's "0.7.0"
    And the hub's browsers were told the agent's refused connection changed

  Scenario: A machine that can't read its newer hub's answer closes the connection naming its build, and the hub says the machine is older
    Given a hub running Ladderback "0.8.0"
    And an agent paired with a hub
    And a person approved the agent on the hub
    When the agent, running Ladderback "0.7.0", checks its link to its hub and can't read the hub's answer to its proof
    Then the agent closes the connection with "version-mismatch 0.7.0"
    And the hub shows the agent's connection refused, its build "0.7.0" older than the hub's "0.8.0"
    And the hub's browsers were told the agent's refused connection changed

  Scenario: A machine sends no build to a hub whose Challenge it can't read, and the hub keeps nothing
    Given a hub running Ladderback "0.8.0"
    And an agent paired with a hub
    And a person approved the agent on the hub
    When the agent, running Ladderback "0.7.0", checks its link to a hub whose Challenge it can't read
    Then the agent gives its hub no close reason
    And the hub shows no refused connection of the agent

  Scenario: A machine that names no build is shown as older than the check
    Given a hub running Ladderback "0.7.0"
    And an agent paired with a hub
    And a person approved the agent on the hub
    When the agent, naming no build, sends its hub a proof the hub can't read
    Then the hub closes the connection with "version-mismatch 0.7.0"
    And the hub shows the agent's connection refused, from a build older than the check

  Scenario: A Connect the hub can't read still names the machine and its build
    Given a hub running Ladderback "0.7.0"
    And an agent paired with a hub
    And a person approved the agent on the hub
    When the agent, running Ladderback "0.8.0", sends its hub a Connect the hub can't read
    Then the hub closes the connection with "version-mismatch 0.7.0"
    And the hub shows the agent's connection refused, its build "0.8.0" newer than the hub's "0.7.0"

  Scenario: Two builds of one release are shown as another build
    Given a hub running Ladderback "0.7.0+3f937cf"
    And an agent paired with a hub
    And a person approved the agent on the hub
    When the agent, running Ladderback "0.7.0+a1b2c3d", sends its hub a proof the hub can't read
    Then the hub closes the connection with "version-mismatch 0.7.0"
    And the hub shows the agent's connection refused, its build "0.7.0+a1b2c3d" another build of the hub's "0.7.0+3f937cf"

  Scenario: A frame the hub can't read from the hub's own build is a fault, and nothing is kept
    Given a hub running Ladderback "0.7.0"
    And an agent paired with a hub
    And a person approved the agent on the hub
    When the agent, running Ladderback "0.7.0", sends its hub a proof the hub can't read
    Then the hub closes the connection with "protocol-error"
    And the hub shows no refused connection of the agent

  Scenario: A machine ID the hub never registered is refused, and nothing is kept
    Given a hub running Ladderback "0.7.0"
    And an agent paired with a hub
    And a person approved the agent on the hub
    When a machine the hub doesn't know, running Ladderback "0.6.0", sends the hub a proof the hub can't read
    Then the hub closes the connection with "version-mismatch 0.7.0"
    And the hub keeps no refused connection of the machine it doesn't know

  Scenario: A refused connection clears once the machine's next connection goes live
    Given a hub running Ladderback "0.7.0"
    And an agent paired with a hub
    And a person approved the agent on the hub
    And the agent, running Ladderback "0.6.0", sent its hub a proof the hub can't read
    When the agent, running Ladderback "0.7.0", connects to its hub and its connection goes live
    Then the hub shows no refused connection of the agent
    And the hub's browsers were told the agent's refused connection changed

  Scenario: A waiting machine's refused connection is shown on its row, and clears at its next connection
    Given a hub running Ladderback "0.7.0"
    And an agent paired with a hub
    When the agent, running Ladderback "0.6.0", sends its hub a proof the hub can't read
    Then the hub lists the waiting agent's connection refused, its build "0.6.0" older than the hub's "0.7.0"
    When the agent, running Ladderback "0.7.0", connects to its hub
    Then the hub lists the waiting agent with no refused connection

  Scenario: A person who removes a refused machine removes its refused connection
    Given a hub running Ladderback "0.7.0"
    And an agent paired with a hub
    And a person approved the agent on the hub
    And the agent, running Ladderback "0.6.0", sent its hub a proof the hub can't read
    When the person removes "laptop" on the hub's page
    Then the hub keeps no refused connection of the agent

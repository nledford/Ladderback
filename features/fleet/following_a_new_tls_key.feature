Feature: A paired machine following its hub to a new TLS key
  A hub rebuilt after its disk died, or whose TLS key was reset, serves its
  built-in TLS from a new key, while its hub key is intact. Its machines
  pinned the old key. At an address a machine already knows, it tries the
  address again without the pin, and pins the new key there only once the
  hub's proof, bound to that very session, shows a hub key it trusts. It
  never follows a hub to a new address by itself (technical design §7.2;
  §16, decision 186).

  Scenario: A machine follows its hub to a new TLS key at an address it knows
    Given an agent paired with a hub
    And the hub was rebuilt with a new TLS key, its hub key intact
    When the agent connects to its hub
    Then the hub accepts the agent's proof
    And the agent tried the address in its token again without the pin, once
    And the agent pins the hub's new TLS key at the address in its token

  Scenario: A machine refuses a new TLS key whose hub proves no key it trusts
    Given an agent paired with a hub
    And the hub's address presents a new TLS key
    When another hub that has another key answers its connection
    Then the agent stops because the hub's certificate isn't the one it pinned
    And the agent sent no proof
    And the agent keeps the TLS key it pinned

  Scenario: A machine refuses a hub's proof relayed from another session
    Given an agent paired with a hub
    And someone at the hub's address presents a new TLS key and relays the hub's proof from a session of its own
    When the agent connects to its hub
    Then the agent stops because the hub's certificate isn't the one it pinned
    And the agent sent no proof
    And the agent keeps the TLS key it pinned

  @e2e
  Scenario: A hub rebuilt with a new TLS key at the same name gets its machines back
    Given a laptop paired with a hub over built-in TLS at the name "localhost"
    And the hub has stopped
    And the person approved "e2e-laptop" at the hub's terminal
    When the hub is rebuilt with a new TLS key at the same name, with its hub key intact
    And the machine checks its link to the hub from its terminal
    Then the machine says the hub approved it
    And the laptop pins the certificate key the rebuilt hub serves, at the hub's name

  @e2e
  Scenario: The hub's terminal recommends a name over an IP address only for a token made at one
    When the person asks the hub's terminal for a pairing token for "http://127.0.0.1:9"
    Then the terminal recommends a name kept pointing at the hub over the token's IP address
    When the person asks the hub's terminal for a pairing token for "http://localhost:9"
    Then the terminal recommends no name over an IP address

Feature: One hub per machine
  A machine reports to at most one hub at a time, and a hub reports to no
  other hub (I10). A machine paired with a hub doesn't start as a hub, and
  a machine serving as a hub pairs with no hub: each is refused in words
  that name `ladderback unpair`, the way a machine leaves its hub first. A
  token from a second hub is refused too (`leaving_a_hub.feature`).
  Otherwise the hub's own maintenance would follow two hubs' leases at
  once, and a machine of each could maintain one repository together (I1;
  technical design §7.1, §7.3; §16, decisions 120, 169 and 207).

  Scenario: A machine paired with a hub may not serve as a hub
    Given an agent paired under the hostname "laptop"
    When the agent is asked to serve as a hub
    Then hub mode is refused, as the agent is paired with a hub

  Scenario: A machine that left its hub may serve as a hub
    Given an agent paired under the hostname "laptop"
    And the agent left its hub
    When the agent is asked to serve as a hub
    Then hub mode is allowed

  Scenario: A machine serving as a hub pairs with no hub
    Given a hub with a pairing token
    When an agent serving as a hub pairs with the token
    Then the pairing is refused, as a hub pairs with no other hub
    And the agent pins no hub

  @e2e
  Scenario: A machine paired with a hub doesn't start as a hub, and says how to leave it
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And a machine named "e2e-laptop" paired with the token from its terminal
    When the machine tries to start with "--hub"
    Then the machine doesn't start, and says a hub can't be paired with another hub and to run "ladderback unpair"

  @e2e
  Scenario: A machine whose config.toml turns hub mode on pairs with no hub
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And the machine's config.toml turns hub mode on
    When a machine named "e2e-laptop" pairs with the token from its terminal
    Then the machine's terminal says a hub can't be paired with another hub
    And the machine pins no hub

  @e2e
  Scenario: A machine whose hub pin can't be read doesn't start as a hub, and says how to leave its hub
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And a machine named "e2e-laptop" paired with the token from its terminal
    And the machine's hub pin can't be read
    When the machine tries to start with "--hub"
    Then the machine doesn't start, and says it couldn't read which hub it is paired with and to run "ladderback unpair"

  @e2e
  Scenario: A machine whose config.toml can't be used pairs with no hub, and says to mend the file
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And the machine's config.toml can't be used
    When a machine named "e2e-laptop" pairs with the token from its terminal
    Then the machine's terminal says to mend its config.toml, and that nothing was sent
    And the machine pins no hub

  # Pairing at the terminal can't see a running daemon's flags, so a daemon
  # started with "--hub" alone can still be paired; it then reports to no
  # hub (decision 207, "Hub mode from --hub alone"). The machine looks for
  # its pairing every 30 seconds, so the hub is watched for longer.
  @e2e
  Scenario: A machine serving as a hub from "--hub" alone sends no reports to a hub it is paired with
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And the machine's daemon serves as a hub from "--hub" alone
    And a machine named "e2e-laptop" paired with the token from its terminal
    And the person approved "e2e-laptop" on the hub's page
    Then the hub never shows "e2e-laptop" online while the machine looks for its pairing

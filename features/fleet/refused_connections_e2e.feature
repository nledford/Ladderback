@e2e
Feature: The hub's page says it refuses a machine of another build
  A machine whose build the hub's can't read is refused at its handshake:
  the hub closes the connection with `version-mismatch` and its own build,
  and its page shows the machine refused, naming both builds and which is
  older (#2031).

  Scenario: A machine of an older build is refused, and the hub's page names both builds
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And a machine named "e2e-laptop" paired with the token from its terminal
    And the hub has stopped
    And the person approved "e2e-laptop" at the hub's terminal
    And the hub's admin password is "demo-admin-pass"
    And the hub serves again on the same address
    And the person signed in on the hub's page with "demo-admin-pass"
    When "e2e-laptop", running Ladderback "0.0.1", connects to the hub and sends a proof the hub can't read
    Then the hub closes that connection with "version-mismatch" and its own build
    And the hub's page shows "e2e-laptop" refused, its build "0.0.1" older than the hub's

@e2e
Feature: A real machine reports more repositories than one page holds to its real hub
  A machine that maintains more repositories itself than one page of its
  report holds sends its report to a hub that reads pages in pages, and
  holds a lease on each repository once the hub's last page of grants is
  in (technical design §7.2, §7.3; #2213). Its 20 claims take 3 pages of the
  report, and the hub's answer to them is larger than one frame, so it
  comes in 2 or more pages too. The scenarios on fakes are in
  `reports_in_pages.feature`.

  Scenario: A machine with 20 repositories holds 20 leases
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And a machine named "e2e-laptop" paired with the token from its terminal
    And the machine asks to maintain 20 real repositories itself
    And the hub has stopped
    And the person approved "e2e-laptop" at the hub's terminal
    And the hub serves again on the same address
    When the machine's daemon starts
    Then the machine soon maintains each of its 20 repositories under a lease

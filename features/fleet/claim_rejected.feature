@e2e
Feature: A machine whose claim the hub refuses says who maintains the repository
  The hub holds its own lease on a repository it maintains (§16, decision
  207), so it refuses a paired machine's claim of the same repository. The
  machine tells its notification rules once with `repo.claim_rejected`,
  naming the hub as the machine that holds the lease, and its repository
  list says its maintenance is paused because the hub refused the claim,
  naming the hub, and the hub's page lists the claim it refused the
  machine, naming itself by its full hostname (technical design §7.3; §16,
  decision 210).

  Scenario: A machine's claim of a repository the hub maintains is refused, naming the hub
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And a machine named "e2e-laptop" paired with the token from its terminal
    And the machine has the plan "documents" over a real repository
    And the repository's ID is known
    And a webhook listening on loopback that the rule "refused" sends "repo.claim_rejected" to
    And the machine maintains the repository, and tells that rule
    And the hub has stopped
    And the person approved "e2e-laptop" at the hub's terminal
    And the hub's admin password is "demo-admin-pass"
    And the hub maintains the same repository
    And the hub serves again on the same address
    And the person signed in on the hub's page with "demo-admin-pass"
    And the hub checks the repository, which takes its lease
    When the machine's daemon starts
    Then the webhook is told "repo.claim_rejected" once, for the repository "demo", naming the hub by its hostname
    And the machine soon lists "demo" as paused because the hub maintains it
    And the hub's page soon lists the claim of "e2e-laptop" on "demo" refused, held by the hub

Feature: The hub's page hears when the hub decides a machine's claims
  Each time the hub answers a machine's report of the repositories it
  uses, it decides that machine's claims again, which may refuse a claim
  or end a refusal, so it tells its browsers, and a page that shows the
  claims it refused the machine reads them again. It tells them in
  recovery mode and while its recovery hold runs too, as it keeps the
  report then as well (technical design §7.3; §16, decision 210).

  Scenario: The hub tells its browsers when it decides a machine's claims
    Given an agent paired with a hub
    And a person approved the agent on the hub
    When the agent claims the repository "photos" and hears the hub's answer
    Then the hub's browsers were told the claims of the agent changed

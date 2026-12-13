Feature: A machine its hub refuses for its build says which side to upgrade
  A machine and its hub may run builds that can't read each other's
  messages, as when one of them was upgraded and the other wasn't (#2031).
  Once the hub's `Challenge` proved the hub this machine pinned, or the
  one its token names, the hub's close `version-mismatch` with its release,
  or a message of the hub's that this build can't read, says the two
  builds don't read each other's messages. `ladderback hub-status`,
  `ladderback pair` and pairing from the machine's page then say which
  side to upgrade, naming both builds, by one code, `hub-version-mismatch`.
  A hub whose `Challenge` named no build runs a release from before builds
  were named, older than this machine's. The machine keeps backing up.
  While its reports' connections are refused this way, the machine's page
  says which side to upgrade, until a connection passes (#2208).

  Scenario: A machine whose newer hub can't read its proof is told to upgrade itself to the hub's release
    Given a hub running Ladderback "0.7.0"
    And an agent paired with a hub
    And a person approved the agent on the hub
    When the agent, running Ladderback "0.6.0", checks its link to a hub that can't read its proof
    Then the agent says to upgrade this machine to the hub's "0.7.0", naming its own "0.6.0"

  Scenario: A machine that can't read its older hub's answer is told to upgrade the hub
    Given a hub running Ladderback "0.7.0"
    And an agent paired with a hub
    And a person approved the agent on the hub
    When the agent, running Ladderback "0.8.0", checks its link to its hub and can't read the hub's answer to its proof
    Then the agent says to upgrade the hub to its own "0.8.0", naming the hub's "0.7.0"

  Scenario: A hub that named no build is older than the machine, which is told to upgrade the hub
    Given a hub of a release from before builds were named
    And an agent paired with a hub
    And a person approved the agent on the hub
    When the agent, running Ladderback "0.8.0", checks its link to its hub and can't read the hub's answer to its proof
    Then the agent says to upgrade the hub to its own "0.8.0", the hub having named no build

  Scenario: Pairing with a newer hub that can't read the pairing says to upgrade the machine
    Given a hub running Ladderback "0.7.0"
    And a pairing token
    When a machine running Ladderback "0.6.0" pairs with the token at a hub that can't read its pairing
    Then the pairing says to upgrade this machine to the hub's "0.7.0", naming its own "0.6.0"

  Scenario: Pairing from the page with a newer hub that can't read the pairing says to upgrade the machine
    Given a hub running Ladderback "0.7.0"
    And a pairing token
    When the person, on a machine running Ladderback "0.6.0", pairs from its page with a hub that can't read its pairing
    Then the page says to upgrade this machine to the hub's "0.7.0", naming its own "0.6.0"

  Scenario: While its hub refuses its build, the machine's page says which side to upgrade, until a connection passes
    Given a hub running Ladderback "0.7.0"
    And an agent paired with a hub
    And a person approved the agent on the hub
    When the agent's reports, running Ladderback "0.6.0", connect to a hub that can't read its proof
    Then the machine's page says to upgrade this machine to the hub's "0.7.0", naming its own "0.6.0"
    When the hub reads the agent's frames again and the agent's reports connect
    Then the machine's page says nothing of a refused build

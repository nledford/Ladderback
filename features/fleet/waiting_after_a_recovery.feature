Feature: A hub rebuilt from its Recovery Kit takes its machines back waiting
  After a hub is recovered onto an empty data folder, and while its recovery
  hold runs, a machine that follows the recovery and that the hub doesn't
  know waits for approval under its own machine ID and key, with no pairing
  token (§16, decisions 185 and 203; I1). Nothing a waiting machine says is
  acted on until a person approves it.

  Background:
    Given a hub recovered onto an empty data folder from its Recovery Kit an hour ago

  Scenario: A machine that follows the recovery waits under its own machine ID and key
    Given a laptop that followed the recovery handover
    When the laptop connects to the rebuilt hub
    Then the rebuilt hub holds the laptop waiting for approval under its machine ID and key, and made no pairing token
    And the laptop is told it waits for approval on the rebuilt hub

  Scenario: Nothing a waiting machine reports is acted on
    Given the laptop waits after the recovery
    When the laptop connects to the rebuilt hub, its Hello saying it is held after leaving another hub and that hub is gone
    Then the rebuilt hub keeps neither the hold nor the statement
    And the laptop is told it waits for approval on the rebuilt hub

  Scenario: A waiting machine that connects again keeps its place and its name
    Given the laptop waits after the recovery under the name "laptop"
    When a minute passes and the laptop connects to the rebuilt hub again naming itself "laptop-2"
    Then the rebuilt hub holds one laptop waiting, named "laptop", waiting since it first connected

  Scenario: Two machines under one name both wait, flagged
    Given a stranger that followed the recovery handover naming itself "laptop"
    When the laptop and the stranger connect to the rebuilt hub
    Then both wait, each flagged as sharing its name

  Scenario: Two machines under one machine ID both wait, flagged
    Given a stranger that followed the recovery handover under the laptop's machine ID with a key of its own
    When the laptop and the stranger connect to the rebuilt hub
    Then both wait, each flagged as sharing its machine ID

  Scenario: A waiting machine whose name looks like a registered machine's is flagged with it
    Given an approved machine named "macbook"
    When a machine named "rnacbook" follows the recovery and connects
    Then the hub lists "rnacbook" waiting after the recovery, looking like "macbook"

  Scenario: Two waiting machines whose names look alike flag each other
    Given a machine named "laptop" and one named "lаptop", with a Cyrillic а, that both follow the recovery
    When both connect
    Then each waits, looking like the other

  Scenario: A waiting machine that shares a name is flagged as looking like a lookalike, not like its namesake
    Given a laptop and a stranger that both name themselves "laptop", and a machine named "lаptop", with a Cyrillic а, that follows the recovery
    When the three connect
    Then the two named "laptop" wait, each flagged as sharing its name and looking like "lаptop", not like each other

  Scenario: A second computer under one machine ID and key is refused, as for a paired machine
    Given the laptop waits after the recovery
    When a copy of the laptop's data folder on another computer connects to the rebuilt hub
    Then the copy is refused as another computer under the laptop's machine ID
    And the rebuilt hub holds only the laptop waiting

  Scenario: A 21st machine is turned away and told it waits, and comes in once there is room
    Given 20 machines wait after the recovery, the first since 7 days ago less a minute
    When a 21st machine connects to the rebuilt hub
    Then it is refused because the rebuilt hub's list is full, and is not told to pair again
    When a minute passes and the 21st machine connects to the rebuilt hub again
    Then the 21st machine waits

  Scenario: A fifth machine from one address is turned away
    Given 4 machines from one address wait after the recovery
    When a fifth machine from that address connects to the rebuilt hub
    Then it is refused because the rebuilt hub's list is full, and is not told to pair again
    And a machine from another address waits once it connects

  Scenario: Machines behind a proxy come in 4 at a time
    Given 4 machines wait after the recovery that connected through the proxy
    When a fifth machine connects to the rebuilt hub through the proxy
    Then it is refused because the rebuilt hub's list is full, and is not told to pair again

  Scenario: A waiting machine lapses 7 days after it began waiting
    Given the laptop began waiting after the recovery 7 days ago
    When a NAS that followed the recovery handover connects to the rebuilt hub
    Then the rebuilt hub holds only the NAS waiting

  Scenario: After the hold the hub takes no machine it doesn't know, which pairs with a token
    Given the recovery hold has run
    When the laptop connects to the rebuilt hub
    Then it is refused proof-refused, and is told to pair again with a token
    And no machine waits on the rebuilt hub

  Scenario: A machine a person removed on this hub doesn't wait again
    Given the laptop was approved and then removed on the rebuilt hub
    When the laptop connects to the rebuilt hub
    Then it is told it was removed
    And no machine waits on the rebuilt hub

  Scenario: A key a person removed doesn't wait under a fresh machine ID
    Given the laptop was approved and then removed on the rebuilt hub
    When a machine with the laptop's key and a new machine ID connects to the rebuilt hub
    Then it is refused proof-refused, and is told to pair again with a token
    And no machine waits on the rebuilt hub

  Scenario: A machine rejected after a token paired it, between its proof and its Hello, doesn't wait
    Given the laptop's Hello to the rebuilt hub is held after its proof was taken for the intake
    When the laptop pairs with a token on another connection and a person rejects it
    And the laptop's Hello reaches the rebuilt hub
    Then it is told it was removed
    And no machine waits on the rebuilt hub

  Scenario: A waiting machine that can't be read doesn't stop registered machines from connecting
    Given an approved NAS on the rebuilt hub
    And a waiting machine whose stored entry can't be read, which began waiting 8 days ago
    When the NAS connects to the rebuilt hub
    Then the NAS is told the rebuilt hub approved it
    And a token pairing on the rebuilt hub still pairs

  Scenario: A registered machine whose proof names another key is judged by its registered key alone
    Given the laptop is approved on the rebuilt hub
    When the agent proves itself with its registered key, naming another key
    Then the hub takes the proof under the agent's registered key
    And no machine waits on the rebuilt hub

  Scenario: An ordinary recovery opens no intake
    Given a hub recovered with its recovery seed from its own data folder instead
    When a NAS that followed the recovery handover connects to the rebuilt hub
    Then it is refused proof-refused, and is told to pair again with a token
    And no machine waits on the rebuilt hub

  Scenario: A hold the hub can't read opens no intake
    Given the rebuilt hub's recovery hold file can't be read
    When a NAS that followed the recovery handover connects to the rebuilt hub
    Then it is refused proof-refused, and is told to pair again with a token
    And no machine waits on the rebuilt hub

  # A person approves or rejects a waiting machine one at a time, by its
  # machine ID and the key they compared with the machine's own page,
  # behind a fresh step-up: no token was made, so no same-sitting approval
  # stands for it (decision 185).

  Scenario: A person approves a waiting machine, and it syncs with no pairing token
    Given the laptop waits after the recovery
    When a person approves the laptop on the rebuilt hub's page by its machine ID and key, confirming with the admin password
    Then the laptop is approved on the rebuilt hub, and the hub's browsers are told so as of any approval
    And the laptop's next connection to the rebuilt hub is told it is approved, and no pairing token was made

  Scenario: An approved machine is still granted nothing while the hold runs
    Given the laptop was approved from the intake on the rebuilt hub
    When the laptop asks the rebuilt hub to maintain a repository
    Then the rebuilt hub refuses the claim because its recovery hold runs

  Scenario: Approving a machine drops the others under its name or its machine ID
    Given a stranger that followed the recovery handover naming itself "laptop"
    And the laptop and the stranger wait after the recovery
    When a person approves the laptop on the rebuilt hub's page by its machine ID and key, confirming with the admin password
    Then the rebuilt hub's page lists the laptop approved, and the stranger no longer waits

  Scenario: Approving under a key the person didn't compare approves nothing
    Given the laptop waits after the recovery
    When a person approves the laptop's machine ID on the rebuilt hub's page with another key, confirming with the admin password
    Then the rebuilt hub approves nothing, because no such machine waits
    And the rebuilt hub's page lists only the laptop, waiting after the recovery

  Scenario: A rejected machine leaves no tombstone, and waits again when it reconnects
    Given the laptop waits after the recovery
    When a person rejects the laptop on the rebuilt hub's page
    Then the rebuilt hub dropped the laptop's entry and keeps no tombstone of it
    When the laptop connects to the rebuilt hub
    Then the laptop is told it waits for approval on the rebuilt hub

  Scenario: A waiting machine that pairs with a token no longer waits
    Given the laptop waits after the recovery, as the rebuilt hub's page lists it
    When the laptop pairs with a token made on the rebuilt hub
    Then the rebuilt hub's page lists the laptop once, waiting under that token

  Scenario: A waiting machine is approved at the hub's terminal
    Given the laptop waits after the recovery
    When the person names "laptop" to approve at the rebuilt hub's terminal, and confirms its machine ID and key
    Then the laptop is approved on the rebuilt hub

  Scenario: At the terminal, a name two waiting machines share is refused
    Given a stranger that followed the recovery handover naming itself "laptop"
    And the laptop and the stranger wait after the recovery
    When the person names "laptop" to approve at the rebuilt hub's terminal
    Then the rebuilt hub's terminal refuses, as two machines wait under that name

  # A person approves the machines waiting after a recovery in one list, with
  # one fresh step-up: every machine chosen is approved, or none is (§16,
  # decision 185, item 4).

  Scenario: A person approves two waiting machines in one list with one step-up, and both sync with no pairing token
    Given the laptop and the NAS wait after the recovery
    When a person approves the laptop and the NAS in one list on the rebuilt hub's page, confirming once with the admin password
    Then the laptop and the NAS are approved on the rebuilt hub, and the hub's browsers are told so of each as of any approval
    And the laptop's and the NAS's next connections to the rebuilt hub are told they are approved, and no pairing token was made

  Scenario: A list holding a machine that no longer waits approves none
    Given the laptop and the NAS wait after the recovery
    And a person rejected the NAS on the rebuilt hub's page
    When a person approves the laptop and the NAS in one list on the rebuilt hub's page, confirming once with the admin password
    Then the rebuilt hub approves nothing, naming the NAS's machine ID as no longer waiting
    And the laptop still waits after the recovery

  Scenario: A list holding two machines under one name approves none
    Given a stranger that followed the recovery handover naming itself "laptop"
    And the laptop and the stranger wait after the recovery
    When a person approves the laptop and the stranger in one list on the rebuilt hub's page, confirming once with the admin password
    Then the rebuilt hub approves nothing, because two of the machines chosen share the name "laptop"
    And the laptop and the stranger still wait after the recovery

  Scenario: A list holding a machine whose name a registered machine holds approves none
    Given the laptop and the NAS wait after the recovery
    And a machine named "nas" paired with a token on the rebuilt hub
    When a person approves the laptop and the NAS in one list on the rebuilt hub's page, confirming once with the admin password
    Then the rebuilt hub approves nothing, naming the waiting NAS's machine ID and "nas" as holding its name
    And the laptop and the NAS still wait after the recovery

  Scenario: A wrong admin password approves none of the list, and counts once against the address
    Given the laptop and the NAS wait after the recovery
    When a person approves the laptop and the NAS in one list on the rebuilt hub's page with a wrong admin password
    Then the rebuilt hub approves nothing, refusing the step-up
    And one failed sign-in is counted against the page's address

  Scenario: Approving in one list drops the others under each approved machine's name or machine ID, saying which approval dropped them
    Given a stranger that followed the recovery handover naming itself "laptop"
    And the laptop, the stranger and the NAS wait after the recovery
    When a person approves the laptop and the NAS in one list on the rebuilt hub's page, confirming once with the admin password
    Then the rebuilt hub's page lists the laptop and the NAS approved, and the stranger no longer waits
    And the hub's log says the stranger was dropped because a person approved the laptop

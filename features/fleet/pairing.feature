Feature: Pairing an agent with its hub
  An agent and its hub keep their keys in key files in the data folder,
  never in the database. Anyone holding the secret ones can pose as the hub
  or the agent, so Ladderback's own backups leave them out: a plan over the
  data folder backs up the rest of it and never puts a key in a repository
  another machine can read (technical design §7.1; §16, decisions 120 and
  122). The snapshot is read back with rustic itself, not through
  Ladderback.

  @e2e
  Scenario: A hub's key files stay out of a backup by default
    Given Ladderback is serving on loopback with the plan "home"
    And the plan's source is Ladderback's data folder, which holds the hub's and the agent's key files
    When the daemon has finished 1 backup of the plan "home"
    Then the history page shows the operation succeeded
    And the backup's snapshot leaves out the hub key, the hub's TLS key, the recovery seed and the agent key
    And the backup's snapshot holds the rest of the data folder

  @e2e
  Scenario: A plan's own iglob file can't bring a key file back into a backup
    Given Ladderback is serving on loopback with the plan "home"
    And the plan's source is Ladderback's data folder, which holds the hub's and the agent's key files
    And the plan's iglob file takes in every file
    When the daemon has finished 1 backup of the plan "home"
    Then the history page shows the operation succeeded
    And the backup's snapshot leaves out the hub key, the hub's TLS key, the recovery seed and the agent key
    And the backup's snapshot holds the rest of the data folder

  Scenario: An agent pairs with a hub and waits for approval
    Given a hub with a pairing token
    When an agent pairs with the token
    Then the hub lists the agent under its hostname as waiting for approval
    And the token can't be used again
    And the agent pins the hub's key, its certificate and its recovery key

  Scenario: A token that has lapsed is refused
    Given a hub with a pairing token that has lapsed
    When an agent pairs with the token
    Then the pairing is refused as expired
    And the hub lists no agent

  Scenario: A token that was revoked is refused
    Given a hub with a pairing token
    When the person revokes the token
    And an agent pairs with the token
    Then the pairing is refused as revoked

  Scenario: A new hub key voids every unused token
    Given a hub with a pairing token
    When the hub starts again without its key files and makes new keys
    Then the hub lists no unused token
    When a client that doesn't check the hub's key pairs with the token
    Then the pairing is refused because the hub's key isn't the token's
    And the hub lists no agent

  Scenario: A pairing whose answer was lost can be repeated
    Given an agent that paired but never received the hub's answer
    When it pairs again with the same token
    Then the hub answers it as before and lists one agent

  Scenario: An agent that pairs again under another hostname is told which one the hub holds
    Given an agent paired under the hostname "laptop"
    And a pairing token
    When the same agent pairs with the token under the hostname "desktop"
    Then the agent is told the hub holds it under "laptop"
    And the hub lists one agent, under the hostname "laptop"

  Scenario: A hostname that is taken is refused and the token stays good
    Given an agent paired under the hostname "laptop"
    And a pairing token
    When a second agent named "laptop" pairs with the token
    Then the pairing is refused because the hostname is taken
    And the refusal names the agent that holds it
    When the second agent is renamed "desktop" and pairs with the same token
    Then the hub lists both agents

  Scenario: A name that differs only by normalization is taken
    Given an agent paired under the hostname "café" in one Unicode form
    And a pairing token
    When a second agent named "café" in the other Unicode form pairs with the token
    Then the pairing is refused because the hostname is taken

  Scenario: A lookalike hostname is flagged for the person
    Given an agent paired under the hostname "laptop"
    When another agent pairs as "lаptop" with a Cyrillic letter
    Then the hub lists it as waiting for approval
    And the hub says the name looks like "laptop"

  Scenario: A lookalike that differs by case is flagged
    Given an agent paired under the hostname "Laptop"
    When another agent pairs as "lаptop" with a Cyrillic letter
    Then the hub says the name looks like "Laptop"

  Scenario: A name in another script that looks like no other isn't flagged
    Given an agent paired under the hostname "laptop"
    When another agent pairs as "ノートパソコン"
    Then the hub lists it as waiting for approval
    And the hub says the name looks like no other

  Scenario: A registered agent can't be taken over with another key
    Given an agent paired under the hostname "laptop"
    And a pairing token
    When another machine pairs with the token under the first agent's ID
    Then the pairing is refused because the ID belongs to another key

  Scenario: An agent sends nothing of the token to a hub that isn't the token's
    Given a hub with a pairing token
    When another hub answers at the token's address and the agent pairs with the token
    Then the agent stops because the hub's key isn't the token's
    And the agent sent nothing signed with the token
    And the agent pins no hub

  Scenario: A twenty-first agent waiting for approval is refused and the token stays good
    Given a hub with 20 agents waiting for approval
    And a pairing token
    When a second agent named "one-more" pairs with the token
    Then the pairing is refused because too many agents wait for approval
    And the token is still unused

  Scenario: An agent pairs over its connection with a token pasted between quotes
    Given a hub with a pairing token
    When an agent pairs over its connection with the token pasted between quotes
    Then the hub lists the agent under its hostname as waiting for approval
    And the agent pins the hub's key, its certificate and its recovery key

  Scenario: A token for a plain http address on another machine is refused before connecting
    Given a hub with a pairing token for the address "http://hub.example:9898"
    When an agent pairs over its connection with the token
    Then the agent stops because the address would show the token to the network
    And the agent connected to nothing
    And the hub lists no agent

  Scenario: An agent whose hub doesn't answer pins nothing
    Given a hub with a pairing token
    When an agent pairs over its connection with the token and nothing answers
    Then the agent stops because the hub can't be reached
    And the agent pins no hub
    And the token is still unused

  Scenario: A hub whose key leaked is recovered with the recovery key
    Given a hub whose recovery seed the person kept from its kit
    And an agent paired with a hub
    When the person recovers the hub with the recovery seed
    And the agent connects to its hub
    Then the agent trusts the hub's new key and recovery key, under recovery 1
    And the old key is no hub key to the agent
    And the hub shows the new recovery seed as a kit with the recovery number 1

  Scenario: An agent led onto a leaked key follows the recovery
    Given a hub whose recovery seed the person kept from its kit
    And an agent paired with a hub
    And the person gave the agent an address where someone with the hub's leaked key answers
    When the person recovers the hub with the recovery seed
    And the agent connects while the leaked key still answers at the address the person gave
    Then the agent trusts the hub's new key and recovery key, under recovery 1
    And the agent tried the address the person gave, then the address in its token
    And the old key is no hub key to the agent

  Scenario: A leaked key can't keep an agent from the real hub for good
    Given a hub whose recovery seed the person kept from its kit
    And an agent paired with a hub
    And someone with the hub's leaked key sent the agent the highest possible generation
    When the agent connects to its hub
    Then the agent refuses the hub because its generation went back
    When the person recovers the hub with the recovery seed
    And the agent connects to its hub
    Then the agent trusts the hub's new key and recovery key, under recovery 1
    And the agent holds the hub's own generation

  Scenario: A recovery handover outranks a floor that a leaked key set
    Given a hub whose recovery seed the person kept from its kit
    And an agent paired with a hub
    And a person approved the agent on the hub
    And the hub's leaked key granted the agent a repository at the highest generation and epoch
    When the person recovers the hub with the recovery seed
    And the agent's sync follows the recovery
    Then the agent's sync took the recovered hub's lease on the repository, below that floor

  # A hub rebuilt from its Recovery Kit on an empty data folder takes its
  # recovery number from the kit, as the person types it (decision 185). A
  # number typed above the kit's is still followed: an agent follows a recovery
  # any number above its own, so long as the recovery key it pins signed the
  # first one it follows (decisions 120 and 203).

  Scenario: An agent follows a recovery numbered above the next one, signed by the recovery key it pins
    Given a hub whose recovery seed the person kept from its kit
    And an agent paired with a hub
    And the hub was recovered once, and the agent followed it
    When the hub is recovered from its latest kit with the recovery number typed as 3
    And the agent connects to its hub
    Then the agent trusts the hub's new key and recovery key, under recovery 4

  # A prune deletes only while its machine may still maintain the
  # repository (I1). A hub paired with while a prune deletes could grant the
  # repository to another machine before the deletion ends, so a pairing
  # waits for every prune on the machine that is deleting (#2214).
  Scenario: Pairing is refused while a prune is deleting, naming the repository and the operation
    Given a hub with a pairing token
    When this machine pairs with the token while a prune of the repository deletes
    Then the pairing waits for the prune that is deleting, naming its repository and operation
    And the agent pins no hub
    And the hub lists no agent
    And the prune deleted what it planned
    And the prune's marker is gone

  Scenario: Pairing goes ahead once the prune has ended
    Given a hub with a pairing token
    And this machine pruned the repository
    When this machine pairs with the token
    Then the hub lists the agent under its hostname as waiting for approval

  # A worker can outlive its daemon (off Linux, until its next event): the
  # kernel lets go of its deletion hold only when it exits, so a marker is
  # swept only once its worker has let go of it.
  Scenario: A prune's marker left by a daemon that stopped mid-deletion is swept once its worker has ended
    Given a hub with a pairing token
    And this machine's daemon stopped while a prune of the repository was deleting
    And the prune's worker has ended since
    When this machine's daemon starts again
    And this machine pairs with the token
    Then the prune's marker is gone
    And the hub lists the agent under its hostname as waiting for approval

  Scenario: A prune's worker that outlived its daemon keeps pairing refused until it ends
    Given a hub with a pairing token
    And this machine's daemon stopped while a prune of the repository was deleting
    When this machine's daemon starts again
    And this machine pairs with the token
    Then the pairing waits for the prune that is deleting, naming its repository and operation
    And the prune's marker is kept
    And the hub lists no agent
    When the prune's worker ends
    And this machine pairs with the token
    Then the hub lists the agent under its hostname as waiting for approval

  # A pairing keeps one attempt from before it connects to its end, renewed
  # before each of its waits. A prune that would start deleting meanwhile
  # deletes nothing, since the new hub may grant the repository to another
  # machine; it runs again at its next scheduled run (I1, #2215).
  Scenario: A prune whose first delete meets a pairing under way deletes nothing, and says so
    Given a hub with a pairing token
    And a pairing of this machine with the token is under way
    When this machine prunes the repository
    Then the prune deleted nothing
    And the prune failed because a pairing of this machine was under way

  # A machine that sleeps once its request reached the hub, longer than its
  # attempt lasts, may have pruned meanwhile: it pins nothing, and says the
  # hub may list it, so the person removes it there (I1, #2215).
  Scenario: A pairing whose machine slept after its request while a prune deleted pins no hub, saying the hub may list it
    Given a hub with a pairing token
    When this machine pairs with the token, sleeping 11 minutes once its request reached the hub while a prune of the repository deletes and ends
    Then the pairing stops after its request reached the hub, saying the hub may list this machine
    And the agent pins no hub

  Scenario: A pairing that has renewed past ten minutes from its start still stops a prune
    Given a hub with a pairing token
    And a pairing of this machine with the token began 15 minutes ago and renewed a minute ago, waiting for the hub's answer
    When this machine prunes the repository
    Then the prune deleted nothing
    And the prune failed because a pairing of this machine was under way

  # A pairing whose process died never ends its attempt: it stops nothing
  # once it is more than ten minutes from its last renewal, either way on
  # the clock, since the clock may have been set back since.
  Scenario: A pairing that stopped without ending stops no prune ten minutes after it last renewed
    Given a hub with a pairing token
    And a pairing of this machine with the token stopped without ending 11 minutes ago
    When this machine prunes the repository
    Then the prune deleted what it planned

  Scenario: A pairing that stopped without ending stops no prune once the clock is set back
    Given a hub with a pairing token
    And a pairing of this machine with the token stopped without ending, and the clock was set back 11 minutes since
    When this machine prunes the repository
    Then the prune deleted what it planned

  # One pairing at a time: the page and `ladderback pair` share the guard.
  Scenario: A second pairing is refused while one is under way
    Given a hub with a pairing token
    And a pairing of this machine with the token is under way
    When this machine pairs with the token
    Then the pairing is refused, as another pairing of this machine is under way
    And the hub lists no agent

  Scenario: A pairing goes ahead once the one that stopped without ending has lapsed
    Given a hub with a pairing token
    And a pairing of this machine with the token stopped without ending 11 minutes ago
    When this machine pairs with the token
    Then the hub lists the agent under its hostname as waiting for approval

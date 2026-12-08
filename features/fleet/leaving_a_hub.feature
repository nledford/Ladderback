Feature: Leaving a lost or replaced hub
  A machine paired with a hub keeps the hub's key as its pin and pairs with
  no other hub while it holds it: a token from another hub is refused, in
  words that name both hubs' key fingerprints and the way out. When the hub
  is lost or replaced, the person stops the machine's daemon and runs
  `ladderback unpair` at the machine. Once they confirm, the machine drops
  every lease and epoch floor it took from that hub and the reports it
  hadn't sent it, then forgets the pin: it stands alone and pairs with any
  hub's token. It never keeps a lease of the hub it left, and the hub's own
  lease expiry stays the guarantee on the hub's side (I1). It refuses with
  no terminal to ask on unless given `--yes`, and while the daemon runs
  (technical design §7.1, §7.3; §16, decision 169).

  In the same step as it drops the leases, it keeps a hold after leaving:
  it maintains nothing, on any repository, until 7 days and an hour after
  it left, when every lease the hub it left could have granted any machine
  has run out, an hour past its expiry included. Another machine of that
  hub may hold a lease on a repository this one never held. A new hub's
  grant doesn't end the hold, and leaving again never shortens it (I1;
  §16, decision 213).

  Scenario: A machine that leaves its hub drops its leases and is held after leaving
    Given an agent paired under the hostname "laptop"
    And the agent holds a lease its hub granted
    When the agent leaves its hub
    Then the agent pins no hub
    And the agent holds no lease and no epoch floor
    And the agent maintains nothing until 7 days and an hour from now

  Scenario: A machine that leaves its hub holds its repositories until the hub's leases would have run out
    Given an agent paired under the hostname "laptop" that asks to maintain "photos"
    And the agent holds a lease its hub granted on "photos"
    When the agent leaves its hub
    Then the agent's maintenance of "photos" is held after leaving, until 7 days and an hour from now
    And a prune of "photos" is refused as held after leaving, saying when the hold ends

  Scenario: A repository another machine maintained is held too
    Given an agent paired under the hostname "laptop" that asks to maintain "photos"
    And the hub refused the agent's claim of "photos", naming "desktop"
    When the agent leaves its hub
    Then the agent's maintenance of "photos" is held after leaving, until 7 days and an hour from now

  Scenario: A machine maintains on its own once the hold ends
    Given an agent that left its hub and asks to maintain "photos"
    When 7 days and an hour pass
    Then the agent maintains "photos" on its own

  Scenario: A new hub's grant doesn't end the hold
    Given an agent that left its hub and asks to maintain "photos"
    And the agent paired with another hub, which approved it
    When the other hub grants the agent a lease on "photos"
    Then the agent's maintenance of "photos" is held after leaving
    And a prune of "photos" is refused as held after leaving

  Scenario: Leaving again keeps the later end of the hold
    Given an agent that left its hub 3 days ago and paired with another hub
    When the agent leaves the other hub
    Then the agent's maintenance of "photos" is held after leaving, until 7 days and an hour from now

  Scenario: A machine that left its hub pairs with another hub
    Given an agent paired under the hostname "laptop"
    And the agent left its hub
    When the agent pairs with another hub's token
    Then the agent pins the other hub's key

  Scenario: A machine that leaves its hub drops the reports it hadn't sent it
    Given an agent paired under the hostname "laptop"
    And the agent's outbox holds 2 reports the hub hasn't acknowledged
    When the agent leaves its hub
    Then the agent's outbox holds no report the hub hasn't acknowledged

  Scenario: The next hub gets none of the reports meant for the hub left
    Given an agent paired under the hostname "laptop"
    And the agent's outbox holds 2 reports the hub hasn't acknowledged
    And the agent left its hub
    When the agent pairs with another hub's token and the other hub approves it
    And the agent syncs with the other hub
    Then the other hub holds no report from "laptop"

  Scenario: A machine that left its hub on an earlier release drops the reports it kept as it pairs with the next hub
    Given an agent paired under the hostname "laptop"
    And the agent's outbox holds 2 reports the hub hasn't acknowledged
    And the agent left its hub on an earlier release, which kept the reports it hadn't sent
    When the agent pairs with another hub's token and the other hub approves it
    And the agent syncs with the other hub
    Then the other hub holds no report from "laptop"

  @e2e
  Scenario: A machine leaves its lost hub at its terminal and pairs with the hub that replaces it
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And a machine named "e2e-laptop" paired with the token from its terminal
    And the hub is lost, and a new hub with a pairing token for the same address made at its terminal takes its place
    When the hub serves again on the same address
    And a machine named "e2e-laptop" pairs with the token as it is from its terminal
    Then the machine refuses the token, since it pins the lost hub, naming both hubs' keys and "ladderback unpair"
    When the person unpairs the machine from its terminal with --yes
    Then the machine says it left the hub and holds its repositories until 7 days and an hour from now
    When a machine named "e2e-laptop" pairs with the token as it is from its terminal
    Then the machine is paired and waits for approval

  @e2e
  Scenario: The machine's terminal leaves no hub with no terminal to ask on
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And a machine named "e2e-laptop" paired with the token from its terminal
    When the person unpairs the machine with no terminal to ask on
    Then the terminal left the hub nothing and says to run again with --yes
    And the machine still pins the hub

  @e2e
  Scenario: The machine's terminal leaves no hub while the machine's daemon runs
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And a machine named "e2e-laptop" paired with the token from its terminal
    When the machine's daemon starts
    And the person unpairs the machine from its terminal with --yes
    Then the terminal refuses to unpair while the machine's daemon runs
    And the machine still pins the hub

  @e2e
  Scenario: The machine's terminal says a machine that never paired has no hub to leave
    When the person unpairs the machine from its terminal with --yes
    Then the terminal says the machine isn't paired with a hub

  @e2e
  Scenario: A machine whose hub pin can't be read leaves its hub all the same
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And a machine named "e2e-laptop" paired with the token from its terminal
    And the machine's hub pin can't be read
    When the person unpairs the machine from its terminal with --yes
    Then the machine says it left its hub, which it couldn't name, and holds its repositories until 7 days and an hour from now

  @e2e
  Scenario: A machine that unpairs at its terminal is shown its hold with when it ends
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And a machine named "e2e-laptop" paired with the token from its terminal
    And the machine has the plan "documents" over a real repository
    When the person unpairs the machine from its terminal with --yes
    Then the machine says it left the hub and holds its repositories until 7 days and an hour from now
    When the machine's daemon starts
    Then the machine lists "demo" as held after leaving, until 7 days and an hour after it left

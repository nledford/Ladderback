Feature: Saying at the machine's terminal that the hub it left is gone
  A machine that left its hub with `ladderback unpair` is held after
  leaving: it maintains nothing until every lease that hub could have
  granted any machine has run out, 7 days and an hour after it left. When
  the person knows no other machine still maintains under that hub's
  leases, because the hub was lost 7 days and an hour ago or more, every
  other machine of its fleet left it too, or this machine shares no
  repository with them, they stop the machine's daemon and run `ladderback
  old-hub-gone` at its terminal. Once they confirm, the machine ends the
  hold and keeps their statement, in one step. The statement is their
  word, not proof, so the machine keeps when they said it, the hub it left
  and when the hold would have ended, and says so in its log (technical
  design §7.3, I1; §16, decision 213).

  It ends only the hold it showed. A machine that still pins the hub its
  hold names leaves it first, with `ladderback unpair` again, so that hub
  is never told it is gone. A machine that leaves another hub while its
  hold still runs keeps one hold, from the first leave to the later end,
  naming no hub, so the person vouches for every hub it left since. A hold
  that can't be read is ended too, naming no hub and no end, once the
  machine pins no hub. A machine with no
  running hold changes nothing and says why. The next `unpair` drops the
  statement, and so does pairing again with the hub it names, which says
  that hub runs.

  The machine tells the hub it pins next, in the first message of each
  connection its daemon makes, while the statement stands: the hub lists
  the machine, waiting for approval or approved, saying its person said its
  previous hub is gone, naming that hub or none, when they said so and
  until when the hold would have run, each by the machine's clock. The hub
  shows it for as long as the hold would still have run when it first heard
  it, by its own clock, and never longer than 7 days and an hour, so a
  machine clock set ahead stretches nothing and hearing it again extends
  nothing. A connection that says nothing of it, as `ladderback hub-status`
  makes, leaves what the hub was told.

  While the hold runs, the machine tells the hub it pins next, in the same
  first message, how long the hold still runs. That hub keeps the end by
  its own clock and maintains none of the repositories the machine
  reports, nor any at all until the machine has first reported, until the
  hold ends or the person says the hub the machine left is gone. Its
  Settings → Machines lists the machine, waiting for approval or approved,
  as held after leaving until then, by the hub's own clock. A hub isn't
  held by a machine that left that same hub.

  Rule: Saying the hub it left is gone ends the hold after leaving

    Scenario: A machine whose person says its old hub is gone maintains again at once
      Given an agent that left its hub and asks to maintain "photos"
      When the person says the hub the agent left is gone
      Then the agent maintains "photos" on its own
      And the agent keeps that its person said so now, naming the hub it left and the end of the hold, 7 days and an hour after it left

    Scenario: A hold kept when the hub's pin couldn't be read ends too
      Given an agent whose hub pin couldn't be read when it left its hub, and asks to maintain "photos"
      When the person says the hub the agent left is gone
      Then the agent maintains "photos" on its own
      And the agent keeps that its person said so now, naming no hub, and the end of the hold, 7 days and an hour after it left

    Scenario: Saying it after pairing with the next hub lets that hub's lease count
      Given an agent that left its hub and asks to maintain "photos"
      And the agent paired with another hub, which approved it
      And the other hub granted the agent a lease on "photos"
      When the person says the hub the agent left is gone
      Then the agent maintains "photos" under the other hub's lease

    Scenario: A hold that covers two hubs asks about every hub left since the first
      Given an agent that left its hub and asks to maintain "photos"
      And the agent paired with another hub, which approved it
      And a day passes on the agent's clock
      When the agent leaves the other hub
      Then the person is asked about every hub the agent left since it left its first hub, a day ago

    Scenario: A machine that never left a hub has nothing to end
      Given an agent paired under the hostname "laptop"
      When the person says the hub the agent left is gone
      Then the agent is told it holds nothing after leaving, and keeps no statement

    Scenario: A hold that ran out isn't ended again
      Given an agent that left its hub and asks to maintain "photos"
      And 7 days and an hour pass
      When the person says the hub the agent left is gone
      Then the agent is told its hold ran out, and keeps no statement

    Scenario: Saying it twice keeps the first statement
      Given an agent that left its hub, and its person said that hub is gone 2 hours ago
      When the person says the hub the agent left is gone
      Then the agent is told it was said 2 hours ago, and keeps that statement

    Scenario: A machine whose hold still names the hub it pins leaves first
      Given an agent paired under the hostname "laptop" that kept its hold but couldn't forget its pin
      When the person says the hub the agent left is gone
      Then the agent is told to run unpair again, and is still held after leaving

    Scenario: A hold that can't be read is ended, naming no hub
      Given an agent that left its hub, whose hold can't be read, and asks to maintain "photos"
      When the person says the hub the agent left is gone
      Then the agent maintains "photos" on its own
      And the agent keeps that its person said so now, naming no hub and no end

    Scenario: Leaving the next hub holds again and drops the statement
      Given an agent that left its hub, and its person said that hub is gone
      And the agent paired with another hub, which approved it
      When the agent leaves the other hub
      Then the agent's maintenance of "photos" is held after leaving, until 7 days and an hour from now
      And the agent keeps no statement

    Scenario: Pairing again with the hub said to be gone drops the statement
      Given an agent that left its hub, and its person said that hub is gone
      When the agent pairs with its first hub's token again
      Then the agent keeps no statement
      And the agent's first hub is never told it was said to be gone

  @e2e
  Scenario: A machine that left its hub says at its terminal that the hub is gone, and maintains again
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And a machine named "e2e-laptop" paired with the token from its terminal
    And the machine has the plan "documents" over a real repository
    And the person unpaired the machine from its terminal with --yes
    When the person says at the machine's terminal that its old hub is gone, with --yes
    Then the terminal says the hold ended, naming the hub's key fingerprint and when the hold would have ended
    When the machine's daemon starts
    Then the machine lists "demo" as maintained here
    And the daemon's log says its person said the hub it left is gone

  @e2e
  Scenario: The machine's terminal ends no hold while the machine's daemon runs
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And a machine named "e2e-laptop" paired with the token from its terminal
    And the machine has the plan "documents" over a real repository
    And the person unpaired the machine from its terminal with --yes
    When the machine's daemon starts
    And the person says at the machine's terminal that its old hub is gone, with --yes
    Then the terminal refuses to end the hold while the machine's daemon runs
    And the machine lists "demo" as held after leaving, until 7 days and an hour after it left

  Rule: The next hub shows it

    Scenario: The next hub shows a waiting machine whose person said its old hub is gone
      Given an agent that left its hub, and its person said that hub is gone
      When the agent pairs with another hub's token
      And the agent connects to the other hub
      Then the other hub lists "laptop" as waiting, saying its person said its previous hub is gone, naming that hub, when, and until when the hold would have run

    Scenario: A statement naming no hub is shown too
      Given an agent whose hub pin couldn't be read when it left its hub, and asks to maintain "photos"
      And the person says the hub the agent left is gone
      When the agent pairs with another hub's token
      And the agent connects to the other hub
      Then the other hub lists "laptop" as waiting, saying its person said its previous hub is gone, naming no hub, when, and until when the hold would have run

    Scenario: Said after pairing, the next hub shows it at the machine's next connection
      Given an agent that left its hub and asks to maintain "photos"
      And the agent paired with another hub, which approved it
      When the person says the hub the agent left is gone
      And the agent connects to the other hub
      Then the other hub lists "laptop" as approved, saying its person said its previous hub is gone, naming that hub, when, and until when the hold would have run

    Scenario: The next hub stops showing it once the hold would have ended, by its own clock
      Given an agent that left its hub, and its person said that hub is gone
      And the agent paired with another hub, which approved it
      And the agent connected to the other hub
      When 7 days pass on the other hub's clock
      Then the other hub still lists "laptop" as approved, saying its person said its previous hub is gone
      When another hour passes on the other hub's clock
      Then the other hub lists "laptop" saying nothing of a previous hub

    Scenario: Hearing it again doesn't keep it up longer
      Given an agent that left its hub, and its person said that hub is gone
      And the agent paired with another hub, which approved it
      And the agent connected to the other hub
      Then the other hub still lists "laptop" as approved, saying its person said its previous hub is gone
      When 7 days pass on the other hub's clock
      And the agent connects to the other hub
      And another hour passes on the other hub's clock
      Then the other hub lists "laptop" saying nothing of a previous hub

    Scenario: A machine whose clock runs a year ahead can't keep it up longer
      Given an agent whose clock runs a year ahead of the other hub's, that left its hub, and its person said that hub is gone
      And the agent paired with another hub, which approved it
      When the agent connects to the other hub
      Then the other hub still lists "laptop" as approved, saying its person said its previous hub is gone
      When 7 days and an hour pass on the other hub's clock
      Then the other hub lists "laptop" saying nothing of a previous hub

    Scenario: A connection that doesn't say it leaves what the hub was told
      Given an agent that left its hub, and its person said that hub is gone
      And the agent paired with another hub, which approved it
      And the agent connected to the other hub
      When the agent connects to the other hub saying nothing of a previous hub
      Then the other hub still lists "laptop" as approved, saying its person said its previous hub is gone

  Rule: The next hub honors the hold

    Scenario: The next hub doesn't maintain what a held machine reports
      Given an agent that left its hub and asks to maintain "photos"
      And the agent paired with another hub, which approved it
      And the other hub asks to maintain "photos" itself
      When the agent connects to the other hub
      Then the other hub's own maintenance of "photos" is refused because "laptop" is held after leaving, for 7 days and an hour

    Scenario: A machine approved while held holds the next hub until it reports
      Given an agent that left its hub and asks to maintain "photos"
      And the agent paired with another hub
      And the other hub asks to maintain "music" itself
      And the agent connected to the other hub
      When the other hub approves the agent
      Then the other hub's own maintenance of "music" is refused because "laptop" is held after leaving, for 7 days and an hour
      When the agent connects to the other hub
      Then the other hub's own maintenance of "music" is permitted

    Scenario: A machine whose clock runs a year ahead holds the next hub no longer
      Given an agent whose clock runs a year ahead of the other hub's, that left its hub and asks to maintain "photos"
      And the agent paired with another hub, which approved it
      And the other hub asks to maintain "photos" itself
      When the agent connects to the other hub
      Then the other hub's own maintenance of "photos" is refused because "laptop" is held after leaving, for 7 days and an hour
      When 7 days and an hour pass on the other hub's clock
      Then the other hub's own maintenance of "photos" is permitted

    Scenario: Saying the old hub is gone frees the next hub at the next connection
      Given an agent that left its hub and asks to maintain "photos"
      And the agent paired with another hub, which approved it
      And the other hub asks to maintain "photos" itself
      When the agent connects to the other hub
      Then the other hub's own maintenance of "photos" is refused because "laptop" is held after leaving
      When the person says the hub the agent left is gone
      And the agent connects to the other hub
      Then the other hub's own maintenance of "photos" is permitted

    Scenario: A connection that says nothing of a hold leaves it as it was
      Given an agent that left its hub and asks to maintain "photos"
      And the agent paired with another hub, which approved it
      And the other hub asks to maintain "photos" itself
      And the agent connected to the other hub
      When the agent connects to the other hub saying nothing of a previous hub
      Then the other hub's own maintenance of "photos" is refused because "laptop" is held after leaving

    Scenario: A hold the machine can't read holds the next hub too
      Given an agent that left its hub, whose hold can't be read, and asks to maintain "photos"
      And the agent paired with another hub, which approved it
      And the other hub asks to maintain "photos" itself
      When the agent connects to the other hub
      Then the other hub's own maintenance of "photos" is refused because "laptop" is held after leaving, for 7 days and an hour

    Scenario Outline: The next hub lists a held machine, and until when
      Given an agent that left its hub and asks to maintain "photos"
      And the agent paired with another hub<approval>
      When the agent connects to the other hub
      Then the other hub lists "laptop" as <status>, held after leaving its previous hub for 7 days and an hour

      Examples:
        | approval            | status   |
        |                     | waiting  |
        | , which approved it | approved |

    Scenario: The next hub stops listing the hold once it ends, by its own clock
      Given an agent that left its hub and asks to maintain "photos"
      And the agent paired with another hub, which approved it
      And the agent connected to the other hub
      Then the other hub lists "laptop" as approved, held after leaving its previous hub for 7 days and an hour
      When 7 days and an hour pass on the other hub's clock
      Then the other hub lists "laptop" saying nothing of a hold

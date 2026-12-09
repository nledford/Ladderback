Feature: A machine tells its notification rules when two hubs were recovered from one Recovery Kit
  A machine that keeps a forked recovery tells its own rules once, with
  `hub.forked`, naming itself, both hubs and when it first saw them. It
  marks the fork told in its pin, so a restart tells nothing again; a fork
  a token settled is never told again, and a later fork from the kit is.
  Telling never holds up the heartbeats (§7.2, §11; §16, decisions 212,
  199 and 215).

  Scenario: The first sight of two hubs is told once, naming both
    Given a laptop that followed recovery 3 from the Recovery Kit of recovery 2
    And the agent has a rule that sends "hub.forked" to the webhook channel "home"
    When another hub, recovered from the same kit as recovery 7, answers while the laptop's daemon runs
    Then the agent's rules were sent "hub.forked" for "laptop", naming the hub under recovery 3 and the hub under recovery 7
    When 16 minutes go by on the agent's clock
    Then the agent's rules were sent only one "hub.forked"

  Scenario: A restart tells nothing again
    Given a laptop that followed recovery 3 from the Recovery Kit of recovery 2
    And the agent has a rule that sends "hub.forked" to the webhook channel "home"
    And another hub, recovered from the same kit as recovery 7, answered while the laptop's daemon ran
    When the laptop's daemon starts again
    Then the agent's rules were sent only one "hub.forked"

  Scenario: A fork kept while no rule sent it is told once a rule does
    Given a laptop that followed recovery 3 from the Recovery Kit of recovery 2
    And the agent has a rule that sends "hub.unreachable" to the webhook channel "home"
    And another hub, recovered from the same kit as recovery 7, answered while the laptop's daemon ran
    When the agent's rule is changed to send "hub.forked" to the webhook channel "home"
    And 16 minutes go by on the agent's clock
    Then the agent's rules were sent "hub.forked" for "laptop", naming the hub under recovery 3 and the hub under recovery 7

  Scenario: A fork the laptop followed neither side of is told, naming both hubs, and not again once it follows one
    Given a laptop that holds the recovery key of recovery 2
    And the agent has a rule that sends "hub.forked" to the webhook channel "home"
    And one hub answered with recovery 3 and another with recovery 9, both from that kit
    When the laptop's daemon starts again
    Then the agent's rules were sent "hub.forked" for "laptop", naming the hub under recovery 9 and the hub under recovery 3
    When the hub under recovery 3 stops answering
    And the laptop's daemon starts again
    Then the laptop follows the hub under recovery 9 and still keeps the other
    And the agent's rules were sent only one "hub.forked"

  Scenario: A fork a token ended, then another recovery from the kit, is told again
    Given a laptop that followed recovery 3 from the Recovery Kit of recovery 2
    And the agent has a rule that sends "hub.forked" to the webhook channel "home"
    And another hub, recovered from the same kit as recovery 7, answered while the laptop's daemon ran
    And the laptop paired again with a token from the hub it follows
    When another hub, recovered from the same kit as recovery 8, answers while the laptop's daemon runs
    Then the agent's rules were sent "hub.forked" twice, the second naming recovery 8

  Scenario: A fork a token settled isn't told again
    Given a laptop that followed recovery 3 from the Recovery Kit of recovery 2
    And the agent has a rule that sends "hub.forked" to the webhook channel "home"
    And another hub, recovered from the same kit as recovery 7, answered while the laptop's daemon ran
    And the laptop paired again with a token from the hub it follows
    And the laptop is given the other hub's address again
    When the laptop's daemon starts again
    Then the agent's rules were sent only one "hub.forked"

  Scenario: A fork kept while the connection holds is told by the next look, 15 minutes after the last, not before
    Given a laptop that followed recovery 3 from the Recovery Kit of recovery 2
    And the agent has a rule that sends "hub.forked" to the webhook channel "home"
    And the laptop's daemon starts again
    When the person gives the laptop the address of another hub, recovered from the same kit as recovery 7
    And 1 minute goes by on the agent's clock
    Then the agent's rules were sent nothing
    When 14 minutes go by on the agent's clock
    Then the agent's rules were sent "hub.forked" for "laptop", naming the hub under recovery 3 and the hub under recovery 7

  Scenario: A channel slow to take hub.forked doesn't hold up the heartbeats
    Given a laptop that followed recovery 3 from the Recovery Kit of recovery 2
    And the agent has a rule that sends "hub.forked" to the webhook channel "home"
    And the laptop's daemon starts again
    And the webhook channel "home" is slow to answer
    When the person gives the laptop the address of another hub, recovered from the same kit as recovery 7
    And 15 minutes go by on the agent's clock
    Then the laptop's heartbeats go on for 2 minutes while its rules are told
    And a pairing on the laptop isn't refused while its rules are told
    When the webhook channel "home" answers
    Then the agent's rules were sent "hub.forked" for "laptop", naming the hub under recovery 3 and the hub under recovery 7

  Scenario: A fork the connection finds when it is made again is told at its first look
    Given a laptop that followed recovery 3 from the Recovery Kit of recovery 2
    And the agent has a rule that sends "hub.forked" to the webhook channel "home"
    And another hub, recovered from the same kit as recovery 7, answers at an address the laptop wasn't given
    And the laptop's daemon starts again
    When the laptop is given the other hub's address
    And the laptop's connection to its hub drops
    And 1 minute goes by on the agent's clock
    Then the agent's rules were sent "hub.forked" for "laptop", naming the hub under recovery 3 and the hub under recovery 7

  Scenario: A daemon that starts while the channel is slow tells once it answers
    Given a laptop that followed recovery 3 from the Recovery Kit of recovery 2
    And the agent has a rule that sends "hub.forked" to the webhook channel "home"
    And the webhook channel "home" is slow to answer
    When another hub, recovered from the same kit as recovery 7, answers while the laptop's daemon runs
    And the webhook channel "home" answers
    Then the agent's rules were sent "hub.forked" for "laptop", naming the hub under recovery 3 and the hub under recovery 7

  Scenario: A fork kept while the configuration can't be read is told once it can
    Given a laptop that followed recovery 3 from the Recovery Kit of recovery 2
    And the agent has a rule that sends "hub.forked" to the webhook channel "home"
    And the agent's configuration can't be read
    And another hub, recovered from the same kit as recovery 7, answered while the laptop's daemon ran
    Then the agent's rules were sent nothing
    When the agent's configuration can be read again
    And 16 minutes go by on the agent's clock
    Then the agent's rules were sent "hub.forked" for "laptop", naming the hub under recovery 3 and the hub under recovery 7

  Scenario: hub.forked pings a healthchecks check's fail URL
    Given a laptop that followed recovery 3 from the Recovery Kit of recovery 2
    And the agent has a rule that sends "hub.forked" to the healthchecks channel "home-check"
    When another hub, recovered from the same kit as recovery 7, answers while the laptop's daemon runs
    Then the agent's rules pinged only "fail"

  Scenario: A hub's command is answered while a channel is slow to take hub.forked
    Given an agent paired with a hub
    And a person approved the agent on the hub
    And the machine has the plan "photos"
    And the machine's pin keeps two hubs recovered from one Recovery Kit
    And the agent has a rule that sends "hub.forked" to the webhook channel "home"
    And the webhook channel "home" is slow to answer
    And the machine syncs with its hub
    When a person on the hub asks the machine to run the plan "photos" while its rules are told
    Then the machine started a backup of "photos" for the hub's session
    And the hub told the person the machine started that backup

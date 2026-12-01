Feature: A machine tells its own rules when it can't reach its hub
  A hub that is down sends no alert, so each approved machine counts how
  long it hasn't reached its hub, on its monotonic clock, from the hub's
  last answer to a heartbeat. Once that is 15 minutes, it tells its own
  notification rules, once, with `hub.unreachable`, naming itself and
  since when. When the hub answers a heartbeat again, it tells them
  `hub.reachable`, but only when it alerted. A machine its hub holds
  pending, or removed, sends neither. A healthchecks
  channel is pinged `fail` for the alert and success for the return
  (technical design §7.2, §11; §16, decision 199).

  Background:
    Given an agent paired with a hub

  Scenario: A machine whose hub hasn't answered for 15 minutes is alerted once, counted from the last answer
    Given a person approved the agent on the hub
    And the agent has a rule that sends "hub.unreachable, hub.reachable" to the webhook channel "home"
    And the agent keeps syncing with its hub while it runs
    And the agent is connected to its hub
    And 10 minutes go by on the agent's clock
    When the agent's hub goes down
    And 14 minutes go by on the agent's clock
    Then the agent's rules were sent nothing
    When 1 more minute goes by on the agent's clock
    Then the agent's rules were sent "hub.unreachable" for "laptop", since 15 minutes ago
    When 60 more minutes go by on the agent's clock
    Then the agent's rules were sent only "hub.unreachable"

  Scenario: A machine that reaches its hub again after its alert tells it
    Given a person approved the agent on the hub
    And the agent has a rule that sends "hub.unreachable, hub.reachable" to the webhook channel "home"
    And the agent keeps syncing with its hub while it runs
    And the agent is connected to its hub
    When the agent's hub goes down
    And 20 minutes go by on the agent's clock
    And the agent's hub comes back
    And the agent reaches its hub again
    Then the agent's rules were sent "hub.unreachable", then "hub.reachable" for "laptop", now

  Scenario: A drop shorter than 15 minutes says nothing, then or on its return
    Given a person approved the agent on the hub
    And the agent has a rule that sends "hub.unreachable, hub.reachable" to the webhook channel "home"
    And the agent keeps syncing with its hub while it runs
    And the agent is connected to its hub
    When the agent's hub goes down
    And 14 minutes go by on the agent's clock
    And the agent's hub comes back
    And the agent reaches its hub again
    And 60 more minutes go by on the agent's clock
    Then the agent's rules were sent nothing

  Scenario: A machine still waiting for approval alerts nothing
    Given the agent has a rule that sends "hub.unreachable, hub.reachable" to the webhook channel "home"
    And the agent keeps syncing with its hub while it runs
    And 1 minute goes by on the agent's clock
    And the hub holds the agent pending
    When the agent's hub goes down
    And 60 minutes go by on the agent's clock
    And the agent's hub comes back
    And 10 more minutes go by on the agent's clock
    Then the agent's rules were sent nothing

  Scenario: A healthchecks channel is pinged fail when the hub is unreachable and success when it is back
    Given a person approved the agent on the hub
    And the agent has a rule that sends "hub.unreachable, hub.reachable" to the healthchecks channel "home-check"
    And the agent keeps syncing with its hub while it runs
    And the agent is connected to its hub
    When the agent's hub goes down
    And 15 minutes go by on the agent's clock
    And the agent's hub comes back
    And the agent reaches its hub again
    Then the agent's rules pinged "fail" and then "success"

  Scenario: Heartbeats the hub answers while the machine lists its repositories start the count over
    Given a person approved the agent on the hub
    And the agent has a rule that sends "hub.unreachable, hub.reachable" to the webhook channel "home"
    And the agent's listings each take 30 minutes
    And the agent keeps syncing with its hub while it runs
    And the agent is connected to its hub
    And 20 minutes go by on the agent's clock
    When the agent's hub goes down
    And 14 minutes go by on the agent's clock
    Then the agent's rules were sent nothing
    When 1 more minute goes by on the agent's clock
    Then the agent's rules were sent "hub.unreachable" for "laptop", since 15 minutes ago

  Scenario: A hub that takes the machine's handshakes but never answers its heartbeats is alerted
    Given a person approved the agent on the hub
    And the agent has a rule that sends "hub.unreachable, hub.reachable" to the webhook channel "home"
    And the agent keeps syncing with its hub while it runs
    And the agent is connected to its hub
    When the agent's hub takes its handshakes but never answers its heartbeats
    And 14 minutes go by on the agent's clock
    Then the agent's rules were sent nothing
    When 1 more minute goes by on the agent's clock
    Then the agent's rules were sent "hub.unreachable" for "laptop", since 15 minutes ago

  Scenario: A machine whose hub is back after a minute reconnects within its backoff, not at the alert
    Given a person approved the agent on the hub
    And the agent has a rule that sends "hub.unreachable, hub.reachable" to the webhook channel "home"
    And the agent keeps syncing with its hub while it runs
    And the agent is connected to its hub
    When the agent's hub goes down
    And 1 minute goes by on the agent's clock
    And the agent's hub comes back
    Then the agent reaches its hub again within 5 seconds
    And the agent's rules were sent nothing

  Scenario: A machine its hub removed alerts nothing
    Given a person approved the agent on the hub
    And the agent has a rule that sends "hub.unreachable, hub.reachable" to the webhook channel "home"
    And the agent keeps syncing with its hub while it runs
    And the agent is connected to its hub
    When the person removes "laptop" on the hub's page
    And 60 minutes go by on the agent's clock
    Then the agent's rules were sent nothing

  Scenario: A machine its hub holds pending again, then can't reach, alerts nothing
    Given a person approved the agent on the hub
    And the agent has a rule that sends "hub.unreachable, hub.reachable" to the webhook channel "home"
    And the agent keeps syncing with its hub while it runs
    And the agent is connected to its hub
    When the hub holds the agent pending again
    And 1 minute goes by on the agent's clock
    And the agent's hub goes down
    And 60 minutes go by on the agent's clock
    Then the agent's rules were sent nothing

  Scenario: An alert no rule sent stays due, and is sent once a rule asks for it
    Given a person approved the agent on the hub
    And the agent has a rule that sends "hub.reachable" to the webhook channel "home"
    And the agent keeps syncing with its hub while it runs
    And the agent is connected to its hub
    When the agent's hub goes down
    And 20 minutes go by on the agent's clock
    Then the agent's rules were sent nothing
    When the agent's rule is changed to send "hub.unreachable, hub.reachable" to the webhook channel "home"
    And 5 more minutes go by on the agent's clock
    Then the agent's rules were sent "hub.unreachable" for "laptop", since 25 minutes ago

  Scenario: A machine whose scheduler stalled counts nothing of the stall
    Given a person approved the agent on the hub
    And the agent has a rule that sends "hub.unreachable, hub.reachable" to the webhook channel "home"
    And the agent's scheduler passes every 30 seconds
    And the agent keeps syncing with its hub while it runs
    And the agent is connected to its hub
    When the agent's scheduler stops passing
    And 20 minutes pass on the agent's clock
    And the agent's hub goes down
    And the agent's scheduler passes every 30 seconds
    And 60 minutes pass on the agent's clock
    Then the agent's rules were sent nothing

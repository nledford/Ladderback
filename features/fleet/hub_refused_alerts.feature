Feature: A machine tells its own rules when its hub refuses its build
  A hub that can't read this machine's build, or that sends frames this
  build can't read, refuses each of its sessions once its `Challenge`
  proved it the pinned hub. The machine tells its own notification rules
  `hub.refused` once for a streak of such sessions, naming itself and
  since when, and again only after a handshake passes. Its outage count
  for `hub.unreachable` goes on as it would, on its own timer (technical
  design §7.2, §11; #2031).

  Background:
    Given a hub running Ladderback "0.7.0"
    And an agent paired with a hub
    And a person approved the agent on the hub

  Scenario: A streak of refused sessions is told once, and again after a handshake passes
    Given the agent has a rule that sends "hub.refused" to the webhook channel "home"
    And the agent keeps syncing with its hub while it runs
    And the agent is connected to its hub
    When the agent's hub starts refusing its build
    And 10 minutes go by on the agent's clock
    Then the agent's rules were sent, in order, "hub.refused"
    When the agent's hub reads its build again
    And the agent reaches its hub again
    And the agent's hub starts refusing its build
    And 10 minutes go by on the agent's clock
    Then the agent's rules were sent, in order, "hub.refused, hub.refused"

  Scenario: A refused machine still alerts its hub unreachable on its own timer
    Given the agent has a rule that sends "hub.refused, hub.unreachable" to the webhook channel "home"
    And the agent keeps syncing with its hub while it runs
    And the agent is connected to its hub
    When the agent's hub starts refusing its build
    And 14 minutes go by on the agent's clock
    Then the agent's rules were sent, in order, "hub.refused"
    When 1 more minute goes by on the agent's clock
    Then the agent's rules were sent, in order, "hub.refused, hub.unreachable"

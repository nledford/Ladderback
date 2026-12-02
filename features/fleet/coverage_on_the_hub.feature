Feature: The hub tells whether each machine is backed up
  The hub decides on its own clock whether each approved machine needs
  attention, by the rule every machine runs too, and tells its dashboard
  why, the machine's last good backup and when the answer can next change,
  at which the page reads it again (decision 198). A machine approved but
  not yet reporting its plans is given 15 minutes from its approval. A
  machine before decision 198 tells no plan's overdue instant, only its
  next run, and keeps decision 175's rule: a plan more than 5 minutes past
  its next run while nothing of the machine's runs.

  Background:
    Given an agent paired with a hub
    And a person approved the agent on the hub

  Scenario: The hub says why a machine needs attention, and its last good backup
    Given the agent has the plans "photos" and "documents"
    And the plan "photos" runs every hour, first scheduled 3 hours ago
    When the agent's sync with its hub runs
    Then the hub says the agent needs attention because the plan "photos" has no backup yet
    And the hub says the agent's last good backup is none yet, for the plan "photos" alone

  Scenario: The hub reads a covered machine again when its plan becomes overdue
    Given the agent has the plans "photos" and "documents"
    And the plan "photos" runs every hour, first scheduled 3 hours ago
    And the plan "photos" last backed up successfully and runs next in an hour
    When the agent's sync with its hub runs
    Then the hub says the agent needs no attention
    And the hub says the agent's last good backup is a minute ago, for the plan "photos" alone
    And the hub reads the answer again when the plan "photos" becomes overdue
    When the hub's clock reaches when the plan "photos" becomes overdue
    Then the hub says the agent needs attention because the plan "photos" is overdue since its last good backup

  Scenario: A machine before decision 198 keeps decision 175's rule for a plan past its next run
    Given the agent's release before decision 198 told the hub its plan "photos", next run in 10 minutes
    When 14 minutes pass on the hub's clock
    Then the hub says the agent needs no attention
    When 1 minute passes on the hub's clock
    Then the hub says the agent needs attention because the plan "photos" is more than 5 minutes past its next run

  Scenario: A machine approved but not yet reporting its plans is given 15 minutes
    When 14 minutes pass on the hub's clock
    Then the hub says the agent needs no attention
    And the hub reads the answer again 15 minutes after the agent's approval
    When 1 minute passes on the hub's clock
    Then the hub says the agent needs attention because it hasn't reported its plans since it was approved

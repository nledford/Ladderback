Feature: A machine's repository conditions reach its hub
  A repository that needs attention for what it holds, as an incomplete
  index or packs missing from its storage, is its own answer beside
  whether the machine is covered (decision 231). An approved machine
  relays its repositories' conditions to its hub with its plans, each by
  the repository's alias, its ID once the entry records one, and whether a
  check on the machine ends it: its first 4, in its status summary's
  order, and how many it has in all. The hub counts the machine as needing
  attention while that count is above 0, so a condition the report left
  out still counts. A machine before this release relays none, and the
  hub reads the rest of its report as before; a hub before this release
  reads past them (#2235). What the hub's dashboard shows of them, on each
  machine's card and in the sentence above the cards, is in
  features/ui/hub_dashboard.feature (#2236).

  Background:
    Given an agent paired with a hub
    And a person approved the agent on the hub
    And the agent has the plans "photos" and "documents"

  Scenario: The hub shows a machine's repository missing packs and counts the machine as needing attention
    Given a prune of the agent's repository "nas" was refused as a pack it needs is gone from storage
    When the agent's sync with its hub runs
    Then the hub shows the agent's repository "nas" needing attention as packs are missing, ended by a check on the agent
    And the hub counts the agent as needing attention for its repositories

  Scenario: A condition that ends on the machine leaves the hub at its next report
    Given a prune of the agent's repository "nas" was refused as a pack it needs is gone from storage
    And the agent's sync with its hub ran
    When a check of "nas" on the agent finds every pack
    And the agent's sync with its hub runs
    Then the hub shows no repository condition of the agent
    And the hub doesn't count the agent as needing attention for its repositories

  # #2446 (decision 255, point 13): relayed as every condition is.
  Scenario: The hub shows that restic is writing to a machine's repository until its scheduled prune finds restic quiet
    Given the agent maintains its repository "nas", pruned on a schedule
    And the agent's scheduled prune of "nas" found restic writing to it
    When the agent's sync with its hub runs
    Then the hub shows the agent's repository "nas" needing attention as restic is writing to it
    And the hub counts the agent as needing attention for its repositories
    When the agent's scheduled prune of "nas" finds restic quiet
    And the agent's sync with its hub runs
    Then the hub shows no repository condition of the agent
    And the hub doesn't count the agent as needing attention for its repositories

  Scenario: A machine with more conditions than a report names relays its first 4 and counts them all
    Given the agent's repositories "cellar", "nas" and "usb" each have an incomplete index and packs missing
    When the agent's sync with its hub runs
    Then the hub shows 4 of the agent's repository conditions, the first by alias, and 2 more
    And the hub counts the agent as needing attention for its repositories

  Scenario: A report that names none of the conditions it counts still keeps the machine needing attention
    Given the agent's report told the hub 2 repository conditions and named none
    Then the hub shows no repository condition of the agent
    And the hub counts the agent as needing attention for its repositories

  Scenario: A machine before this release relays no conditions, and the hub reads the rest of its report
    Given the plan "photos" runs every hour, first scheduled 3 hours ago
    And a prune of the agent's repository "nas" was refused as a pack it needs is gone from storage
    When the agent's release before this one sends its snapshot of its plans
    Then the hub shows no repository condition of the agent
    And the hub doesn't count the agent as needing attention for its repositories
    And the hub says the agent needs attention because the plan "photos" has no backup yet

  Scenario: A hub before this release reads a machine's plans past its repository conditions
    Given a prune of the agent's repository "nas" was refused as a pack it needs is gone from storage
    When the agent's sync with its hub runs
    Then a hub before this release reads the agent's plans "photos" and "documents" past its repository conditions

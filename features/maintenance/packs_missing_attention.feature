@maintenance
Feature: A repository missing packs needs attention until a check finds them all
  A check counts the packs the index lists that are gone from the
  repository's storage, or that it holds at another size than the index
  says, and a prune that needs one is refused. From either, the status
  summary says the repository needs attention, beside whether the machine
  is covered, and nothing dismisses it: only a check that began after it
  and ran to its end counting no pack missing ends it (§16, decisions
  223 and 231).

  # The status summary, as an AI agent and the dashboard read it, over the
  # operation log; the repository "nas" is maintained here unless a
  # scenario says otherwise. Which packs count is the engine's: the
  # cold half's, unless the listing a prune keeps marks them for deletion.
  Background:
    Given the plans "home" on "nas" and "work" on "office", each run every hour
    And the repository "nas" is maintained here, checked and pruned on its schedules
    And the plan "home" last backed up successfully 20 minutes ago
    And the plan "work" last backed up successfully 50 minutes ago

  # I11 (decisions 223 and 231): damage is never shown as healthy; the
  # repository needs attention until a check finds every pack.
  Scenario: A check that counted packs missing makes the repository need attention until a check here finds them all
    Given a check of the repository "nas" counted 2 packs missing 3 hours ago
    When an AI agent reads the status summary
    Then the summary says the repository "nas" needs attention because packs are missing, until a check here finds them all
    Given a check of the repository "nas" began 2 hours ago and found every pack
    When an AI agent reads the status summary
    Then the summary says no pack of "nas" is missing
    And the summary says this machine needs no attention

  # I11: a prune refused for a pack gone from storage noticed it as a
  # check does.
  Scenario: A prune refused for a pack gone from storage makes the repository need attention
    Given a prune of the repository "nas" failed with "prune-refused-pack-missing" 3 hours ago
    When an AI agent reads the status summary
    Then the summary says the repository "nas" needs attention because packs are missing, until a check here finds them all

  # I11: a check that read the repository before the loss was noticed
  # can't say the packs are back.
  Scenario: A check that began before the loss was noticed doesn't end the attention
    Given a check of the repository "nas" began 4 hours ago and found every pack
    And a check of the repository "nas" counted 2 packs missing 3 hours ago
    When an AI agent reads the status summary
    Then the summary says the repository "nas" needs attention because packs are missing, until a check here finds them all

  # I11: only a check that ran to its end and counted no pack missing
  # ends the attention; a check recorded before packs were counted
  # says nothing of them.
  Scenario Outline: A check that <did> doesn't end the attention
    Given a check of the repository "nas" counted 2 packs missing 3 hours ago
    And a check of the repository "nas" began 2 hours ago and <did>
    When an AI agent reads the status summary
    Then the summary says the repository "nas" needs attention because packs are missing, until a check here finds them all

    Examples:
      | did                                    |
      | counted 1 pack missing                 |
      | failed                                 |
      | was canceled                           |
      | was recorded before packs were counted |

  # The packs are listed before the walk through the snapshots' trees,
  # so a walk that stopped still counted every one of them.
  Scenario: A check whose walk through the trees stopped still ends the attention when it found every pack
    Given a check of the repository "nas" counted 2 packs missing 3 hours ago
    And a check of the repository "nas" began 2 hours ago and found every pack but stopped walking the trees
    When an AI agent reads the status summary
    Then the summary says no pack of "nas" is missing

  # Decision 231: each condition is its own entry, neither ranked over the
  # other, and a check that ends one doesn't end the other.
  Scenario: An incomplete index and missing packs are both said, and each ends on its own
    Given a backup of the plan "home" warned "repository-index-incomplete" 3 hours ago
    And a check of the repository "nas" counted 2 packs missing 3 hours ago
    When an AI agent reads the status summary
    Then the summary says the repository "nas" needs attention because its index is incomplete and because packs are missing
    Given a check of the repository "nas" began 2 hours ago and walked every tree and found nothing no index file lists but counted 2 packs missing
    When an AI agent reads the status summary
    Then the summary says the repository "nas" needs attention because packs are missing, until a check here finds them all

  # I11, decision 231: a machine that only backs up to the repository
  # can't check it; only a check here, once its maintenance is local here,
  # ends the condition.
  Scenario: A repository this machine doesn't maintain says a check here ends it once it maintains it
    Given the repository "nas" is maintained by the hub
    And a check of the repository "nas" counted 2 packs missing 3 hours ago
    When an AI agent reads the status summary
    Then the summary says the repository "nas" needs attention because packs are missing, until this machine maintains it and a check here finds them all

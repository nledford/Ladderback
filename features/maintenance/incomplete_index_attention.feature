@e2e @maintenance
Feature: A repository whose index is incomplete needs attention until a check finds it whole
  An operation that meets data a snapshot uses that no index file lists
  notices that the repository's index is incomplete. From then on the
  status summary says the repository needs attention, beside whether the
  machine is covered, and nothing dismisses it: only a check that began
  after it, ran to its end, walked every snapshot's tree and found nothing
  no index file lists ends it (§16, decisions 223 and 231).

  Background:
    Given Ladderback is serving on loopback with the plan "home"

  # I11 (decision 223): damage is never shown as healthy, and the attention
  # ends only once a check finds the repository whole.
  Scenario: A check that finds a repaired repository whole ends the attention a refused prune raised
    Given a repository whose index lost a folder's tree and a file's data that its newest snapshot uses
    When the owner prunes the repository and the prune ends
    Then the prune fails with the code "prune-refused-repository-damaged"
    And the status summary says the repository needs attention because its index is incomplete
    When the repository's index is repaired
    And the owner checks the repository and the check ends
    Then the status summary says the repository's index is whole

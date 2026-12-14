@e2e @maintenance
Feature: A check tells data no index lists from data waiting for the next prune
  A snapshot's data is found through the repository's index. When no index
  file lists data a snapshot uses, the index is incomplete, and the snapshot
  may not restore whole. When the index lists it only in a pack a prune
  marked, because a backup ran while that prune did, nothing is lost: a
  later prune brings it back. rustic reports both alike, so the check reads
  the index files first to tell them apart, and says each kind once, before
  its other findings, counting each piece of data once (§16, decision 51).

  Background:
    Given Ladderback is serving on loopback with the plan "home"

  Scenario: A check names data a snapshot uses that no index file lists
    Given a repository whose index lost a folder's tree and a file's data that its newest snapshot uses
    When the owner checks the repository and the check ends
    Then the check's first warning is "repository-index-incomplete", counting 2
    And the check names no "repository-data-awaiting-recovery"
    And no warning of the check names another program or a repair command

  Scenario: A check of a repository whose oldest snapshot lost its root tree says it couldn't walk every tree
    Given a repository whose index lost the root tree of its oldest snapshot
    When the owner checks the repository and the check ends
    Then the check's first warning is "repository-index-incomplete", counting 1
    And an error of the check says it stopped walking the snapshots' trees

  Scenario: A snapshot whose pack waits to be brought back is not damage
    Given a backup that read the index before a prune marked a pack, and saved its snapshot after
    When the owner checks the repository and the check ends
    Then the check's first warning is "repository-data-awaiting-recovery", counting 1
    And the check names no "repository-index-incomplete"

  Scenario: A prune while a backup is still writing leaves that backup's data, so its snapshot waits for nothing
    Given a backup still writing when a prune ran, which saved its snapshot after
    When the owner checks the repository and the check ends
    Then the check succeeded, finding nothing
    And the check names no "repository-data-awaiting-recovery"
    And the check names no "repository-index-incomplete"

@e2e @maintenance
Feature: A prune on a damaged repository is refused and deletes nothing
  A prune works out what it would mark and delete from what the snapshots
  use. When a snapshot uses data that no index file of the repository
  lists, the repository is damaged, and a prune over it could lose more:
  the prune, and its preview, are refused before anything is written, with
  their own code, and the next steps are a check and the repair guide
  (§16, decision 223).

  Background:
    Given Ladderback is serving on loopback with the plan "home"

  # I11 (decision 223): a prune over data no index file lists refuses, and
  # I2: it marks, rewrites and deletes nothing, not even a stale temporary
  # file, which it removes only once its plan is worked out (#2345).
  Scenario: A prune on a repository whose index lost a tree fails with its own code and deletes nothing
    Given a repository whose index lost a folder's tree and a file's data that its newest snapshot uses
    And the repository's index folder holds a temporary file written two days ago
    And the names of the files in the repository's index and data folders are noted
    When the owner prunes the repository and the prune ends
    Then the prune fails with the code "prune-refused-repository-damaged"
    And the repository's index and data files are as they were noted

  # I11: the preview works the plan out as the prune does, and is refused
  # the same way, as a request no retry fixes; a preview only reads, so it
  # leaves a stale temporary file too.
  Scenario: The prune's preview is refused the same way
    Given a repository whose index lost a folder's tree and a file's data that its newest snapshot uses
    And the repository's index folder holds a temporary file written two days ago
    And the names of the files in the repository's index and data folders are noted
    When the owner previews pruning
    Then the preview is refused with status 422 and the code "prune-refused-repository-damaged"
    And the repository's index and data files are as they were noted

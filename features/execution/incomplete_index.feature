Feature: An incomplete index
  A repository's index lists where each piece of a snapshot's data is. When
  it no longer lists data a snapshot uses, an operation that meets it says
  so, and never ends as if all were well.

  # I11 (decision 223): damage is never shown as healthy. rustic reads the
  # files again, so the new snapshot is whole; the backup warns all the same.
  @e2e
  Scenario: A backup whose parent's data is missing from the index ends with a warning, not green
    Given a new repository
    And a plan "home" backing up a folder with 3 files
    And the plan's last snapshot uses the data of 3 files that the repository's index no longer lists
    When the agent backs up the plan
    Then the operation ends as succeeded with warnings
    And the operation lists 1 warning
    And the operation's last warning is "parent-data-reread", counting 3 files read again

  # I11 (decision 223): a parent tree no index file lists, nor any pack a
  # prune marked, is damage the backup met. It reads the folder as new, so
  # the new snapshot is whole; the backup warns all the same.
  @e2e
  Scenario: A backup whose parent tree no index file lists warns that the index is incomplete
    Given a new repository
    And a plan "home" backing up a folder with 3 files
    And the plan's last snapshot's root tree is one the repository's index no longer lists
    When the agent backs up the plan
    Then the operation ends as succeeded with warnings
    And the operation lists 1 warning
    And the operation's last warning is "repository-index-incomplete", counting 1 tree no index file lists

  # I11: only rustic's missing-index words count. A tree the server
  # couldn't send is no index finding, whatever else the backup says.
  @e2e
  Scenario: A parent tree that couldn't be fetched from the server is no index finding
    Given a new repository
    And a plan "home" backing up a folder with 3 files
    And the plan's last snapshot's packs are gone from the repository's storage
    When the agent backs up the plan
    Then the operation ends as succeeded
    And the operation names no "repository-index-incomplete" warning

  # I11 (decision 223): a restore that meets data no index file lists, nor
  # any pack a prune marked, fails with the index's own code, never as if
  # the repository were whole.
  @e2e
  Scenario: A restore of a file whose data no index file lists fails with the index code
    Given a repository with a snapshot of a source folder
    And the snapshot's file "source/docs/notes.md" holds data the repository's index no longer lists
    When the agent restores "source/docs/notes.md" of the snapshot into a new folder
    Then the restore fails with the code "repository-index-incomplete"

  # I11: the same for a tree, which rustic names in other words.
  @e2e
  Scenario: A restore of a snapshot whose tree no index file lists fails with the index code
    Given a repository with a snapshot of a source folder
    And the snapshot's root tree is one the repository's index no longer lists
    When the agent restores "source/docs" of the snapshot into a new folder
    Then the restore fails with the code "repository-index-incomplete"

  # I11, decision 223: data a backup saved again while a prune marked its
  # pack is no damage; the next prune but one brings it back.
  @e2e
  Scenario: A restore of a snapshot whose pack waits to be brought back says when it can be restored
    Given a repository with a snapshot of a source folder
    And the snapshot's packs are ones a prune marked for deletion while the snapshot was saved
    When the agent restores "source/docs" of the snapshot into a new folder
    Then the restore fails with the code "repository-data-awaiting-recovery"

  # I11: a download meets the data as a restore does.
  @e2e
  Scenario: A download of a file whose data no index file lists fails with the index code
    Given a repository with a snapshot of a source folder
    And the snapshot's file "source/docs/notes.md" holds data the repository's index no longer lists
    When the agent downloads "source/docs/notes.md" of the snapshot
    Then the download fails with the code "repository-index-incomplete"

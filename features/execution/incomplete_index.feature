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

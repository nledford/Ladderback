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

  # The status summary, as an AI agent and the dashboard read it, over the
  # operation log; the repository "nas" is maintained here unless a
  # scenario says otherwise. Damage is the data no index file lists: data a
  # prune marked, which a later prune brings back, is not (decision 223).
  # A repository's condition is its own answer beside the machine's
  # coverage, never ranked with it (decision 231).
  Rule: A repository whose index is incomplete needs attention until a check finds it whole

    Background:
      Given the plans "home" on "nas" and "work" on "office", each run every hour
      And the repository "nas" is maintained here, checked and pruned on its schedules
      And the plan "home" last backed up successfully 20 minutes ago
      And the plan "work" last backed up successfully 50 minutes ago

    # I11 (decisions 223 and 231): damage is never shown as healthy; the
    # repository needs attention until a check finds it whole.
    Scenario: A repository whose index lists nowhere data a snapshot uses needs attention until a check finds it whole
      Given a backup of the plan "home" warned "repository-index-incomplete" 3 hours ago
      When an AI agent reads the status summary
      Then the summary says the repository "nas" needs attention because its index is incomplete, until a check here finds it whole
      Given a check of the repository "nas" began 2 hours ago and walked every tree and found nothing no index file lists
      When an AI agent reads the status summary
      Then the summary says the index of "nas" is whole
      And the summary says this machine needs no attention

    # I11 (decision 223): a check that read the repository before the
    # damage was noticed can't say the damage is gone.
    Scenario: A check that began before the damage was noticed doesn't end the attention
      Given a check of the repository "nas" began 4 hours ago and walked every tree and found nothing no index file lists
      And a backup of the plan "home" warned "repository-index-incomplete" 3 hours ago
      When an AI agent reads the status summary
      Then the summary says the repository "nas" needs attention because its index is incomplete, until a check here finds it whole

    # I11 (decision 223): only a check that ran to its end, walked every
    # tree and found nothing no index file lists ends the attention. A walk
    # that stopped may have left the damage out.
    Scenario Outline: A check that <did> doesn't end the attention
      Given a backup of the plan "home" warned "repository-index-incomplete" 3 hours ago
      And a check of the repository "nas" began 2 hours ago and <did>
      When an AI agent reads the status summary
      Then the summary says the repository "nas" needs attention because its index is incomplete, until a check here finds it whole

      Examples:
        | did                                    |
        | found 2 things no index file lists     |
        | stopped walking the trees              |
        | failed                                 |
        | was canceled                           |

    # I11 (decision 223): a restore, a download or a prune that met data no
    # index file lists noticed the damage as a backup does.
    Scenario Outline: A <kind> that met an incomplete index makes the repository need attention
      Given a <kind> of the repository "nas" failed with "<code>" 3 hours ago
      When an AI agent reads the status summary
      Then the summary says the repository "nas" needs attention because its index is incomplete, until a check here finds it whole

      Examples:
        | kind     | code                             |
        | restore  | repository-index-incomplete      |
        | download | repository-index-incomplete      |
        | prune    | prune-refused-repository-damaged |

    # I11: the attention is the repository's, by the ID its entry recorded:
    # what another repository the alias named met is not this one's.
    Scenario: Damage noticed in another repository under the same alias doesn't count
      Given a backup of the plan "home" into another repository under its alias warned "repository-index-incomplete" 3 hours ago
      When an AI agent reads the status summary
      Then the summary says the index of "nas" is whole
      And the summary says this machine needs no attention

    # I11: an entry that records no repository ID, as one whose file
    # Ladderback can't write, finds what a backup noticed by the alias the
    # backup logged.
    Scenario: A backup's notice counts for an entry that records no repository ID
      Given the entry of the repository "nas" records no repository ID
      And a backup of the plan "home" warned "repository-index-incomplete" 3 hours ago
      When an AI agent reads the status summary
      Then the summary says the repository "nas" needs attention because its index is incomplete, until a check here finds it whole

    # Decision 223: data only packs a prune marked hold is no damage; a
    # later prune brings it back.
    Scenario: Data awaiting recovery doesn't make the repository need attention
      Given a backup of the plan "home" warned "repository-data-awaiting-recovery" 3 hours ago
      And a restore of the repository "nas" failed with "repository-data-awaiting-recovery" 2 hours ago
      When an AI agent reads the status summary
      Then the summary says the index of "nas" is whole
      And the summary says this machine needs no attention

    # Decision 231: the repository's condition and the machine's coverage
    # are two answers; neither hides the other, and nothing dismisses the
    # condition.
    Scenario: A failed plan and an incomplete index are both said
      Given the plan "work" last failed 10 minutes ago
      And a backup of the plan "home" warned "repository-index-incomplete" 3 hours ago
      When an AI agent reads the status summary
      Then the summary says this machine needs attention because the plan "work" last failed
      And the summary says the repository "nas" needs attention because its index is incomplete, until a check here finds it whole

    # I11, decision 231: a machine that only backs up to the repository
    # can't check it; only a clean check here, once its maintenance is
    # local here, ends the condition, and a backup that fails later is
    # still said.
    Scenario: A machine that only backs up to a damaged repository still tells of a later failed backup
      Given the repository "nas" is maintained by the hub
      And a backup of the plan "home" warned "repository-index-incomplete" 3 hours ago
      And the plan "home" last failed 10 minutes ago
      When an AI agent reads the status summary
      Then the summary says this machine needs attention because the plan "home" last failed
      And the summary says the repository "nas" needs attention because its index is incomplete, until this machine maintains it and a check here finds it whole

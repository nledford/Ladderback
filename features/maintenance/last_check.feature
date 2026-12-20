Feature: A repository's last check, when its maintenance is next due, and the attention its skipped scheduled runs need
  A check that ran to its end proves what it read: the structure only, all
  of the data, or a share of it. A share is the share asked for, which a
  small repository may not fill (decision 184, known limits), so it is told
  as asked. The last such check of each repository maintained here is read
  from the operation log, with when it finished and what it found, and the
  status summary and the Snapshots page show it. A repository whose
  scheduled prunes, or scheduled checks, were skipped three times with no
  run of that kind between them needs attention, with why the last of them
  was skipped (decision 184, points 6 and 7; #974). Only a kind this machine
  still runs on a schedule can need it, and only for skips since it was
  last scheduled here. The summary also says when the repository's
  scheduled check and prune are next due, as the scheduler planned them,
  the check first; a run kept for a schedule since removed is due at no
  time.

  Background:
    Given the repository "nas" is maintained here, checked and pruned on its schedules

  Scenario Outline: The last check says when it finished, what it read and what it found
    Given a check of the repository "nas" that read "<read>" found <errors> errors and <warnings> warnings 3 hours ago
    When an AI agent reads the status summary
    Then the last check of the repository "nas" finished 3 hours ago, read "<read>", and found <errors> errors and <warnings> warnings

    Examples:
      | read      | errors | warnings |
      | structure | 0      | 0        |
      | all       | 0      | 2        |
      | 5%        | 1      | 0        |

  Scenario: A check that didn't run to its end isn't the last check
    Given a check of the repository "nas" that read "structure" found 0 errors and 0 warnings 2 days ago
    And a check of the repository "nas" failed 1 hour ago
    When an AI agent reads the status summary
    Then the last check of the repository "nas" finished 2 days ago, read "structure", and found 0 errors and 0 warnings

  Scenario: The last check is found however far back the repository's checks hold it
    Given a check of the repository "nas" that read "all" found 0 errors and 0 warnings 30 days ago
    And 250 checks of the repository "nas" failed since
    When an AI agent reads the status summary
    Then the last check of the repository "nas" finished 30 days ago, read "all", and found 0 errors and 0 warnings

  Scenario: The summary says when the check and the prune are next due, the check first
    Given the next scheduled prune of the repository "nas" is planned in 4 days
    And the next scheduled check of the repository "nas" is planned in 3 days
    When an AI agent reads the status summary
    Then the repository "nas" is next checked in 3 days, then pruned in 4 days

  Scenario: A run planned for a schedule since removed isn't due
    Given the next scheduled check of the repository "nas" is planned in 3 days
    And the next scheduled prune of the repository "nas" is planned in 4 days
    And the repository "nas" is no longer pruned on a schedule
    When an AI agent reads the status summary
    Then the repository "nas" is next checked in 3 days, with no prune due

  Scenario: A repository never checked here has no last check
    When an AI agent reads the status summary
    Then the repository "nas" has no last check
    And the repository "nas" needs no attention

  Scenario: A repository maintained elsewhere isn't among those maintained here
    Given the repository "office" is maintained by the hub
    When an AI agent reads the status summary
    Then the summary shows the repository "nas" as maintained here
    And the summary doesn't show the repository "office" as maintained here

  Scenario: Three scheduled prunes skipped in a row make the repository need attention, for why the last was skipped
    Given the scheduled prune of the repository "nas" was skipped 3 days ago because "held-by-backups"
    And the scheduled prune of the repository "nas" was skipped 2 days ago because "held-by-backups"
    And the scheduled prune of the repository "nas" was skipped 1 day ago because "run-going"
    When an AI agent reads the status summary
    Then the repository "nas" needs attention, its scheduled prunes skipped in a row, the last 1 day ago because "run-going"
    And the repository "nas" needs no attention for its scheduled checks

  Scenario: Two skips in a row need no attention
    Given the scheduled check of the repository "nas" was skipped 2 days ago because "on-battery"
    And the scheduled check of the repository "nas" was skipped 1 day ago because "on-battery"
    When an AI agent reads the status summary
    Then the repository "nas" needs no attention

  Scenario: More than three skips in a row need attention too
    Given the scheduled check of the repository "nas" was skipped 4 days ago because "on-battery"
    And the scheduled check of the repository "nas" was skipped 3 days ago because "on-battery"
    And the scheduled check of the repository "nas" was skipped 2 days ago because "on-battery"
    And the scheduled check of the repository "nas" was skipped 1 day ago because "held-by-backups"
    When an AI agent reads the status summary
    Then the repository "nas" needs attention, its scheduled checks skipped in a row, the last 1 day ago because "held-by-backups"

  Scenario: A prune between the skips starts the count again, whoever started it
    Given a person pruned the repository "nas" 5 days ago
    And the scheduled prune of the repository "nas" was skipped 4 days ago because "held-by-backups"
    And the scheduled prune of the repository "nas" was skipped 3 days ago because "held-by-backups"
    And a person pruned the repository "nas" 2 days ago
    And the scheduled prune of the repository "nas" was skipped 1 day ago because "held-by-backups"
    When an AI agent reads the status summary
    Then the repository "nas" needs no attention

  Scenario: A check between the skips starts the count of the checks again
    Given the scheduled check of the repository "nas" was skipped 4 days ago because "held-by-backups"
    And the scheduled check of the repository "nas" was skipped 3 days ago because "held-by-backups"
    And a check of the repository "nas" failed 2 days ago
    And the scheduled check of the repository "nas" was skipped 1 day ago because "held-by-backups"
    When an AI agent reads the status summary
    Then the repository "nas" needs no attention

  # #2447: a scheduled prune refused before it ran, as one is while restic
  # writes to the repository, deleted nothing: from the oldest skip kept on,
  # it counts toward the skips in a row and never starts the count again.
  Scenario: Scheduled prunes refused before they ran count toward the skips in a row
    Given a person pruned the repository "nas" 10 days ago
    And the scheduled prune of the repository "nas" was skipped 4 days ago because "held-by-backups"
    And the scheduled prune of the repository "nas" was refused 3 days ago because restic was writing to it
    And the scheduled prune of the repository "nas" was refused 2 days ago because restic was writing to it
    When an AI agent reads the status summary
    Then the repository "nas" needs attention, its scheduled prunes skipped in a row, the last 4 days ago because "held-by-backups"

  Scenario: Refusals before the oldest skip kept don't count, so a schedule added back starts with none
    Given a person pruned the repository "nas" 60 days ago
    And the scheduled prune of the repository "nas" was refused 50 days ago because restic was writing to it
    And the scheduled prune of the repository "nas" was refused 45 days ago because restic was writing to it
    And the repository "nas" is no longer pruned on a schedule
    And the daemon forgets the planned prune of the repository "nas"
    And the repository "nas" is pruned on its schedule again
    And the scheduled prune of the repository "nas" was skipped 1 day ago because "held-by-backups"
    When an AI agent reads the status summary
    Then the repository "nas" needs no attention

  Scenario: A person's prune refused before it ran doesn't count toward the skips in a row
    Given the scheduled prune of the repository "nas" was skipped 3 days ago because "held-by-backups"
    And the scheduled prune of the repository "nas" was skipped 2 days ago because "held-by-backups"
    And a person's prune of the repository "nas" was refused 1 day ago because restic was writing to it
    When an AI agent reads the status summary
    Then the repository "nas" needs no attention

  Scenario: A prune that started and then failed starts the count again
    Given the scheduled prune of the repository "nas" was skipped 4 days ago because "held-by-backups"
    And the scheduled prune of the repository "nas" was skipped 3 days ago because "held-by-backups"
    And a prune of the repository "nas" failed 2 days ago
    And the scheduled prune of the repository "nas" was skipped 1 day ago because "held-by-backups"
    When an AI agent reads the status summary
    Then the repository "nas" needs no attention

  Scenario: A prune refused before it ran between the skips doesn't start the count again
    Given the scheduled prune of the repository "nas" was skipped 4 days ago because "held-by-backups"
    And the scheduled prune of the repository "nas" was skipped 3 days ago because "held-by-backups"
    And the scheduled prune of the repository "nas" was refused 2 days ago because restic was writing to it
    And the scheduled prune of the repository "nas" was skipped 1 day ago because "run-going"
    When an AI agent reads the status summary
    Then the repository "nas" needs attention, its scheduled prunes skipped in a row, the last 1 day ago because "run-going"

  Scenario: A check doesn't start the count of the prunes again
    Given the scheduled prune of the repository "nas" was skipped 4 days ago because "held-by-backups"
    And the scheduled prune of the repository "nas" was skipped 3 days ago because "held-by-backups"
    And a check of the repository "nas" that read "structure" found 0 errors and 0 warnings 2 days ago
    And the scheduled prune of the repository "nas" was skipped 1 day ago because "held-by-backups"
    When an AI agent reads the status summary
    Then the repository "nas" needs attention, its scheduled prunes skipped in a row, the last 1 day ago because "held-by-backups"

  Scenario: Skips of a schedule since removed need no attention
    Given the scheduled check of the repository "nas" was skipped 3 days ago because "held-by-backups"
    And the scheduled check of the repository "nas" was skipped 2 days ago because "held-by-backups"
    And the scheduled check of the repository "nas" was skipped 1 day ago because "held-by-backups"
    And the repository "nas" is no longer checked on a schedule
    When an AI agent reads the status summary
    Then the repository "nas" needs no attention

  Scenario: Skips from before a schedule was removed need no attention once it is back
    Given the scheduled prune of the repository "nas" was skipped 90 days ago because "held-by-backups"
    And the scheduled prune of the repository "nas" was skipped 83 days ago because "held-by-backups"
    And the scheduled prune of the repository "nas" was skipped 76 days ago because "held-by-backups"
    And the repository "nas" is no longer pruned on a schedule
    And the daemon forgets the planned prune of the repository "nas"
    And the repository "nas" is pruned on its schedule again
    When an AI agent reads the status summary
    Then the repository "nas" needs no attention

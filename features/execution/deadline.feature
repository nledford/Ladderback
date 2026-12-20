Feature: Backup deadline
  A backup must write its snapshot before a prune elsewhere can delete data
  that the index it read still points to (invariant I3). A backup still
  running at its deadline stops without writing a snapshot and fails. What
  it had already saved stays in the repository's index, as a canceled
  backup's does, so the next backup reuses it. A snapshot already being
  written at the deadline is finished, so that a repository with a hot and
  a cold half never has it in one half alone; the backup fails all the same.

  Scenario: An operation still running at its deadline fails
    Given the engine will complete the operation in 10 steps of 1 minute each
    And the operation has 3 minutes before its deadline
    When the agent runs the operation
    Then the operation ends as failed because its deadline passed
    And the operation took 3 minutes
    And the history shows the operation as it ended

  Scenario: An operation that finishes in time succeeds
    Given the engine will complete the operation in 2 steps of 1 minute each
    And the operation has 3 minutes before its deadline
    When the agent runs the operation
    Then the operation ends as succeeded
    And the history shows the operation as it ended

  @e2e
  Scenario: A worker with no time left stops before backing up anything
    Given a new repository
    And a plan "home" backing up a folder with 3 files
    And backups have no time left before a prune
    When the agent backs up the plan
    Then the operation ends as failed because its deadline passed
    And the repository has no snapshots
    And the history shows the operation as it ended

  # The 128 GiB file keeps the backup from ending before its deadline passes,
  # however soon it has saved the new data; the next backup goes without it.
  @e2e
  Scenario: A backup stopped at its deadline keeps the data it saved for the next backup
    Given a new repository that saves data in packs of 1 MiB
    And a plan "home" backing up a folder with 128 MiB of new data
    And the folder also holds a 128 GiB file
    When the agent backs up the plan and its deadline passes once the repository holds 2 packs
    Then the operation ends as failed because its deadline passed
    And the repository has no snapshots
    And a check of the repository finds nothing to warn about
    And the history shows the operation as it ended
    When the 128 GiB file is removed from the folder
    And the agent backs up the plan
    Then the backup adds less data than the folder holds

  # A backup's deadline is its keep-delete less the margin: 1 hour, as no
  # prune's length is recorded yet (#1779). It is judged as the backup takes
  # its turn. A repository this machine maintains, and nothing else may
  # prune, gives the keep-delete it prunes with: its schedule's or the 6
  # days a prune a person starts keeps, whichever is shorter. Anything else
  # gives rustic's 23 hours, which can only make the deadline earlier
  # (#2185, decision 257).
  Rule: A backup's deadline follows who prunes its repository

    Scenario: A 30-hour backup to a repository maintained here, with a 6-day keep-delete, succeeds
      Given the repository "nas" is maintained here, pruned on its schedule keeping what it marks for "6d"
      When this machine backs up to the repository "nas" for 30 hours
      Then the operation ends as succeeded

    Scenario: A backup to a repository maintained here stops at its scheduled keep-delete less the margin
      Given the repository "nas" is maintained here, pruned on its schedule keeping what it marks for "36h"
      When this machine backs up to the repository "nas" for 40 hours
      Then the operation ends as failed because its deadline passed
      And the operation took 35 hours

    Scenario: A backup to a repository the hub maintains stops at rustic's 23 hours less the margin
      Given the repository "nas" is maintained by the hub, its entry's prune keeping what it marks for "6d"
      When this machine backs up to the repository "nas" for 30 hours
      Then the operation ends as failed because its deadline passed
      And the operation took 22 hours

    Scenario: A backup whose repository moved to the hub while it waited for its turn stops at rustic's 23 hours less the margin
      Given the repository "nas" is maintained here, pruned on its schedule keeping what it marks for "6d"
      And a backup to the repository "nas" for 30 hours waits for its turn
      When the repository "nas" is now maintained by the hub
      And the backup takes its turn
      Then the operation ends as failed because its deadline passed
      And the operation took 22 hours

    Scenario: A backup whose repository's name was given to another repository while it waited stops at rustic's 23 hours less the margin
      Given the repository "nas" is maintained here, pruned on its schedule keeping what it marks for "6d"
      And a backup to the repository "nas" for 30 hours waits for its turn
      When the repository "nas" now names another repository, maintained here
      And the backup takes its turn
      Then the operation ends as failed because its deadline passed
      And the operation took 22 hours

    Scenario: A backup to a repository whose listing showed another machine's snapshots stops at rustic's 23 hours less the margin
      Given the repository "nas" is maintained here, pruned on its schedule keeping what it marks for "6d"
      And a listing of the repository "nas" showed another machine's snapshot from 1 day ago
      When this machine backs up to the repository "nas" for 30 hours
      Then the operation ends as failed because its deadline passed
      And the operation took 22 hours

    Scenario: A backup to a repository whose lease the hub gave this machine takes the keep-delete it prunes with
      Given the repository "nas" is maintained here, pruned on its schedule keeping what it marks for "6d"
      And this machine is paired with a hub and holds the lease on the repository "nas"
      When this machine backs up to the repository "nas" for 30 hours
      Then the operation ends as succeeded

    Scenario: A backup to a repository whose lease this machine doesn't hold stops at rustic's 23 hours less the margin
      Given the repository "nas" is maintained here, pruned on its schedule keeping what it marks for "6d"
      And this machine is paired with a hub and holds no lease on the repository "nas"
      When this machine backs up to the repository "nas" for 30 hours
      Then the operation ends as failed because its deadline passed
      And the operation took 22 hours

    # Once the lease ends, the hub may grant the repository to a machine
    # that prunes it with rustic's keep-delete.
    Scenario: A backup whose lease ends while it runs stops rustic's 23 hours less the margin after the lease's end
      Given the repository "nas" is maintained here, pruned on its schedule keeping what it marks for "6d"
      And this machine is paired with a hub and holds the lease on the repository "nas", ending in 30 hours
      When this machine backs up to the repository "nas" for 60 hours
      Then the operation ends as failed because its deadline passed
      And the operation took 52 hours
      And the backup's worker was told to stop no later than 52 hours after its turn

    # The operation's time counts from its index read, 10 hours after its
    # turn: 52 hours after the turn is 42 after the read.
    Scenario: A backup that reads the index hours after its turn still stops rustic's 23 hours less the margin after its lease's end
      Given the repository "nas" is maintained here, pruned on its schedule keeping what it marks for "6d"
      And this machine is paired with a hub and holds the lease on the repository "nas", ending in 30 hours
      And the backup reads the repository's index 10 hours after it takes its turn
      When this machine backs up to the repository "nas" for 60 hours
      Then the operation ends as failed because its deadline passed
      And the operation took 42 hours

    Scenario Outline: A backup of the hub's own takes its keep-delete only while the hub holds the lease
      Given the repository "nas" is maintained here, pruned on its schedule keeping what it marks for "6d"
      And this machine serves as the hub, and <holder> holds the lease on the repository "nas"
      When this machine backs up to the repository "nas" for 30 hours
      Then the operation ends as <end>

      Examples:
        | holder               | end                                |
        | this machine         | succeeded                          |
        | the machine "laptop" | failed because its deadline passed |
        | nobody               | failed because its deadline passed |

  # I3 across a change of keep-delete: a scheduled prune waits while this
  # machine backs up to its repository, and a prune a person starts keeps
  # the 6 days no backup's deadline goes past.
  Rule: A lowered keep-delete doesn't shorten a running backup's protection

    Scenario: A lowered keep-delete holds the scheduled prune until a backup already running ends
      Given the repository "nas" is maintained here, pruned on its schedule keeping what it marks for "6d"
      And this machine is backing up to the repository "nas", its deadline 143 hours after it read the index
      When the prune of the repository "nas" is set to keep what it marks for "2d"
      And the scheduled prune of the repository "nas" comes due, its next one due in 1 day
      And 10 minutes pass on this machine's clock
      Then the scheduled prune of the repository "nas" waits, with nothing in the operation log
      When this machine's backup to the repository "nas" ends
      And 30 seconds pass on this machine's clock
      Then the scheduled prune of the repository "nas" ran, recorded with the trigger "schedule"
      And the prune kept what it marked for 2 days

    Scenario: A prune a person starts during a backup keeps what it marks past the backup's deadline
      Given the repository "nas" is maintained here, pruned on its schedule keeping what it marks for "6d"
      And this machine is backing up to the repository "nas", its deadline 143 hours after it read the index
      When the prune of the repository "nas" is set to keep what it marks for "2d"
      And a person prunes the repository "nas"
      Then the person's prune kept what it marked for the default 6 days

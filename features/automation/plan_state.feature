Feature: A plan's state
  The status summary says how a plan stands by one rule (decision 243): the
  first that holds of Failed, Overdue, Backed up with warnings, Never run, No
  schedule and OK, from its schedule and its last backup that ran to an end.
  A canceled backup didn't run to an end, nor did one that gave way to a
  newer run, was dropped, or was cut off by a stop of the daemon.
  Beside it, whether a backup of the plan is running or waiting its turn. A
  plan with a schedule is overdue once it missed a run and no backup made up
  for it within an hour, and not while its own backup waits or runs, unless
  the backup waits on a keyring that stayed locked past a scheduled run's
  bound, its plan's next run (decision 135): then it makes up for nothing
  until the keyring is unlocked. The run
  it missed is its schedule's first moment after its last success ended; a
  plan that runs every few hours counts its moments from when that success
  was queued, as its scheduler does. Each scenario's plan runs every hour
  unless it says otherwise, and the clock is stopped at 08:00 UTC.

  Background:
    Given the plans "home" on "nas" and "work" on "office", each run every hour

  Scenario: A plan backed up on its schedule is OK
    Given the plan "home" last backed up successfully 20 minutes ago
    When an AI agent reads the status summary
    Then the state of the plan "home" is OK
    And the plan "home" has no backup running or waiting

  Scenario: A failed last backup is Failed, even when an older one succeeded
    Given the plan "home" last backed up successfully 3 hours ago
    And the plan "home" last failed 10 minutes ago
    When an AI agent reads the status summary
    Then the state of the plan "home" is Failed

  Scenario: A backup whose repository couldn't be opened is Failed
    Given the plan "home" last backed up successfully 50 minutes ago
    And the plan "home" last failed 10 minutes ago because no repository's config file was found
    When an AI agent reads the status summary
    Then the state of the plan "home" is Failed

  Scenario: A backup that succeeds after a failure clears it
    Given the plan "home" last failed 50 minutes ago
    And the plan "home" last backed up successfully 20 minutes ago
    When an AI agent reads the status summary
    Then the state of the plan "home" is OK

  Scenario: A plan that missed its run, with no failure since, is Overdue
    Given the plan "home" last backed up successfully 3 hours ago
    When an AI agent reads the status summary
    Then the state of the plan "home" is Overdue

  Scenario: A backup with warnings is Backed up with warnings
    Given the plan "home" last backed up with warnings 20 minutes ago
    When an AI agent reads the status summary
    Then the state of the plan "home" is Backed up with warnings

  Scenario: A plan no backup of which has run to an end has Never run
    Given the plan "home" was first scheduled 30 minutes ago
    When an AI agent reads the status summary
    Then the state of the plan "home" is Never run

  Scenario: A plan never backed up past its grace is Overdue, not Never run
    Given the plan "home" was first scheduled 3 hours ago
    When an AI agent reads the status summary
    Then the state of the plan "home" is Overdue

  Scenario: A plan without a schedule that backed up is No schedule
    Given the plan "home" has no schedule
    And the plan "home" last backed up successfully 72 hours ago
    When an AI agent reads the status summary
    Then the state of the plan "home" is No schedule

  Scenario: A plan without a schedule that never backed up has Never run
    Given the plan "home" has no schedule
    When an AI agent reads the status summary
    Then the state of the plan "home" is Never run

  Scenario: A canceled backup doesn't change how the plan stands
    Given the plan "home" last failed 50 minutes ago
    And the plan "home" last backup was canceled 10 minutes ago
    When an AI agent reads the status summary
    Then the state of the plan "home" is Failed

  Scenario: A running backup is told beside the state it leaves alone
    Given the plan "home" last failed 50 minutes ago
    And a backup of the plan "home" is running
    When an AI agent reads the status summary
    Then the state of the plan "home" is Failed
    And the plan "home" has a backup running

  Scenario: A backup waiting its turn is told as waiting
    Given the plan "home" last backed up successfully 20 minutes ago
    And a backup of the plan "home" is waiting its turn
    When an AI agent reads the status summary
    Then the state of the plan "home" is OK
    And the plan "home" has a backup waiting its turn

  Scenario: A daily plan is overdue an hour after the run it missed
    Given the plan "home" runs every day at 07:00
    And the plan "home" last backed up successfully 24 hours ago
    When an AI agent reads the status summary
    Then the state of the plan "home" is Overdue
    And the plan "home" is overdue

  Scenario: A daily plan is still OK within the hour after the run it missed
    Given the plan "home" runs every day at 07:01
    And the plan "home" last backed up successfully 24 hours ago
    When an AI agent reads the status summary
    Then the state of the plan "home" is OK
    And the plan "home" is not overdue

  Scenario: A backup still going at its plan's run counts from when it ended
    Given the plan "home" runs every day at 07:00
    And the plan "home" last backed up successfully from 70 minutes ago to 50 minutes ago
    When an AI agent reads the status summary
    Then the state of the plan "home" is OK
    And the plan "home" is not overdue

  Scenario: An interval plan counts from when its last backup started, however long it ran
    Given the plan "home" runs every 6 hours
    And the plan "home" last backed up successfully from 7 hours ago to 3 hours ago
    When an AI agent reads the status summary
    Then the state of the plan "home" is Overdue
    And the plan "home" is overdue

  Scenario: An interval plan counts from when its last backup was queued, not from when it started
    Given the plan "home" runs every 6 hours
    And the plan "home" last backed up successfully, queued 7 hours ago, from 6 hours ago to 3 hours ago
    When an AI agent reads the status summary
    Then the state of the plan "home" is Overdue
    And the plan "home" is overdue

  Scenario: An interval plan is still OK within the hour after the run it missed
    Given the plan "home" runs every 6 hours
    And the plan "home" last backed up successfully from 6 hours ago to 3 hours ago
    When an AI agent reads the status summary
    Then the state of the plan "home" is OK
    And the plan "home" is not overdue

  Scenario: A plan isn't overdue while its own backup runs
    Given the plan "home" last backed up successfully 3 hours ago
    And a backup of the plan "home" is running
    When an AI agent reads the status summary
    Then the state of the plan "home" is OK
    And the plan "home" is not overdue
    And the plan "home" has a backup running

  Scenario: A plan isn't overdue while its own backup waits its turn
    Given the plan "home" last backed up successfully 3 hours ago
    And the plan "work" last backed up successfully 20 minutes ago
    And a backup of the plan "home" is waiting its turn
    When an AI agent reads the status summary
    Then the state of the plan "home" is OK
    And the plan "home" is not overdue
    And the plan "home" has a backup waiting its turn
    And the summary says this machine needs no attention

  Scenario Outline: A backup waiting on a keyring locked past a scheduled run's bound doesn't hold the plan off overdue
    Given the plan "home" last backed up successfully 3 hours ago
    And the <run> of the plan "home" was refused 10 minutes ago because its keyring is locked
    And a backup of the plan "home" is waiting its turn
    When an AI agent reads the status summary
    Then the state of the plan "home" is Failed
    And the plan "home" is overdue
    And the plan "home" has a backup waiting its turn
    And the plan "home" last ran 10 minutes ago and failed
    And the summary says this machine needs attention because the plan "home" last failed

    Examples:
      | run           |
      | scheduled run |
      | catch-up run  |
      | owed run      |

  Scenario: A backup started by hand that succeeded after a scheduled run refused for a locked keyring shows the keyring was unlocked
    Given the plan "home" last backed up successfully 3 hours ago
    And the scheduled run of the plan "home" was refused 30 minutes ago because its keyring is locked
    And the plan "home" last backed up successfully 10 minutes ago by hand
    And the plan "work" last backed up successfully 20 minutes ago
    And a backup of the plan "home" is waiting its turn
    When an AI agent reads the status summary
    Then the plan "home" is not overdue
    And the summary says this machine needs no attention

  Scenario: A backup running after a scheduled run refused for a locked keyring holds the plan off overdue
    Given the plan "home" last backed up successfully 3 hours ago
    And the scheduled run of the plan "home" was refused 10 minutes ago because its keyring is locked
    And a backup of the plan "home" is running
    When an AI agent reads the status summary
    Then the plan "home" is not overdue

  Scenario: A backup waiting after a scheduled run that failed otherwise holds the plan off overdue
    Given the plan "home" last backed up successfully 3 hours ago
    And the scheduled run of the plan "home" was refused 30 minutes ago because its keyring is locked
    And the plan "home" last failed 10 minutes ago
    And a backup of the plan "home" is waiting its turn
    When an AI agent reads the status summary
    Then the state of the plan "home" is Failed
    And the plan "home" is not overdue

  Scenario: A retry refused for a locked keyring says nothing of a bound, so a waiting backup still holds the plan off overdue
    Given the plan "home" last backed up successfully 3 hours ago
    And the retry of the plan "home" was refused 10 minutes ago because its keyring is locked
    And a backup of the plan "home" is waiting its turn
    When an AI agent reads the status summary
    Then the plan "home" is not overdue

  Scenario: A backup that gave way to a newer run doesn't change how the plan stands
    Given the plan "home" last backed up successfully 20 minutes ago
    And a backup of the plan "home" was superseded before it started, 10 minutes ago
    When an AI agent reads the status summary
    Then the state of the plan "home" is OK

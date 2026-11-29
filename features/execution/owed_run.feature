Feature: A scheduled backup a stop or a crash cut off is owed once
  A backup the schedule started (a scheduled run, a catch-up, or a retry of
  one) that an orderly stop (an update, a restart, the service manager) or a
  crash cuts off is owed once. The stop, or the start after the crash,
  records the run it owes as queued in the same write that ends the backup,
  and the persistent queue runs it once the agent serves again. Nothing is
  announced at the stop: only the outcome is. The owed run that succeeds is
  told as any success; one that fails is told as any failure, and retried
  as a scheduled run is. An owed run the plan's next scheduled run comes
  before, and one of a plan that doesn't make up for runs it missed, is
  dropped and reported missed. An owed run a crash cuts off isn't owed
  again, so a crash loop never runs a backup without end; one an orderly
  stop cuts off is owed again, until the plan's next scheduled run comes. A
  backup a person, the hub or an AI tool asked for isn't owed: it is theirs
  (decision 183). A planned run the agent finds passed while the machine
  slept or the agent was off, on a plan that doesn't catch up, is reported
  missed too (#415), once, however its retries ended. Times here are written
  with their offset from UTC.

  Background:
    Given a webhook channel "ops"
    And a rule "outcomes" that sends "backup.succeeded, backup.failed, backup.retrying, backup.missed" to "ops"

  Scenario: An update during a nightly backup runs it again once after the start
    Given the agent starts at "2026-06-10 02:50+00:00"
    And the plan "home" is scheduled "0 3 * * *"
    And a run of the plan "home" takes 30 minutes
    When the agent serves until "2026-06-10 03:10+00:00"
    And an update stops the agent
    And the agent starts again at "2026-06-10 03:12+00:00"
    And the agent serves until "2026-06-10 04:00+00:00"
    Then the runs of the plan "home" started at "2026-06-10 03:00+00:00, 2026-06-10 03:12+00:00"
    And the plan "home" ran the run it was owed at "2026-06-10 03:12+00:00"
    And "ops" is sent only "backup.succeeded" for the plan "home"

  Scenario: The owed run's failure is announced and retried as a scheduled run's
    Given the agent starts at "2026-06-10 02:50+00:00"
    And the plan "home" is scheduled "0 3 * * *"
    And a run of the plan "home" takes 5 minutes
    And the plan "home" retries a failed backup 3 times, 10 minutes apart at first
    And the runs of the plan "home" end "failed, succeeded"
    When the agent serves until "2026-06-10 03:02+00:00"
    And an update stops the agent
    And the agent starts again at "2026-06-10 03:04+00:00"
    And the agent serves until "2026-06-10 04:00+00:00"
    Then the runs of the plan "home" started at "2026-06-10 03:00+00:00, 2026-06-10 03:04+00:00, 2026-06-10 03:19+00:00"
    And "ops" is sent, in order, "backup.failed, backup.retrying, backup.succeeded" for the plan "home"

  Scenario: An owed run the plan's next scheduled run comes before is dropped, and reported missed
    Given the agent starts at "2026-06-10 02:50+00:00"
    And the plan "home" is scheduled "0 3 * * *"
    And a run of the plan "home" takes 30 minutes
    When the agent serves until "2026-06-10 03:10+00:00"
    And an update stops the agent
    And the agent starts again at "2026-06-11 04:00+00:00"
    And the agent serves until "2026-06-11 05:00+00:00"
    Then the plan "home" didn't run the run it was owed
    And the runs of the plan "home" started at "2026-06-10 03:00+00:00, 2026-06-11 04:00+00:00"
    And "ops" is sent, in order, "backup.missed, backup.succeeded" for the plan "home"
    And "ops" is sent "backup.missed" for the plan "home" at "2026-06-10 03:10+00:00"

  Scenario: A plan that doesn't catch up doesn't run the backup a stop cut off, and it is reported missed
    Given the agent starts at "2026-06-10 02:50+00:00"
    And the plan "home" is scheduled "0 3 * * *"
    And the plan "home" doesn't make up for runs it missed
    And a run of the plan "home" takes 30 minutes
    When the agent serves until "2026-06-10 03:10+00:00"
    And an update stops the agent
    And the agent starts again at "2026-06-10 03:12+00:00"
    And the agent serves until "2026-06-10 04:00+00:00"
    Then the runs of the plan "home" started at "2026-06-10 03:00+00:00"
    And "ops" is sent only "backup.missed" for the plan "home"

  Scenario: A backup a person started isn't owed
    Given the agent starts at "2026-06-10 02:50+00:00"
    And the plan "home" is scheduled "0 4 * * *"
    And a run of the plan "home" takes 30 minutes
    When the agent serves until "2026-06-10 03:00+00:00"
    And a person starts a backup of the plan "home"
    And the agent serves until "2026-06-10 03:10+00:00"
    And an update stops the agent
    And the agent starts again at "2026-06-10 03:12+00:00"
    And the agent serves until "2026-06-10 03:50+00:00"
    Then the runs of the plan "home" started at "2026-06-10 03:00+00:00"
    And no channel is sent anything

  Scenario: A backup a person queues behind the cut-off run leaves one run of the plan at the start, and nothing is told failed
    Given the agent starts at "2026-06-10 02:50+00:00"
    And the plan "home" is scheduled "0 3 * * *"
    And a run of the plan "home" takes 30 minutes
    When the agent serves until "2026-06-10 03:10+00:00"
    And a person starts a backup of the plan "home"
    And an update stops the agent
    And the agent starts again at "2026-06-10 03:12+00:00"
    And the agent serves until "2026-06-10 04:00+00:00"
    Then the runs of the plan "home" started at "2026-06-10 03:00+00:00, 2026-06-10 03:12+00:00"
    And "ops" is sent only "backup.succeeded" for the plan "home"

  Scenario: A crash during a nightly backup runs it again once after the start
    Given the agent starts at "2026-06-10 02:50+00:00"
    And the plan "home" is scheduled "0 3 * * *"
    And a run of the plan "home" takes 30 minutes
    When the agent serves until "2026-06-10 03:10+00:00"
    And the agent crashes
    And the agent starts again at "2026-06-10 03:12+00:00"
    And the agent serves until "2026-06-10 04:00+00:00"
    Then the runs of the plan "home" started at "2026-06-10 03:00+00:00, 2026-06-10 03:12+00:00"
    And the plan "home" ran the run it was owed at "2026-06-10 03:12+00:00"
    And "ops" is sent only "backup.succeeded" for the plan "home"

  Scenario: An owed run a crash cuts off isn't owed again, and its failure is announced
    Given the agent starts at "2026-06-10 02:50+00:00"
    And the plan "home" is scheduled "0 3 * * *"
    And a run of the plan "home" takes 30 minutes
    When the agent serves until "2026-06-10 03:10+00:00"
    And the agent crashes
    And the agent starts again at "2026-06-10 03:12+00:00"
    And the agent serves until "2026-06-10 03:20+00:00"
    And the agent crashes
    And the agent starts again at "2026-06-10 03:22+00:00"
    And the agent serves until "2026-06-10 04:00+00:00"
    Then the runs of the plan "home" started at "2026-06-10 03:00+00:00, 2026-06-10 03:12+00:00"
    And "ops" is sent "backup.failed" for the plan "home" with the code "daemon-stopped"

  Scenario: An owed run an orderly stop cuts off is owed again
    Given the agent starts at "2026-06-10 02:50+00:00"
    And the plan "home" is scheduled "0 3 * * *"
    And a run of the plan "home" takes 30 minutes
    When the agent serves until "2026-06-10 03:10+00:00"
    And an update stops the agent
    And the agent starts again at "2026-06-10 03:12+00:00"
    And the agent serves until "2026-06-10 03:20+00:00"
    And an update stops the agent
    And the agent starts again at "2026-06-10 03:22+00:00"
    And the agent serves until "2026-06-10 04:00+00:00"
    Then the runs of the plan "home" started at "2026-06-10 03:00+00:00, 2026-06-10 03:12+00:00, 2026-06-10 03:22+00:00"
    And "ops" is sent only "backup.succeeded" for the plan "home"

  Scenario: A plan that doesn't catch up reports the run it slept past as missed
    Given the agent starts at "2026-06-10 02:00+00:00"
    And the plan "home" is scheduled "0 3 * * *"
    And the plan "home" doesn't make up for runs it missed
    When the agent serves until "2026-06-10 02:30+00:00"
    And the machine sleeps until "2026-06-10 05:00+00:00"
    And the agent serves until "2026-06-10 05:10+00:00"
    Then the plan "home" hasn't run
    And "ops" is sent only "backup.missed" for the plan "home"
    And "ops" is sent "backup.missed" for the plan "home" at "2026-06-10 03:00+00:00"

  Scenario: A plan that doesn't catch up reports the run it missed while the agent was off
    Given the agent starts at "2026-06-12 05:00+00:00"
    And the plan "home" is scheduled "0 3 * * *"
    And the plan "home" doesn't make up for runs it missed
    And the next run of the plan "home" was planned for "2026-06-10 03:00+00:00"
    When the agent serves until "2026-06-12 05:10+00:00"
    Then the plan "home" hasn't run
    And "ops" is sent only "backup.missed" for the plan "home"
    And "ops" is sent "backup.missed" for the plan "home" at "2026-06-10 03:00+00:00"

  Scenario: A retry series that ends at a run the machine slept past reports that run missed once
    Given the agent starts at "2026-06-10 02:50+00:00"
    And the plan "home" is scheduled "0 * * * *"
    And the plan "home" doesn't make up for runs it missed
    And the plan "home" retries a failed backup 3 times, 10 minutes apart at first
    And every run of the plan "home" fails
    When the agent serves until "2026-06-10 03:05+00:00"
    And the machine sleeps until "2026-06-10 04:30+00:00"
    And the agent serves until "2026-06-10 04:40+00:00"
    Then the runs of the plan "home" started at "2026-06-10 03:00+00:00"
    And "ops" is sent, in order, "backup.failed, backup.retrying, backup.missed" for the plan "home"

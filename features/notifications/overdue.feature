Feature: A plan that turns overdue is told once per episode
  A plan with a schedule is overdue once it missed a run and no backup made
  up for it within an hour (decision 243). The agent sends `backup.overdue`
  once per episode: from the plan turning overdue to its next successful
  backup. A failed backup doesn't end the episode, and a restart doesn't
  send it again, as the agent keeps that it was sent once every rule's
  channel took it; a channel that didn't is sent it again later. It is
  judged after the agent handles a wake, so a backup queued to catch up as
  the machine wakes, which holds the plan off overdue, sends nothing, even
  while it waits for a locked keyring (decision 252, point 7).
  A healthchecks channel pings its fail URL for it. Times here are written
  with their offset from UTC.

  Background:
    Given a webhook channel "ops"
    And a rule "outcomes" that sends "backup.succeeded, backup.failed, backup.overdue" to "ops"
    And the agent starts at "2026-06-10 02:50+00:00"
    And the plan "home" is scheduled "0 3 * * *"

  Scenario: A plan whose backups keep failing is told overdue once
    Given every run of the plan "home" fails
    When the agent serves until "2026-06-12 05:00+00:00"
    Then "ops" is sent, in order, "backup.failed, backup.overdue, backup.failed, backup.failed" for the plan "home"
    And "ops" is sent "backup.overdue" for the plan "home" at "2026-06-10 04:00+00:00"

  Scenario: A successful backup ends the episode, and the next missed run is told again
    Given the runs of the plan "home" end "failed, succeeded, failed"
    When the agent serves until "2026-06-12 05:00+00:00"
    Then "ops" is sent, in order, "backup.failed, backup.overdue, backup.succeeded, backup.failed, backup.overdue" for the plan "home"
    And "ops" is sent "backup.overdue" for the plan "home" at "2026-06-10 04:00+00:00, 2026-06-12 04:00+00:00"

  Scenario: A restart doesn't send it again
    Given every run of the plan "home" fails
    When the agent serves until "2026-06-10 05:00+00:00"
    And an update stops the agent
    And the agent starts again at "2026-06-10 05:10+00:00"
    And the agent serves until "2026-06-10 06:00+00:00"
    Then "ops" is sent, in order, "backup.failed, backup.overdue" for the plan "home"

  Scenario: A backup queued to catch up as the machine wakes sends nothing
    Given a run of the plan "home" takes 30 minutes
    When the agent serves until "2026-06-10 02:55+00:00"
    And the machine sleeps until "2026-06-11 05:00+00:00"
    And the agent serves until "2026-06-11 06:00+00:00"
    Then the plan "home" ran once, to catch up, at "2026-06-11 05:00:30+00:00"
    And "ops" is sent, in order, "backup.succeeded" for the plan "home"

  Scenario: A backup queued to catch up as the machine wakes, waiting for a locked keyring, sends nothing
    Given the keyring that holds the repository's password is locked
    When the agent serves until "2026-06-10 02:55+00:00"
    And the machine sleeps until "2026-06-11 05:00+00:00"
    And the agent serves until "2026-06-11 06:00+00:00"
    Then "ops" is sent nothing for the plan "home"

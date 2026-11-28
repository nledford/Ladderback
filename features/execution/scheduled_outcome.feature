Feature: Every backup a plan's schedule owes is reported once
  Invariant I8 (technical design §0): every backup a plan's schedule owes
  ends in exactly one reported outcome: a success, a failure with the
  retries its plan makes, or a missed run. A run a person canceled, and one
  that gave way to a later run of its plan, report nothing: the person knows,
  and the later run reports its own. While the agent is down, the hub's
  offline alert or a healthchecks channel's missing ping tells it. Each row
  is one way a scheduled backup can end, and the rule that hears every
  outcome is sent exactly the one report the row names. Times here are
  written with their offset from UTC.

  Background:
    Given a webhook channel "ops"
    And a rule "outcomes" that sends "backup.succeeded, backup.warning, backup.failed, backup.missed" to "ops"
    And the agent starts at "2026-06-10 02:50+00:00"
    And the plan "home" is scheduled "0 3 * * *"

  Scenario Outline: A scheduled backup that ends <how> is reported once, as <report>
    When the scheduled backup of the plan "home" ends "<how>"
    Then the one outcome "ops" is told of the plan "home" is "<report>"

    Examples:
      | how                                                         | report           |
      | in a success                                                | backup.succeeded |
      | in a success with warnings                                  | backup.warning   |
      | failed with the code operation-failed                       | backup.failed    |
      | failed with the code engine-exited                          | backup.failed    |
      | failed with the code hook-failed                            | backup.failed    |
      | failed with the code repository-config-not-found            | backup.failed    |
      | failed with the code no-location-usable                     | backup.failed    |
      | past its deadline                                           | backup.failed    |
      | refused before it started                                   | backup.failed    |
      | cut off by an orderly stop                                  | backup.succeeded |
      | cut off by a crash                                          | backup.succeeded |
      | cut off by an orderly stop, on a plan that doesn't catch up | backup.missed    |
      | cut off by a crash, on a plan that doesn't catch up         | backup.missed    |
      | in a sleep past its slot                                    | backup.succeeded |
      | in a sleep past its slot, on a plan that doesn't catch up   | backup.missed    |
      | superseded by a later run of its plan                       | nothing          |
      | canceled by a person                                        | nothing          |

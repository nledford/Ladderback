Feature: A repository is pruned on its own schedule
  The machine that maintains a repository prunes it on the schedule its
  entry's prune table gives, through the same scheduler that runs plans and
  checks. A prune may wait for backups until its next one is due, and one a
  condition of its schedule keeps from starting is recorded as skipped,
  apart from the operation log (decision 184, #974).

  Background:
    Given the machine's time zone is "UTC"

  Scenario: A prune runs on its schedule, and may wait until its next one is due
    Given the repository "nas" is maintained here and pruned on the schedule "0 3 * * 0"
    And the agent starts at "2026-06-10 00:00+00:00"
    When the agent serves until "2026-06-14 05:00+00:00"
    Then the repository "nas" was pruned once, on schedule, due at "2026-06-14 03:00+00:00", waiting no later than "2026-06-21 03:00+00:00"
    And the next prune of the repository "nas" is planned for "2026-06-21 03:00+00:00"

  Scenario: A repository maintained elsewhere isn't pruned here
    Given the repository "nas" is maintained by the hub and pruned on the schedule "0 3 * * 0"
    And the agent starts at "2026-06-10 00:00+00:00"
    When the agent serves until "2026-06-21 05:00+00:00"
    Then the repository "nas" hasn't been pruned
    And the repository "nas" has no planned prune
    And the agent said once that the prune of the repository "nas" is passed over, as it isn't maintained here

  Scenario: A prune and a check of one repository each run on their own schedule
    Given the repository "nas" is maintained here and checked on the schedule "0 4 * * 0"
    And the repository "nas" is pruned on the schedule "0 3 * * 6" too
    And the agent starts at "2026-06-10 00:00+00:00"
    When the agent serves until "2026-06-14 05:00+00:00"
    Then the repository "nas" was pruned once, on schedule, due at "2026-06-13 03:00+00:00", waiting no later than "2026-06-20 03:00+00:00"
    And the repository "nas" was checked once, on schedule, at "2026-06-14 04:00+00:00"

  Scenario: A check and a prune of one repository due at the same moment start check first
    Given the repository "nas" is maintained here and checked on the schedule "0 3 * * 0"
    And the repository "nas" is pruned on the schedule "0 3 * * 0" too
    And the agent starts at "2026-06-10 00:00+00:00"
    When the agent serves until "2026-06-14 04:00+00:00"
    Then the schedule started the check of the repository "nas" before its prune, both due at "2026-06-14 03:00+00:00"

  Scenario: A prune skipped for want of AC power is recorded as skipped
    Given the repository "nas" is maintained here and pruned on the schedule "0 3 * * 0"
    And the prune of the repository "nas" runs only on AC power
    And the machine runs on battery
    And the agent starts at "2026-06-10 00:00+00:00"
    When the agent serves until "2026-06-14 05:00+00:00"
    Then the repository "nas" hasn't been pruned
    And the prune of the repository "nas" due at "2026-06-14 03:00+00:00" is recorded as skipped at "2026-06-14 03:00+00:00" because "on-battery"
    And the next prune of the repository "nas" is planned for "2026-06-21 03:00+00:00"

  Scenario: A check skipped for want of AC power is recorded as skipped too
    Given the repository "nas" is maintained here and checked on the schedule "0 4 * * 0"
    And the check of the repository "nas" runs only on AC power
    And the machine runs on battery
    And the agent starts at "2026-06-10 00:00+00:00"
    When the agent serves until "2026-06-14 05:00+00:00"
    Then the check of the repository "nas" due at "2026-06-14 04:00+00:00" is recorded as skipped at "2026-06-14 04:00+00:00" because "on-battery"

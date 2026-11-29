Feature: A repository's check runs on its own schedule
  The machine that maintains a repository checks it on the schedule its
  entry gives, through the same scheduler that runs plans, and records what
  each check read (decision 184, #974).

  Background:
    Given the machine's time zone is "UTC"

  Scenario: A check runs on its schedule, and its next check is planned
    Given the repository "nas" is maintained here and checked on the schedule "0 4 * * 0"
    And the agent starts at "2026-06-10 00:00+00:00"
    When the agent serves until "2026-06-14 05:00+00:00"
    Then the repository "nas" was checked once, on schedule, at "2026-06-14 04:00+00:00"
    And the next check of the repository "nas" is planned for "2026-06-21 04:00+00:00"
    And the agent didn't wait for the network

  Scenario: A repository maintained elsewhere isn't checked here
    Given the repository "nas" is maintained by the hub and checked on the schedule "0 4 * * 0"
    And the agent starts at "2026-06-10 00:00+00:00"
    When the agent serves until "2026-06-21 05:00+00:00"
    Then the repository "nas" hasn't been checked
    And the repository "nas" has no planned check
    And the agent said once that the check of the repository "nas" is passed over, as it isn't maintained here

  Scenario: A check missed while the agent was off is made up once
    Given the repository "nas" is maintained here and checked on the schedule "0 4 * * 0"
    And the next check of the repository "nas" was planned for "2026-06-07 04:00+00:00"
    And the agent starts at "2026-06-10 00:00+00:00"
    When the agent serves until "2026-06-10 01:00+00:00"
    Then the repository "nas" was checked once, to catch up, at "2026-06-10 00:00+00:00"
    And the next check of the repository "nas" is planned for "2026-06-14 04:00+00:00"

  Scenario: A check whose schedule is removed doesn't run again
    Given the repository "nas" is maintained here and checked on the schedule "0 4 * * 0"
    And the agent starts at "2026-06-10 00:00+00:00"
    When the agent serves until "2026-06-12 00:00+00:00"
    And the check schedule of the repository "nas" is removed
    And the agent serves until "2026-06-22 00:00+00:00"
    Then the repository "nas" hasn't been checked
    And the repository "nas" has no planned check

  Scenario: A scheduled check reads the share its entry names, and its record says so
    Given the repository "nas" is maintained here and its check reads "5%"
    When the schedule starts a check of the repository "nas"
    Then the check of the repository "nas" is recorded with the trigger "schedule"
    And the check read "5%" of the repository's data

  Scenario: A check a person starts still reads the structure only
    Given the repository "nas" is maintained here and its check reads "5%"
    When a person starts a check of the repository "nas"
    Then the check of the repository "nas" is recorded with the trigger "manual"
    And the check read "structure" of the repository's data

  Scenario: A check starts at its schedule's moment, not at the agent's next look at the clock
    Given the repository "nas" is maintained here and checked on the schedule "0 4 * * 0"
    And the agent starts at "2026-06-10 00:00:10+00:00"
    When the agent serves until "2026-06-14 05:00+00:00"
    Then the repository "nas" was checked once, on schedule, at "2026-06-14 04:00+00:00"

  Scenario: A check missed while the machine slept catches up once the network is up
    Given the repository "nas" is maintained here and checked on the schedule "0 3 * * *"
    And the agent starts at "2026-06-10 02:00+00:00"
    When the agent serves until "2026-06-10 02:30+00:00"
    And the network goes down
    And the machine sleeps until "2026-06-10 05:00+00:00"
    And the network comes back 40 seconds after the machine wakes
    And the agent serves until "2026-06-10 05:10+00:00"
    Then the repository "nas" was checked once, to catch up, once the network was up
    And the agent waited for the network once
    And the next check of the repository "nas" is planned for "2026-06-11 03:00+00:00"

  Scenario: A check that doesn't catch up skips the check it missed while the machine slept
    Given the repository "nas" is maintained here and checked on the schedule "0 3 * * *"
    And the check of the repository "nas" doesn't make up for checks it missed
    And the agent starts at "2026-06-10 02:00+00:00"
    When the agent serves until "2026-06-10 02:30+00:00"
    And the machine sleeps until "2026-06-10 05:00+00:00"
    And the agent serves until "2026-06-10 05:10+00:00"
    Then the repository "nas" hasn't been checked
    And the next check of the repository "nas" is planned for "2026-06-11 03:00+00:00"

  Scenario: A plan and a check missed while the machine slept wait for the network together
    Given the repository "nas" is maintained here and checked on the schedule "0 3 * * *"
    And the agent starts at "2026-06-10 02:00+00:00"
    And the plan "home" is scheduled "0 4 * * *"
    When the agent serves until "2026-06-10 02:30+00:00"
    And the network goes down
    And the machine sleeps until "2026-06-10 05:00+00:00"
    And the network comes back 40 seconds after the machine wakes
    And the agent serves until "2026-06-10 05:10+00:00"
    Then the plan "home" ran once, to catch up, once the network was up
    And the repository "nas" was checked once, to catch up, once the network was up
    And the agent waited for the network once

  Scenario: A check whose schedule changes while the agent serves is planned again
    Given the repository "nas" is maintained here and checked on the schedule "0 4 * * 0"
    And the agent starts at "2026-06-10 00:00+00:00"
    When the agent serves until "2026-06-11 00:00+00:00"
    And the check of the repository "nas" is scheduled "0 5 * * *" instead
    And the agent serves until "2026-06-11 06:00+00:00"
    Then the repository "nas" was checked once, on schedule, at "2026-06-11 05:00+00:00"
    And the next check of the repository "nas" is planned for "2026-06-12 05:00+00:00"

  Scenario: A check skipped for want of AC power still plans the check after it
    Given the repository "nas" is maintained here and checked on the schedule "0 4 * * 0"
    And the check of the repository "nas" runs only on AC power
    And the machine runs on battery
    And the agent starts at "2026-06-10 00:00+00:00"
    When the agent serves until "2026-06-14 05:00+00:00"
    Then the repository "nas" hasn't been checked
    And the agent said the check of the repository "nas" was skipped because the machine is on battery
    And the next check of the repository "nas" is planned for "2026-06-21 04:00+00:00"

  Scenario: A check that asks for AC power runs when the machine can't tell what powers it
    Given the repository "nas" is maintained here and checked on the schedule "0 4 * * 0"
    And the check of the repository "nas" runs only on AC power
    And the machine can't tell what powers it
    And the agent starts at "2026-06-10 00:00+00:00"
    When the agent serves until "2026-06-14 05:00+00:00"
    Then the repository "nas" was checked once, on schedule, at "2026-06-14 04:00+00:00"
    And the agent said the check of the repository "nas" started though the machine couldn't tell what powers it

  Scenario: A check planned before the repository came to be maintained elsewhere is forgotten at the start
    Given the repository "nas" is maintained by the hub and checked on the schedule "0 4 * * 0"
    And the next check of the repository "nas" was planned for "2026-06-14 04:00+00:00"
    And the agent starts at "2026-06-10 00:00+00:00"
    When the agent serves until "2026-06-10 01:00+00:00"
    Then the repository "nas" has no planned check

  Scenario: A check passed over, then planned here, then passed over again is said each time
    Given the repository "nas" is maintained by the hub and checked on the schedule "0 4 * * 0"
    And the agent starts at "2026-06-10 00:00+00:00"
    When the agent serves until "2026-06-11 00:00+00:00"
    And the repository "nas" comes to be maintained here
    And the agent serves until "2026-06-12 00:00+00:00"
    And the repository "nas" comes to be maintained by the hub
    And the agent serves until "2026-06-13 00:00+00:00"
    Then the agent said twice that the check of the repository "nas" is passed over, as it isn't maintained here

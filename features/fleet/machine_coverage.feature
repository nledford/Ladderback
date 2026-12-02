Feature: Whether a machine is backed up
  A machine needs attention when it isn't covered (decision 198): a plan's
  last run failed, a plan has no backup past its grace, or a plan is
  overdue (§3.1). The plans that count are those with a schedule, or every
  plan when none has one; with nothing scheduled, each plan is held to 7
  days. Being offline alone is never a reason. A machine's last good backup
  is the oldest of its counted plans' last good backups. Times are UTC.

  Background:
    Given a machine approved at "2027-01-01T00:00:00Z"

  Scenario: A plan without a schedule that never backed up needs attention at once
    Given the machine's plan "photos" has no schedule
    When it is "2027-01-15T12:00:00Z"
    Then the machine needs attention because the plan "photos" has no backup yet, and none of its plans runs on a schedule
    And the machine's last good backup is none yet, for the plan "photos"

  Scenario: A new scheduled plan is given a whole run of its schedule
    Given the machine's plan "photos" runs daily at 02:00, first scheduled at "2027-01-15T01:00:00Z"
    When it is "2027-01-16T01:59:59Z"
    Then the machine needs no attention
    And the answer is read again at "2027-01-16T02:00:00Z"
    When it is "2027-01-16T02:00:00Z"
    Then the machine needs attention because the plan "photos" has no backup yet

  Scenario: A first backup that runs past the grace holds its plan off until it ends
    Given the machine's plan "photos" runs daily at 02:00, first scheduled at "2027-01-15T01:00:00Z"
    And the machine's plan "photos" is running
    When it is "2027-01-17T02:00:00Z"
    Then the machine needs no attention
    When the run of the machine's plan "photos" ends canceled
    Then the machine needs attention because the plan "photos" has no backup yet

  Scenario: A scheduled plan is overdue once a whole run of its schedule is behind
    Given the machine's plan "photos" runs every hour, first scheduled at "2027-01-01T00:00:00Z"
    And the machine's plan "photos" last backed up successfully at "2027-01-15T10:00:00Z"
    When it is "2027-01-15T11:59:59Z"
    Then the machine needs no attention
    When it is "2027-01-15T12:00:00Z"
    Then the machine needs attention because the plan "photos" is overdue, last backed up at "2027-01-15T10:00:00Z"

  Scenario: The last good backup tells the plan that has none
    Given the machine's plan "documents" runs daily at 02:00, first scheduled at "2027-01-01T00:00:00Z"
    And the machine's plan "documents" last backed up successfully at "2027-01-15T02:00:00Z"
    And the machine's plan "photos" runs daily at 02:00, first scheduled at "2027-01-10T00:00:00Z"
    When it is "2027-01-15T12:00:00Z"
    Then the machine needs attention because the plan "photos" has no backup yet
    And the machine's last good backup is none yet, for the plan "photos"

  Scenario: A plan without a schedule beside a scheduled one doesn't count
    Given the machine's plan "documents" runs daily at 02:00, first scheduled at "2027-01-01T00:00:00Z"
    And the machine's plan "documents" last backed up successfully at "2027-01-14T02:00:00Z"
    And the machine's plan "before-upgrade" has no schedule
    When it is "2027-01-15T12:00:00Z"
    Then the machine needs no attention
    And the machine's last good backup is at "2027-01-14T02:00:00Z", from the plan "documents" alone

  Scenario: With nothing scheduled, each plan is held to 7 days
    Given the machine's plan "photos" has no schedule
    And the machine's plan "photos" last backed up successfully at "2027-01-09T12:00:00Z"
    When it is "2027-01-15T12:00:00Z"
    Then the machine needs no attention
    When it is "2027-01-16T12:00:00Z"
    Then the machine needs attention because the plan "photos" is overdue, last backed up at "2027-01-09T12:00:00Z", and none of its plans runs on a schedule

  Scenario: An offline machine needs attention only once a plan is overdue
    Given the machine's plan "photos" runs every hour, first scheduled at "2027-01-01T00:00:00Z"
    And the machine's plan "photos" last backed up successfully at "2027-01-15T11:00:00Z"
    And the machine is offline
    When it is "2027-01-15T12:00:00Z"
    Then the machine needs no attention
    When it is "2027-01-15T13:00:00Z"
    Then the machine needs attention because the plan "photos" is overdue, last backed up at "2027-01-15T11:00:00Z"

  Scenario: A newly approved machine has 15 minutes to report its plans
    Given a machine approved at "2027-01-15T11:50:00Z"
    When it is "2027-01-15T12:00:00Z"
    Then the machine needs no attention
    When it is "2027-01-15T12:05:00Z"
    Then the machine needs attention because it hasn't reported its plans since it was approved

  Scenario: A machine that reported no plans needs attention
    Given the machine reported no plans
    When it is "2027-01-15T12:00:00Z"
    Then the machine needs attention because it has no plans

  Scenario: A failed run comes before an overdue plan
    Given the machine's plan "documents" runs every hour, first scheduled at "2027-01-01T00:00:00Z"
    And the machine's plan "documents" last backed up successfully at "2027-01-14T10:00:00Z"
    And the machine's plan "photos" has no schedule
    And the machine's plan "photos" last failed
    When it is "2027-01-15T12:00:00Z"
    Then the machine needs attention because the last run of the plan "photos" failed

  Scenario: A machine before this rule keeps decision 175's past-due reason
    Given the machine's plan "photos" tells only its next run, at "2027-01-15T11:54:00Z"
    When it is "2027-01-15T11:58:59Z"
    Then the machine needs no attention
    When it is "2027-01-15T12:00:00Z"
    Then the machine needs attention because the plan "photos" is past its run due at "2027-01-15T11:54:00Z"

  Scenario: A 0.6.0 machine's good last run stands in for its last good backup
    Given the machine's plan "photos" tells only its next run, at "2027-01-16T02:00:00Z"
    And the machine's plan "photos" last ran successfully at "2027-01-15T02:00:00Z", telling no last good backup
    When it is "2027-01-15T12:00:00Z"
    Then the machine needs no attention
    And the machine's last good backup is at "2027-01-15T02:00:00Z", from the plan "photos" alone

Feature: A machine's plans and its running operation's progress reach its hub
  An approved machine tells its hub its plans, each with its last run, its
  last successful backup and its next planned run, each time it connects and
  whenever they change, and the progress of an operation it runs, each time
  it connects and whenever it moves, at most every 5 seconds, so a hub that
  missed one shows it again. A machine with more plans than one report
  holds reports its first, as many as fit, and says how many it left out.
  The hub keeps the latest of each, and shows a progress only while the
  machine's reports say its operation runs (technical design §7.2). With
  its plans, a machine tells its hub each of its repositories whose
  scheduled runs of one kind were skipped three times in a row, with no
  run of that kind between them, which makes the repository need
  attention; a report with none reads as a release before this one sent
  it, and a hub before this one reads past them (decision 184, point 6).

  Background:
    Given an agent paired with a hub
    And a person approved the agent on the hub
    And the agent has the plans "photos" and "documents"

  Scenario: The hub shows each plan with its last run and its next
    Given the plan "photos" last backed up successfully and runs next in an hour
    When the agent's sync with its hub runs
    Then the hub shows the agent's plans "photos" and "documents", in that order
    And the hub shows the plan "photos" last succeeded and runs next in an hour
    And the hub shows the plan "documents" never ran and has no next run

  Scenario: The hub learns when a scheduled plan becomes overdue, and reads a plan without a schedule as unscheduled
    Given the plan "photos" runs every hour, first scheduled 3 hours ago
    When the agent's sync with its hub runs
    Then the hub reads the plan "photos" as overdue since an hour ago
    And the hub reads the plan "documents" as unscheduled

  Scenario: A hub before this release reads a machine's plans past when they become overdue
    Given the plan "photos" runs every hour, first scheduled 3 hours ago
    When the agent's sync with its hub runs
    Then a hub before this release reads the agent's plans "photos" and "documents" past when they become overdue

  Scenario: A machine that reconnects to its hub tells it its plans again, unchanged as they are
    Given the agent's sync with its hub ran
    When the agent reconnects to its hub
    Then the hub was sent the agent's plans twice
    And the hub shows the agent's plans "photos" and "documents", in that order

  Scenario: A machine with more plans than one report holds reports those that fit and says how many it left out
    Given the agent has 18 more plans
    When the agent's sync with its hub runs
    Then the hub shows the agent's first 16 plans, in its configuration's order, and that it left out 4

  Scenario: A change to the plans reaches the hub
    Given the agent's sync with its hub ran
    When the plan "documents" last backed up successfully and runs next in an hour
    And the agent's sync with its hub runs
    Then the hub shows the plan "documents" last succeeded and runs next in an hour

  Scenario: While a plan runs again, the hub still shows its last backup
    Given the plan "photos" last backed up successfully and runs next in an hour
    And the agent's sync with its hub ran
    When the plan "photos" runs again
    And the agent's sync with its hub runs
    Then the hub shows the plan "photos" running
    And the hub shows the plan "photos" last backed up successfully a minute ago

  Scenario: The hub shows a running backup's progress, and none once it ends
    Given the agent started a backup
    And the backup has backed up 40 of 100 bytes
    When the agent's sync with its hub runs
    Then the hub shows the agent's backup at 40 of 100 bytes
    When the backup ends
    And the agent's sync with its hub runs
    Then the hub shows no progress of the agent

  Scenario: A canceled backup's progress isn't shown
    Given the agent started a backup
    And the backup has backed up 40 of 100 bytes
    And the agent's sync with its hub ran
    When the backup is canceled
    And the agent's sync with its hub runs
    Then the hub shows no progress of the agent
    And the hub shows the agent's backup was canceled

  Scenario: The progress is sent at most every 5 seconds
    Given the agent started a backup
    And the backup has backed up 10 of 100 bytes
    And the agent's sync with its hub ran
    When the agent's clock moves on 2 seconds and the backup has backed up 20 of 100 bytes
    And the agent's sync with its hub runs
    Then the hub shows the agent's backup at 10 of 100 bytes
    When the agent's clock moves on 3 seconds
    And the agent's sync with its hub runs
    Then the hub shows the agent's backup at 20 of 100 bytes

  Scenario: A progress the hub missed reaches it once the machine reconnects, though it hasn't moved since
    Given the agent started a backup
    And the backup has backed up 40 of 100 bytes
    And the hub misses the agent's next progress, lost with its connection
    When the agent's sync with its hub runs
    Then the hub shows no progress of the agent
    When the agent's clock moves on 5 seconds
    And the agent reconnects to its hub
    Then the hub shows the agent's backup at 40 of 100 bytes

  Scenario: A repository whose scheduled prunes were skipped three times in a row needs attention on the hub
    Given the agent maintains its repository "nas", pruned on a schedule
    And the agent skipped the last 3 scheduled prunes of "nas", the last as backups to it were running
    When the agent's sync with its hub runs
    Then the hub shows the agent's repository "nas" needing attention: its scheduled prunes were skipped in a row, the last as backups to it were running
    And the hub shows the agent's plans "photos" and "documents", in that order

  Scenario: A prune of the repository ends its skips in a row, so the hub no longer shows it needing attention and the plans go as a release before this one sent them
    Given the agent maintains its repository "nas", pruned on a schedule
    And the agent skipped the last 3 scheduled prunes of "nas", the last as backups to it were running
    When the agent's sync with its hub runs
    Then the hub shows the agent's repository "nas" needing attention: its scheduled prunes were skipped in a row, the last as backups to it were running
    When the agent prunes "nas"
    And the agent's sync with its hub runs
    Then the hub shows no repository of the agent needing attention
    And the agent's snapshot of its plans holds only what a release before this one sent

  Scenario: A hub before this release reads a machine's plans past its repositories skipped in a row
    Given the agent maintains its repository "nas", pruned on a schedule
    And the agent skipped the last 3 scheduled prunes of "nas", the last as backups to it were running
    When the agent's sync with its hub runs
    Then a hub before this release reads the agent's plans "photos" and "documents" from its snapshot

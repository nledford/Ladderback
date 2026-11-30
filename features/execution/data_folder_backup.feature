Feature: A consistent database in every backup of the data folder
  A plan whose sources hold Ladderback's data folder would otherwise back up
  the database as the daemon writes it, `ladderback.db` with its write-ahead
  log and shared-memory file, which may not open once restored. So a backup
  that walks the data folder takes a fresh copy of the database at its
  start, by the daily copy's own routine, in place of `ladderback.db.daily`,
  and every backup leaves the live database out. A fresh copy that can't be
  taken leaves the last daily copy as it was, which the snapshot holds
  instead, and the backup warns. A backup of any other folder takes no copy.
  This holds on every machine, a hub or not (decision 192). Times here are
  written with their offset from UTC.

  @e2e
  Scenario: A backup of the data folder holds a copy of the database taken at its start
    Given Ladderback is serving on loopback with the plan "home"
    And the plan's source is Ladderback's data folder
    When the daemon has finished 1 backup of the plan "home"
    Then the history page shows the operation succeeded
    And the backup's snapshot holds a copy of the database taken at its start
    And the backup's snapshot holds no live database, write-ahead log or shared-memory file

  Scenario: A backup of a folder that holds the data folder takes a fresh copy before it begins
    Given the daemon's clock reads "2026-06-10 09:00+00:00"
    And the daily copy was taken at "2026-06-09 12:00+00:00"
    And Ladderback's data folder is "/Users/demo/Library/Application Support/Ladderback"
    And the plan "home" has the sources "/Users/demo"
    When the daemon backs up the plan "home"
    Then the daily copy was taken at "2026-06-10 09:00+00:00"
    And the copy was taken before the backup began
    And the operation ends as succeeded

  Scenario: A fresh copy that can't be taken leaves the last daily copy, and the backup warns
    Given the daemon's clock reads "2026-06-10 09:00+00:00"
    And the daily copy was taken at "2026-06-09 12:00+00:00"
    And Ladderback's data folder is "/Users/demo/Library/Application Support/Ladderback"
    And the plan "home" has the sources "/Users/demo"
    And the database is unavailable
    When the daemon backs up the plan "home"
    Then no daily copy was taken
    And the operation ends as succeeded with warnings
    And the operation has a "database-copy-not-taken" warning

  Scenario: A backup of another folder takes no copy of the database
    Given the daemon's clock reads "2026-06-10 09:00+00:00"
    And the daily copy was taken at "2026-06-09 12:00+00:00"
    And Ladderback's data folder is "/Users/demo/Library/Application Support/Ladderback"
    And the plan "home" has the sources "/Users/demo/Pictures" and "/Users/demo/Documents"
    When the daemon backs up the plan "home"
    Then no daily copy was taken
    And the operation ends as succeeded

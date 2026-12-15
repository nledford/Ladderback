Feature: Going back to an earlier release after an update
  An update that adds a migration is a one-way door: the release before it
  refuses the operation log the update migrated, and every scheduled backup
  stops. So before Ladderback applies a migration, it keeps a copy of the
  operation log as it was, `ladderback.db.pre-update-<migration>` beside it,
  named for the last migration it holds, and keeps the last two such copies
  (§9; #1474). A release that refuses a log a newer one wrote names the
  newest of those copies it can read, and the steps that put it back: stop
  Ladderback, move the log aside, and rename the copy to the log's name.
  The history since the update is lost; the backups aren't.

  # A release before this one left the log at this build's last migration
  # but one, as the step builds it from this build's own migrations.
  @e2e
  Scenario: An update keeps a copy of the operation log as it was before it migrates it
    Given Ladderback is serving on loopback with the plan "home"
    And the daemon is killed
    And the operation log is as the release before this one left it, one migration behind this build
    When Ladderback is started again on the same folders
    Then the data folder keeps a copy of the operation log named for that migration, which holds it
    And the operation log in use holds this build's last migration

  # The older release is simulated as this build meeting a log that holds a
  # migration it doesn't ship, beside the copy the newer release kept.
  @e2e
  Scenario: An earlier release refuses a log a newer one migrated, names the copy from before the update, and starts again from it
    Given Ladderback is serving on loopback with the plan "home"
    And the daemon ran a backup of the plan "home"
    And the daemon is killed
    And a newer Ladderback updated the operation log, keeping its copy from before the update, and logged a backup since
    When Ladderback is asked to serve
    Then Ladderback refuses to start, naming the copy from before the update and how to put it back
    When the copy from before the update is put back as the refusal says
    And Ladderback is started again on the same folders
    Then the history shows the backup from before the update, and not the one logged since

Feature: Each run's own log
  The lines a running operation writes to the daemon's log are also kept for
  that operation, on its machine, masked as the daemon's log masks them (I4),
  numbered within the run from 1 (§16, decision 204, points 1 to 3). A run
  keeps at most 5,000 lines: past them the newest replace the oldest, and the
  run counts the lines it let go. A run's lines are kept for 30 days after it
  ends, and the machine keeps at most 50 MB of runs' lines in all, letting go
  of the oldest runs' lines first. An operation's page reads its lines a page
  at a time, newest first, and older ones below a line's number.

  Rule: A run keeps its own lines, within the caps

    Scenario: A run's lines are its own, numbered from 1, newest first
      Given an operation that is running
      When its run writes "starting", "reading the index" and "done", in that order
      Then its log lists "done", "reading the index" and "starting", numbered 3, 2 and 1
      And another run's log holds none of them

    Scenario: Past 5,000 lines, the newest replace the oldest, and the run counts those it let go
      Given an operation that is running
      When its run writes 5013 lines, numbered from 1
      Then its log keeps 5000 lines, from line 14 to line 5013, and says 13 were let go

    Scenario: A run's lines are kept for 30 days after it ends, then they are gone
      Given an operation that has ended
      And its run has written "starting", "a file changed" and "done", in that order
      When 30 days have passed since it ended
      Then its log still lists its 3 lines
      When 30 days and 1 second have passed since it ended
      Then its log says its lines are gone

    Scenario: Past 50 MB of runs' lines in all, the oldest run's lines go first
      When 3 runs, one after the other, each write 4100 lines of 4 KiB
      Then the first run's lines are gone, and the 2 newer runs' lines are kept

  # Decision 204's first scenario.
  @e2e
  Rule: A machine's failed backup shows its own log on the machine

    Scenario: A failed backup's log lists its lines newest first, and older ones below a line's number
      Given Ladderback is serving on loopback with the plan "home"
      And the plan's repository folder is gone
      When the daemon has finished 1 backup of the plan "home"
      Then the history page shows the operation failed
      And the operation's log lists its lines newest first, the newest saying it ended
      And the operation's older lines are read below the newest line's number

  @e2e
  Rule: A run's lines are masked as the daemon's log masks them (I4)

    Scenario: A repository's secret a run's line quotes is masked in the run's log
      Given Ladderback is serving on loopback with the plan "home", its repository an rclone location whose connection string holds the secret "CANARY-run-log-secret"
      When the daemon has finished 1 backup of the plan "home"
      Then the operation's log holds a line saying "rclone output: rclone was asked to serve", with "secret_access_key=***" in it
      And no line of the operation's log holds "CANARY-run-log-secret"

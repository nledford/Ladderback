Feature: A scheduled prune waits for backups, and is skipped when its next one comes first
  A prune, or a check that reads data, that a repository's own schedule
  starts waits while backups to the repository run: while the hub holds
  it, as another machine backs up there, or while this machine backs up
  there itself. Any scheduled run waits while another maintenance run of
  the repository goes on, and a prune waits while a scheduled check of the
  repository waits or is queued. A check skipped holds nothing, so the
  prune may then run with no check before it. A run waits before it takes
  its place in the maintenance queue, so nothing is in the operation log
  while it waits, and it looks again every 30 seconds without opening the
  repository again. A run that waits for its turn under the maintenance
  limit is in the operation log as queued, where a person sees it and may
  cancel it, and looks again at its turn: backups to the repository that
  hold it then skip it, its queued row leaving the log for the skipped
  runs, rather than failing it or running beside them; a person's cancel
  that lands before then ends it canceled. After each wait the run reads
  the configuration again: it ends, with no skip, once its schedule is
  gone or its repository is no longer maintained here, and runs with what
  its entry says then. One its next occurrence finds still waiting is
  skipped, and the skip is recorded with why, as is one still scheduled
  here that a stop or a restart of the daemon cuts off; operations stay
  what ran (decision 184, points 5 and 6; #974, #1808, #1809, #1810,
  #1907).

  Scenario: A scheduled prune the hub holds waits, then runs once the other machine's backup ends
    Given the repository "nas" is maintained here, pruned on its schedule
    And this machine is paired with a hub and holds the lease on the repository "nas"
    And the hub holds prunes of the repository "nas", as another machine backs up to it
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    Then the scheduled prune of the repository "nas" waits, with nothing in the operation log
    When the hub stops holding prunes of the repository "nas"
    And 30 seconds pass on this machine's clock
    Then the scheduled prune of the repository "nas" ran, recorded with the trigger "schedule"
    And the repository "nas" was opened once
    And no skipped run of the repository "nas" is recorded

  Scenario: A scheduled prune still held when its next one is due is skipped, and the skip recorded
    Given the repository "nas" is maintained here, pruned on its schedule
    And this machine is paired with a hub and holds the lease on the repository "nas"
    And the hub holds prunes of the repository "nas", as another machine backs up to it
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 1 day passes on this machine's clock
    Then the scheduled prune of the repository "nas" was skipped
    And its skip is recorded, due when it came due, skipped 1 day later, because "held-by-backups"
    And the operation log holds no run of the repository "nas"
    And the repository "nas" was opened once

  Scenario: A waiting prune whose schedule is removed ends at its next look, with no skip
    Given the repository "nas" is maintained here, pruned on its schedule
    And this machine is paired with a hub and holds the lease on the repository "nas"
    And the hub holds prunes of the repository "nas", as another machine backs up to it
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    And the prune schedule of the repository "nas" is removed while its run waits
    And 30 seconds pass on this machine's clock
    Then the scheduled prune of the repository "nas" ended, as it is no longer scheduled here
    And no skipped run of the repository "nas" is recorded
    And the operation log holds no run of the repository "nas"

  Scenario: A waiting prune of a repository no longer maintained here ends at its next look, with no skip
    Given the repository "nas" is maintained here, pruned on its schedule
    And this machine is backing up to the repository "nas"
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    And the repository "nas" is maintained by the hub from now, while its run waits
    And 30 seconds pass on this machine's clock
    Then the scheduled prune of the repository "nas" ended, as it is no longer scheduled here
    And no skipped run of the repository "nas" is recorded

  Scenario: A prune that waited keeps what it marks for the keep-delete its entry says when it runs
    Given the repository "nas" is maintained here, pruned on its schedule keeping what it marks for "8d"
    And this machine is backing up to the repository "nas"
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    And the prune of the repository "nas" is set to keep what it marks for "10d" while its run waits
    And this machine's backup to the repository "nas" ends
    And 30 seconds pass on this machine's clock
    Then the scheduled prune of the repository "nas" ran, recorded with the trigger "schedule"
    And the prune kept what it marked for 10 days

  Scenario: A check that waited reads what its entry says when it runs
    Given the repository "nas" is maintained here, its scheduled check reading "5%"
    And this machine is backing up to the repository "nas"
    When the scheduled check of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    And the check of the repository "nas" is set to read "all" while its run waits
    And this machine's backup to the repository "nas" ends
    And 30 seconds pass on this machine's clock
    Then the scheduled check of the repository "nas" ran, recorded with the trigger "schedule"
    And the check read "all"

  Scenario: A waiting check set to read the structure only stops waiting for backups at its next look
    Given the repository "nas" is maintained here, its scheduled check reading "5%"
    And this machine is backing up to the repository "nas"
    When the scheduled check of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    And the check of the repository "nas" is set to read "structure" while its run waits
    And 30 seconds pass on this machine's clock
    Then the scheduled check of the repository "nas" ran, recorded with the trigger "schedule"
    And the check read "structure"

  Scenario: This machine's own backup to the repository holds its scheduled prune
    Given the repository "nas" is maintained here, pruned on its schedule
    And this machine is backing up to the repository "nas"
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    Then the scheduled prune of the repository "nas" waits, with nothing in the operation log
    When this machine's backup to the repository "nas" ends
    And 30 seconds pass on this machine's clock
    Then the scheduled prune of the repository "nas" ran, recorded with the trigger "schedule"

  Scenario: A scheduled check that reads data waits for this machine's backup
    Given the repository "nas" is maintained here, its scheduled check reading "5%"
    And this machine is backing up to the repository "nas"
    When the scheduled check of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    Then the scheduled check of the repository "nas" waits, with nothing in the operation log
    When this machine's backup to the repository "nas" ends
    And 30 seconds pass on this machine's clock
    Then the scheduled check of the repository "nas" ran, recorded with the trigger "schedule"

  Scenario: A scheduled check of the structure only doesn't wait for backups
    Given the repository "nas" is maintained here, its scheduled check reading "structure"
    And this machine is backing up to the repository "nas"
    When the scheduled check of the repository "nas" comes due, its next one due in 1 day
    And 1 second passes on this machine's clock
    Then the scheduled check of the repository "nas" ran, recorded with the trigger "schedule"

  Scenario: A scheduled prune waits for another maintenance run of the repository, then runs
    Given the repository "nas" is maintained here, pruned on its schedule
    And another maintenance run of the repository "nas" is going
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    Then the scheduled prune of the repository "nas" waits, with nothing in the operation log
    When the other maintenance run of the repository "nas" ends
    And 30 seconds pass on this machine's clock
    Then the scheduled prune of the repository "nas" ran, recorded with the trigger "schedule"

  Scenario: A scheduled prune another maintenance run outlasts is skipped as a run going
    Given the repository "nas" is maintained here, pruned on its schedule
    And another maintenance run of the repository "nas" is going
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 1 day passes on this machine's clock
    Then the scheduled prune of the repository "nas" was skipped
    And its skip is recorded, due when it came due, skipped 1 day later, because "run-going"

  Scenario: A scheduled prune waits while a scheduled check of the repository waits, then runs after it
    Given the repository "nas" is maintained here, its scheduled check reading "5%"
    And the repository "nas" is maintained here, pruned on its schedule
    And this machine is backing up to the repository "nas"
    When the scheduled check of the repository "nas" comes due, its next one due in 1 day
    And 1 hour passes on this machine's clock
    And 15 seconds pass on this machine's clock
    And the scheduled prune of the repository "nas" comes due too, its next one due in 1 day
    And 29 minutes pass on this machine's clock
    And 45 seconds pass on this machine's clock
    And this machine's backup to the repository "nas" ends
    And 15 seconds pass on this machine's clock
    Then the scheduled prune of the repository "nas" waits while its scheduled check waits
    When 15 seconds pass on this machine's clock
    Then the scheduled check of the repository "nas" ran, recorded with the trigger "schedule"
    When 15 seconds pass on this machine's clock
    Then the scheduled check of the repository "nas" ran before its scheduled prune
    And no skipped run of the repository "nas" is recorded

  Scenario: A scheduled prune no longer waits for a check whose schedule is removed
    Given the repository "nas" is maintained here, its scheduled check reading "5%"
    And the repository "nas" is maintained here, pruned on its schedule
    And this machine is backing up to the repository "nas"
    When the scheduled check of the repository "nas" comes due, its next one due in 1 day
    And 1 hour passes on this machine's clock
    And 15 seconds pass on this machine's clock
    And the scheduled prune of the repository "nas" comes due too, its next one due in 1 day
    And 29 minutes pass on this machine's clock
    And 45 seconds pass on this machine's clock
    And this machine's backup to the repository "nas" ends
    And 15 seconds pass on this machine's clock
    Then the scheduled prune of the repository "nas" waits while its scheduled check waits
    When the check schedule of the repository "nas" is removed while its run waits
    And 15 seconds pass on this machine's clock
    Then the scheduled check of the repository "nas" ended, as it is no longer scheduled here
    When 15 seconds pass on this machine's clock
    Then only the scheduled prune of the repository "nas" ran
    And no skipped run of the repository "nas" is recorded

  Scenario: A scheduled prune that comes due with a check of the repository waits for it, even when its task goes on first
    Given the repository "nas" is maintained here, its scheduled check reading "5%"
    And the repository "nas" is maintained here, pruned on its schedule
    When the scheduled check and prune of the repository "nas" come due at once, the prune's task going first
    And 30 seconds pass on this machine's clock
    Then the scheduled check of the repository "nas" ran before its scheduled prune
    And no skipped run of the repository "nas" is recorded

  Scenario: A scheduled prune doesn't wait for a check of another repository
    Given the repository "nas" is maintained here, pruned on its schedule
    And a scheduled check of another repository waits
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 1 second passes on this machine's clock
    Then the scheduled prune of the repository "nas" ran, recorded with the trigger "schedule"

  Scenario: A skip is recorded with what held the run last
    Given the repository "nas" is maintained here, pruned on its schedule
    And this machine is backing up to the repository "nas"
    And another maintenance run of the repository "nas" is going
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    And this machine's backup to the repository "nas" ends
    And 1 day passes on this machine's clock
    Then the scheduled prune of the repository "nas" was skipped
    And its skip is recorded, due when it came due, skipped 1 day later, because "run-going"

  Scenario: A scheduled prune keeps what it marks for its entry's keep-delete
    Given the repository "nas" is maintained here, pruned on its schedule keeping what it marks for "8d"
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 1 second passes on this machine's clock
    Then the scheduled prune of the repository "nas" ran, recorded with the trigger "schedule"
    And the prune kept what it marked for 8 days
    When a person prunes the repository "nas"
    Then the person's prune kept what it marked for the default 6 days

  Scenario: A machine whose data folder was copied doesn't prune on schedule
    Given the repository "nas" is maintained here, pruned on its schedule
    And this machine's data folder was copied from another computer
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 1 second passes on this machine's clock
    Then the scheduled prune of the repository "nas" was refused, as the data folder was copied
    And the operation log holds no run of the repository "nas"
    And no skipped run of the repository "nas" is recorded

  Scenario: A paired machine with no live lease doesn't prune on schedule
    Given the repository "nas" is maintained here, pruned on its schedule
    And this machine is paired with a hub and holds no lease on the repository "nas"
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 1 second passes on this machine's clock
    Then the scheduled prune of the repository "nas" was refused, as this machine holds no lease on it
    And the operation log holds no run of the repository "nas"
    And no skipped run of the repository "nas" is recorded

  # #2398: a refusal while restic writes isn't a passing hold, and lasts
  # until restic stops, so it is in the operation history with its code,
  # as a queued prune refused at its turn is (#2391), never only logged. The
  # repository needs attention for it too (restic_writing_attention.feature).
  Scenario: A scheduled prune of a repository restic is writing to is refused, and the refusal is in the operation history
    Given the repository "nas" is maintained here, pruned on its schedule
    And restic holds a lock on the repository "nas"
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 1 second passes on this machine's clock
    Then the scheduled prune of the repository "nas" is in the operation history, failed with the code "maintenance-restic-active"
    And the repository "nas" wasn't pruned
    And no skipped run of the repository "nas" is recorded

  # #2398: restic may start while the prune waits; the slot judges it again
  # once the turn comes, and that refusal is in the history all the same.
  Scenario: A scheduled prune that waited for a backup and finds restic writing at its turn is in the operation history as refused
    Given the repository "nas" is maintained here, pruned on its schedule
    And this machine is backing up to the repository "nas"
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    And restic takes a lock on the repository "nas"
    And this machine's backup to the repository "nas" ends
    And 30 seconds pass on this machine's clock
    Then the scheduled prune of the repository "nas" is in the operation history, failed with the code "maintenance-restic-active"
    And the repository "nas" wasn't pruned
    And no skipped run of the repository "nas" is recorded

  Scenario: A prune a person starts isn't held by this machine's own backup
    Given the repository "nas" is maintained here, pruned on its schedule
    And this machine is backing up to the repository "nas"
    When a person prunes the repository "nas"
    Then the person's prune kept what it marked for the default 6 days

  Scenario: A skip the store can't keep is told, and the run is skipped all the same
    Given the repository "nas" is maintained here, pruned on its schedule
    And another maintenance run of the repository "nas" is going
    And the schedule store refuses to keep skipped runs
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 1 day passes on this machine's clock
    Then the skip of the scheduled prune couldn't be kept, and the store's refusal is told
    And the operation log holds no run of the repository "nas"

  Scenario: A run that waited and comes to take its place while the daemon waits to restart is skipped, cut off by the restart
    Given the repository "nas" is maintained here, pruned on its schedule
    And this machine is backing up to the repository "nas"
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    And the daemon comes to wait to restart
    And this machine's backup to the repository "nas" ends
    And 30 seconds pass on this machine's clock
    Then the scheduled prune of the repository "nas" was skipped
    And its skip is recorded, due when it came due, skipped 630 seconds later, because "restart"
    And the operation log holds no run of the repository "nas"

  Scenario: A stop of the daemon while a scheduled prune waits for backups records it as skipped, cut off by the restart
    Given the repository "nas" is maintained here, pruned on its schedule
    And this machine is backing up to the repository "nas"
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    And the daemon stops
    Then the scheduled prune of the repository "nas" was skipped
    And its skip is recorded, due when it came due, skipped 10 minutes later, because "restart"
    And the operation log holds no run of the repository "nas"

  Scenario: A stop of the daemon while a scheduled prune waits for its turn records it as skipped, cut off by the restart
    Given the repository "nas" is maintained here, pruned on its schedule
    And another repository's maintenance run is going, so a run of "nas" waits for its turn
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    And the daemon stops
    Then the scheduled prune of the repository "nas" was skipped
    And its skip is recorded, due when it came due, skipped 10 minutes later, because "restart"
    And the operation log holds no run of the repository "nas"

  Scenario: A stop of the daemon as a scheduled prune takes its place in the queue records it as skipped, its queued row gone
    Given the repository "nas" is maintained here, pruned on its schedule
    And another repository's maintenance run is going, so a run of "nas" waits for its turn
    And the operation log stops answering once it stores a row
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    Then the scheduled prune of the repository "nas" waits for its turn, queued in the operation log
    When 10 minutes pass on this machine's clock
    And the daemon stops
    Then the scheduled prune of the repository "nas" was skipped
    And its skip is recorded, due when it came due, skipped 10 minutes later, because "restart"
    And the operation log holds no run of the repository "nas"

  Scenario: A stop of the daemon as a scheduled prune reads the configuration at its turn records it as skipped, its queued row gone
    Given the repository "nas" is maintained here, pruned on its schedule
    And another repository's maintenance run is going, so a run of "nas" waits for its turn
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    Then the scheduled prune of the repository "nas" waits for its turn, queued in the operation log
    When the configuration stops answering once it is read
    And the other repository's maintenance run ends
    Then the scheduled prune of the repository "nas" is held reading the configuration at its turn
    When the daemon stops
    Then the scheduled prune of the repository "nas" was skipped
    And its skip is recorded, due when it came due, skipped 10 minutes later, because "restart"
    And the operation log holds no run of the repository "nas"

  Scenario: A stop of the daemon after a scheduled prune ran records no skip
    Given the repository "nas" is maintained here, pruned on its schedule
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 1 second passes on this machine's clock
    And the daemon stops
    Then the scheduled prune of the repository "nas" ran, recorded with the trigger "schedule"
    And no skipped run of the repository "nas" is recorded

  Scenario: A stop of the daemon while a scheduled prune that waited for its turn runs records no skip
    Given the repository "nas" is maintained here, pruned on its schedule
    And another repository's maintenance run is going, so a run of "nas" waits for its turn
    And the engine stops answering once it is asked to prune
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    Then the scheduled prune of the repository "nas" waits for its turn, queued in the operation log
    When the other repository's maintenance run ends
    Then the scheduled prune of the repository "nas" is held running at its turn
    When the daemon stops
    Then no skipped run of the repository "nas" is recorded
    And the scheduled prune of the repository "nas" is left in the operation log as running, for the next start to end

  Scenario: A stop of the daemon once a waiting prune's schedule is removed records no skip
    Given the repository "nas" is maintained here, pruned on its schedule
    And this machine is backing up to the repository "nas"
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    And the prune schedule of the repository "nas" is removed while its run waits
    And the daemon stops
    Then no skipped run of the repository "nas" is recorded
    And the operation log holds no run of the repository "nas"

  Scenario: A stop of the daemon once the schedule of a prune waiting for its turn is removed records no skip, its queued row gone
    Given the repository "nas" is maintained here, pruned on its schedule
    And another repository's maintenance run is going, so a run of "nas" waits for its turn
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    Then the scheduled prune of the repository "nas" waits for its turn, queued in the operation log
    When the prune schedule of the repository "nas" is removed while its run waits
    And the daemon stops
    Then no skipped run of the repository "nas" is recorded
    And the operation log holds no run of the repository "nas"

  Scenario: A scheduled prune waiting for its turn is in the operation log as queued
    Given the repository "nas" is maintained here, pruned on its schedule
    And another repository's maintenance run is going, so a run of "nas" waits for its turn
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    Then the scheduled prune of the repository "nas" waits for its turn, queued in the operation log
    When the other repository's maintenance run ends
    And 1 second passes on this machine's clock
    Then the scheduled prune of the repository "nas" ran, recorded with the trigger "schedule"

  Scenario: A scheduled prune whose turn comes while this machine backs up to the repository is skipped, leaving the operation log
    Given the repository "nas" is maintained here, pruned on its schedule
    And another repository's maintenance run is going, so a run of "nas" waits for its turn
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    And this machine starts backing up to the repository "nas"
    And the other repository's maintenance run ends
    And 1 second passes on this machine's clock
    Then the scheduled prune of the repository "nas" was skipped
    And its skip is recorded, due when it came due, skipped 10 minutes later, because "held-by-backups"
    And the operation log holds no run of the repository "nas"
    And live pages are told its queued row left the operation log

  Scenario: A person cancels a scheduled prune waiting for its turn, and no skip is recorded
    Given the repository "nas" is maintained here, pruned on its schedule
    And another repository's maintenance run is going, so a run of "nas" waits for its turn
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    And a person cancels the scheduled prune waiting for its turn
    Then the scheduled prune of the repository "nas" ended as canceled, with no skip

  Scenario: A person's cancel that lands as a scheduled prune reads the configuration at its turn ends it canceled, with no skip
    Given the repository "nas" is maintained here, pruned on its schedule
    And another repository's maintenance run is going, so a run of "nas" waits for its turn
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    Then the scheduled prune of the repository "nas" waits for its turn, queued in the operation log
    When this machine starts backing up to the repository "nas"
    And the configuration stops answering once it is read
    And the other repository's maintenance run ends
    Then the scheduled prune of the repository "nas" is held reading the configuration at its turn
    When a person cancels the scheduled prune waiting for its turn
    And the configuration answers again
    Then the scheduled prune of the repository "nas" ended as canceled, with no skip
    And live pages are told of no row leaving the operation log

  Scenario: A person's cancel that lands as a prune whose schedule is removed reads the configuration at its turn ends it canceled
    Given the repository "nas" is maintained here, pruned on its schedule
    And another repository's maintenance run is going, so a run of "nas" waits for its turn
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    Then the scheduled prune of the repository "nas" waits for its turn, queued in the operation log
    When the prune schedule of the repository "nas" is removed while its run waits
    And the configuration stops answering once it is read
    And the other repository's maintenance run ends
    Then the scheduled prune of the repository "nas" is held reading the configuration at its turn
    When a person cancels the scheduled prune waiting for its turn
    And the configuration answers again
    Then the scheduled prune of the repository "nas" ended as canceled, with no skip
    And live pages are told of no row leaving the operation log

  Scenario: A hold the hub takes while a scheduled prune waits for its turn skips it at its turn, not as a failure
    Given the repository "nas" is maintained here, pruned on its schedule
    And this machine is paired with a hub and holds the lease on the repository "nas"
    And another repository's maintenance run is going, so a run of "nas" waits for its turn
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    And the hub comes to hold prunes of the repository "nas", as another machine backs up to it
    And the other repository's maintenance run ends
    And 1 second passes on this machine's clock
    Then the scheduled prune of the repository "nas" was skipped
    And its skip is recorded, due when it came due, skipped 10 minutes later, because "held-by-backups"
    And the operation log holds no run of the repository "nas"

  Scenario: A check set to read data while it waits for its turn is skipped at its turn while this machine backs up
    Given the repository "nas" is maintained here, its scheduled check reading "structure"
    And another repository's maintenance run is going, so a run of "nas" waits for its turn
    When the scheduled check of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    And the check of the repository "nas" is set to read "5%" while its run waits
    And this machine starts backing up to the repository "nas"
    And the other repository's maintenance run ends
    And 1 second passes on this machine's clock
    Then the scheduled check of the repository "nas" was skipped
    And its skip is recorded, due when it came due, skipped 10 minutes later, because "held-by-backups"
    And the operation log holds no run of the repository "nas"

  Scenario: A check set to read the structure only while it waits for its turn runs at its turn beside this machine's backup
    Given the repository "nas" is maintained here, its scheduled check reading "5%"
    And another repository's maintenance run is going, so a run of "nas" waits for its turn
    When the scheduled check of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    And the check of the repository "nas" is set to read "structure" while its run waits
    And this machine starts backing up to the repository "nas"
    And the other repository's maintenance run ends
    And 1 second passes on this machine's clock
    Then the scheduled check of the repository "nas" ran, recorded with the trigger "schedule"
    And the check read "structure"

  Scenario: A prune whose schedule is removed while it waits for its turn ends at its turn, with no skip
    Given the repository "nas" is maintained here, pruned on its schedule
    And another repository's maintenance run is going, so a run of "nas" waits for its turn
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    And the prune schedule of the repository "nas" is removed while its run waits
    And the other repository's maintenance run ends
    And 1 second passes on this machine's clock
    Then the scheduled prune of the repository "nas" ended, as it is no longer scheduled here
    And no skipped run of the repository "nas" is recorded
    And the operation log holds no run of the repository "nas"
    And live pages are told its queued row left the operation log

  Scenario: A prune whose repository comes to be maintained by the hub while it waits for its turn ends at its turn, with no skip
    Given the repository "nas" is maintained here, pruned on its schedule
    And another repository's maintenance run is going, so a run of "nas" waits for its turn
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    And the repository "nas" is maintained by the hub from now, while its run waits
    And the other repository's maintenance run ends
    And 1 second passes on this machine's clock
    Then the scheduled prune of the repository "nas" ended, as it is no longer scheduled here
    And no skipped run of the repository "nas" is recorded
    And the operation log holds no run of the repository "nas"
    And live pages are told its queued row left the operation log

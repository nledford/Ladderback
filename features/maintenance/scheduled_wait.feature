Feature: A scheduled prune waits for backups, and is skipped when its next one comes first
  A prune, or a check that reads data, that a repository's own schedule
  starts waits while backups to the repository run: while the hub holds
  it, as another machine backs up there, or while this machine backs up
  there itself. Any scheduled run waits while another maintenance run of
  the repository goes on. It waits before it takes its place in the
  maintenance queue, so nothing is in the operation log while it waits,
  and it looks again every 30 seconds without opening the repository
  again. One its next occurrence finds still waiting is skipped, and the
  skip is recorded with why, unless the run is no longer scheduled here by
  then; operations stay what ran (decision 184, points 5 and 6; #974).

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

  Scenario: A waiting prune whose schedule is removed records no skip
    Given the repository "nas" is maintained here, pruned on its schedule
    And this machine is paired with a hub and holds the lease on the repository "nas"
    And the hub holds prunes of the repository "nas", as another machine backs up to it
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    And the prune schedule of the repository "nas" is removed while its run waits
    And 1 day passes on this machine's clock
    Then the scheduled prune of the repository "nas" was skipped
    And no skipped run of the repository "nas" is recorded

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

  Scenario: A run that waited doesn't take its place while the daemon waits to restart
    Given the repository "nas" is maintained here, pruned on its schedule
    And this machine is backing up to the repository "nas"
    When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
    And 10 minutes pass on this machine's clock
    And the daemon comes to wait to restart
    And this machine's backup to the repository "nas" ends
    And 30 seconds pass on this machine's clock
    Then the scheduled prune of the repository "nas" didn't take its place, as the daemon waits to restart

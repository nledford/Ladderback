Feature: The tray's state
  The tray shows how this machine's backups stand at a glance. Its state
  has three independent parts: its scope, what it covers; its activity,
  what Ladderback does now; and its outcome, the most urgent result that
  needs the person, the first that holds of Can't read Ladderback, Failed,
  Needs attention, Warnings and Nothing set up yet, or none. The tray reads
  Ladderback's status; Ladderback's events only tell it when to read again,
  so a missed event can't leave it wrong past the next read. When
  Ladderback doesn't answer, the data folder's lock tells why
  (decision 242).

  Rule: The tray covers this machine

    Scenario: The tray's scope is this machine
      Given Ladderback has a plan "home" whose state is OK
      When the tray starts
      Then the tray's scope is this machine

  Rule: The activity is what Ladderback does now

    Scenario: The tray is idle with nothing queued or running
      Given Ladderback has a plan "home" whose state is OK
      When the tray starts
      Then the tray's activity is idle

    Scenario: A queued backup makes the tray wait
      Given Ladderback has a plan "home" whose state is OK
      And a backup is queued
      When the tray starts
      Then the tray's activity is waiting for a backup

    Scenario: A queued check makes the tray wait
      Given Ladderback has a plan "home" whose state is OK
      And a check is queued
      When the tray starts
      Then the tray's activity is waiting for maintenance

    Scenario: The tray shows a running backup's progress once it reports it
      Given Ladderback has a plan "home" whose state is OK
      And a backup is running
      When the tray starts
      Then the tray's activity is running a backup, with no progress yet
      When the backup reports 40 of 100 done
      Then the tray's activity is running a backup, 40 of 100 done
      And the tray read Ladderback's status 1 time

    Scenario: The tray shows a running backup's progress in bytes when it counts bytes
      Given Ladderback has a plan "home" whose state is OK
      And a backup is running
      When the tray starts
      And the backup reports 400 of 1000 bytes done
      Then the tray's activity is running a backup, 400 of 1000 bytes done

    Scenario: The tray shows a running prune as maintenance
      Given Ladderback has a plan "home" whose state is OK
      And a prune is running
      When the tray starts
      Then the tray's activity is running maintenance, with no progress yet

    Scenario: A running restore shows in the tray
      Given Ladderback has a plan "home" whose state is OK
      And a restore is running
      When the tray starts
      Then the tray's activity is running a restore, with no progress yet

    Scenario: A download is its browser's to show, not the tray's
      Given Ladderback has a plan "home" whose state is OK
      And a download is running
      When the tray starts
      Then the tray's activity is idle

  Rule: The outcome is the most urgent result that needs the person

    Scenario: The tray says nothing is set up yet without plans
      Given Ladderback has no plans
      When the tray starts
      Then the tray's outcome is nothing set up yet

    Scenario: The tray needs nothing when no plan failed, is overdue or warned
      Given Ladderback has a plan "home" whose state is OK
      And Ladderback has a plan "photos" whose state is never run
      And Ladderback has a plan "music" whose state is no schedule
      When the tray starts
      Then the tray's outcome is none

    Scenario: The tray names the plans that failed
      Given Ladderback has a plan "home" whose state is failed
      And Ladderback has a plan "music" whose state is OK
      And Ladderback has a plan "photos" whose state is failed
      When the tray starts
      Then the tray's outcome is failed, for "home" and "photos"

    Scenario: The tray names the plans backed up with warnings
      Given Ladderback has a plan "home" whose state is backed up with warnings
      And Ladderback has a plan "photos" whose state is OK
      When the tray starts
      Then the tray's outcome is warnings, for "home"

    Scenario: The tray needs attention for Full Disk Access
      Given Ladderback has a plan "home" whose state is OK
      And Full Disk Access is missing
      When the tray starts
      Then the tray needs attention for:
        | Full Disk Access is missing |

    Scenario: The tray needs nothing when Full Disk Access is granted
      Given Ladderback has a plan "home" whose state is OK
      And Full Disk Access is granted
      When the tray starts
      Then the tray's outcome is none

    Scenario: The tray needs attention for a repository that can't be read
      Given Ladderback has a plan "home" whose state is OK
      And the repository "nas" can't be read
      When the tray starts
      Then the tray needs attention for:
        | the repository "nas" can't be read |

    Scenario: The tray needs attention for a repository that needs attention
      Given Ladderback has a plan "home" whose state is OK
      And the repository "nas" needs attention
      When the tray starts
      Then the tray needs attention for:
        | the repository "nas" needs attention |

    Scenario: The tray needs attention for skipped maintenance
      Given Ladderback has a plan "home" whose state is OK
      And the repository "nas" had its scheduled checks skipped three times in a row
      When the tray starts
      Then the tray needs attention for:
        | the repository "nas" had its scheduled checks skipped three times in a row |

    Scenario: A plan in a state the tray doesn't know still counts as a plan
      Given Ladderback has a plan "home" whose state the tray doesn't know
      When the tray starts
      Then the tray's outcome is none

    Scenario: The tray needs attention for an overdue plan
      Given Ladderback has a plan "home" whose state is overdue
      When the tray starts
      Then the tray needs attention for:
        | the plan "home" is overdue |

    Scenario: The tray lists every reason to need attention, most urgent first
      Given Ladderback has a plan "home" whose state is overdue
      And Ladderback has a plan "mail" whose state is backed up with warnings
      And the repository "nas" needs attention
      And the repository "usb" can't be read
      And Full Disk Access is missing
      When the tray starts
      Then the tray needs attention for:
        | Full Disk Access is missing          |
        | the repository "usb" can't be read   |
        | the repository "nas" needs attention |
        | the plan "home" is overdue           |

  Rule: The parts are independent, and the worst outcome wins

    Scenario: The tray runs a backup while the last run failed
      Given Ladderback has a plan "home" whose state is failed
      And a backup is running
      When the tray starts
      Then the tray's activity is running a backup, with no progress yet
      And the tray's outcome is failed, for "home"

    Scenario: The tray waits with warnings
      Given Ladderback has a plan "home" whose state is backed up with warnings
      And a backup is queued
      When the tray starts
      Then the tray's activity is waiting for a backup
      And the tray's outcome is warnings, for "home"

    Scenario: The tray picks failed over overdue
      Given Ladderback has a plan "home" whose state is overdue
      And Ladderback has a plan "photos" whose state is failed
      When the tray starts
      Then the tray's outcome is failed, for "photos"

  Rule: The status is the truth, read again on every event

    Scenario: The tray clears once a failed plan succeeds again
      Given Ladderback has a plan "home" whose state is failed
      And the tray has started
      When the plan "home" backs up and Ladderback says so
      Then the tray's outcome is none

    Scenario: The tray reads again when a plan comes due to be overdue
      Given Ladderback has a plan "home" whose state is OK
      And Ladderback's status changes on its own in 2 minutes
      And the tray has started
      When the plan "home" becomes overdue, with no event
      And the tray waits for what comes next
      Then the tray read Ladderback's status again 2 minutes after it started
      And the tray needs attention for:
        | the plan "home" is overdue |

    Scenario: The tray reads the status again five minutes after it last did, with no event
      Given Ladderback has no plans
      And the tray has started
      When the plan "home" is added, with no event
      And the tray waits for what comes next
      Then the tray read Ladderback's status again 5 minutes after it started
      And the tray's outcome is none

    Scenario: Adding the first plan stops Nothing set up yet at once
      Given Ladderback has no plans
      And the tray has started
      When the plan "home" is added, and Ladderback says so
      Then the tray's outcome is none
      And the tray's outcome changed 0 seconds after it started
      And the tray read Ladderback's status 2 times

    Scenario: The tray reads the status five minutes after its last read, not after it started
      Given Ladderback has a plan "home" whose state is OK
      And Ladderback's status changes on its own in 4 minutes
      And the tray has started
      When the tray waits for what comes next
      And the plan "home" fails, with no event
      And the tray waits for what comes next
      Then the tray read Ladderback's status again 9 minutes after it started
      And the tray's outcome is failed, for "home"

    Scenario: The tray reads again on progress from a run it didn't know of
      Given Ladderback has a plan "home" whose state is OK
      And the tray has started
      When a backup starts running, with no event
      And that backup reports 5 of 10 done
      Then the tray's activity is running a backup, 5 of 10 done

    Scenario: The tray reads again on progress from a backup it read as queued
      Given Ladderback has a plan "home" whose state is OK
      And a backup is queued
      And the tray has started
      When that backup starts running, with no event
      And that backup reports 5 of 10 done
      Then the tray's activity is running a backup, 5 of 10 done

    Scenario: The tray reads again on progress from a second run it didn't know of
      Given Ladderback has a plan "home" whose state is OK
      And a backup is running
      And the tray has started
      When a backup starts running, with no event
      And that backup reports 5 of 10 done
      Then the tray's activity is running 2 backups, the newest 5 of 10 done

    Scenario: The tray reconnects after a dropped stream and reads again
      Given Ladderback has a plan "home" whose state is OK
      And the tray has started
      When the events stream drops
      And the plan "home" fails, with no event
      And the tray waits for what comes next
      Then the tray tried to reach Ladderback again after 1 second
      And the tray's outcome is failed, for "home"

  Rule: When Ladderback doesn't answer, the tray says why

    Scenario: The tray says Ladderback is stopped, then reads it once it answers
      Given Ladderback has a plan "home" whose state is OK
      And the tray has started
      When Ladderback stops, freeing its data folder
      And the tray waits for what comes next
      Then the tray's outcome is can't read Ladderback, because it is stopped
      And the tray's activity is idle
      When Ladderback answers again
      And the tray waits for what comes next
      Then the tray's outcome is none
      And the tray tried to reach Ladderback again after 1 second, then 2 seconds

    Scenario: The tray backs off up to thirty seconds while Ladderback is stopped
      Given Ladderback is stopped
      When the tray starts
      And the tray waits for what comes next 7 times
      Then the tray tried to reach Ladderback again after 1 second, then 2 seconds, then 4 seconds, then 8 seconds, then 16 seconds, then 30 seconds, then 30 seconds

    Scenario: The tray says Ladderback is starting, then running but not answering on this machine
      Given Ladderback doesn't answer and its service took the data folder 10 seconds ago
      When the tray starts
      Then the tray's outcome is can't read Ladderback, because it is starting
      And the tray's state changes on its own in 50 seconds
      When the tray waits for what comes next until its outcome changes
      Then the tray's outcome is can't read Ladderback, because it is running but not answering on this machine
      And the tray's outcome changed 50 seconds after it started
      And the tray read the data folder's lock 1 time

    Scenario: The tray can't say since when Ladderback runs but doesn't answer when the lock has no time
      Given Ladderback doesn't answer and its service holds the data folder since a time the lock doesn't say
      When the tray starts
      Then the tray's outcome is can't read Ladderback, because it is running but not answering on this machine, since a time it can't tell

    Scenario: The tray names another program holding the data folder
      Given Ladderback doesn't answer and process 4242 holds the data folder
      When the tray starts
      Then the tray's outcome is can't read Ladderback, because process 4242 holds the data folder

    Scenario: The tray says another program holds the data folder when the lock names none
      Given Ladderback doesn't answer and a process the lock doesn't name holds the data folder
      When the tray starts
      Then the tray's outcome is can't read Ladderback, because another program holds the data folder

    Scenario: The tray says when the data folder's lock can't be read
      Given Ladderback doesn't answer and its data folder's lock can't be read
      When the tray starts
      Then the tray's outcome is can't read Ladderback, because the data folder's lock can't be read

    Scenario: The tray says when Ladderback's answer can't be read
      Given Ladderback has a plan "home" whose state is OK
      And Ladderback answers with a status the tray can't read
      When the tray starts
      Then the tray's outcome is can't read Ladderback, because its answer can't be read
      And the tray read the data folder's lock 0 times

    Scenario: The tray says this machine's programs have no access
      Given Ladderback has a plan "home" whose state is OK
      And Ladderback gives this machine's programs no access to Backups
      When the tray starts
      Then the tray's outcome is can't read Ladderback, because this machine's programs have no access
      And the tray read the data folder's lock 0 times

    Scenario: The tray reads the data folder's lock at most once a minute
      Given Ladderback is stopped
      When the tray starts
      And the tray waits for what comes next 6 times
      Then the tray read the data folder's lock 2 times

  Rule: The tray compares builds before it reads the status

    Scenario Outline: The tray reads a daemon of a build it reads
      Given the tray is build <tray>
      And Ladderback is build <daemon>
      And Ladderback has a plan "home" whose state is OK
      When the tray starts
      Then the tray's outcome is none

      Examples:
        | tray                | daemon                                            |
        | 0.6.0               | 0.6.0                                             |
        | 1.2.0               | 1.3.0                                             |
        | 1.2.3               | 1.2.0                                             |
        | 0.6.0+3f937cf       | 0.6.0+3f937cf0123456789abcdef0123456789abcdef0     |
        | 0.6.0+3f937cf.dirty | 0.6.0+3f937cf.dirty                               |

    Scenario Outline: The tray reads no status of a different build
      Given the tray is build <tray>
      And Ladderback is build <daemon>
      And Ladderback has a plan "home" whose state is failed
      When the tray starts
      Then the tray's outcome is can't read Ladderback, because it is <which>
      And the tray read Ladderback's status 0 times

      Examples:
        | tray                 | daemon               | which                               |
        | 0.6.0                | 0.5.0                | a different build, Ladderback older |
        | 0.5.0                | 0.6.0                | a different build, the tray older   |
        | 1.3.0                | 1.2.9                | a different build, Ladderback older |
        | 1.2.0                | 2.0.0                | a different build, the tray older   |
        | 0.6.0+3f937cf        | 0.6.0+1234567        | another build of its version        |
        | 0.6.0+3f937cf        | 0.6.0+3f937cf.dirty  | another build of its version        |
        | 0.6.0 with no commit | 0.6.0 with no commit | another build of its version        |
        | 0.7.0+3f937cf        | 0.6.0+1234567        | a different build, Ladderback older |

    Scenario: The tray reads Ladderback once it restarts as the tray's build
      Given the tray is build 0.6.0
      And Ladderback is build 0.5.0
      And Ladderback has a plan "home" whose state is OK
      When the tray starts
      And Ladderback restarts as build 0.6.0
      And the tray waits for what comes next
      Then the tray's outcome is none

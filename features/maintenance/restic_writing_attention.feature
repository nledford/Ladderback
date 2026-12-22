@maintenance
Feature: A repository restic is writing to needs attention until a scheduled prune finds restic quiet
  A repository's scheduled prune looks for restic before anything else, and
  is refused while restic still writes to the repository
  (features/maintenance/restic_active.feature). What each look finds is kept,
  whatever becomes of the prune after it, and from the first that found
  restic writing the status summary says the repository needs attention,
  beside whether the machine is covered. Nothing dismisses it: only a later
  scheduled prune that finds restic quiet ends it. One that can't look at
  restic's locks, as on a REST server, ends nothing: the prunes run again,
  but nothing tells whether restic still writes, and the summary says that
  instead. It is about this machine's scheduled prunes, so it shows only
  while this machine maintains the repository and prunes it on a schedule
  (#2446; §16, decision 255, points 10 to 12).

  Rule: A scheduled prune says what it found of restic

    Background:
      Given the repository "nas" is maintained here, pruned on its schedule

    Scenario: A scheduled prune refused while restic writes makes the repository need attention until a later scheduled prune finds restic quiet
      Given restic holds a lock on the repository "nas"
      When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
      And 1 second passes on this machine's clock
      And an AI agent reads this machine's status summary
      Then the summary says the repository "nas" needs attention because restic is writing to it, its scheduled prunes refused
      And live pages are told to read what repositories need attention for again
      When restic lets go of its lock on the repository "nas"
      And 1 day passes on this machine's clock
      And the scheduled prune of the repository "nas" comes due, its next one due in 1 day
      And 1 second passes on this machine's clock
      And an AI agent reads this machine's status summary
      Then the summary says nothing of restic writing to the repository "nas"

    Scenario: Once restic's locks can't be looked at, a scheduled prune runs again but doesn't end the attention
      Given restic holds a lock on the repository "nas"
      When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
      And 1 day passes on this machine's clock
      And restic's locks on the repository "nas" can no longer be looked at
      And the scheduled prune of the repository "nas" comes due, its next one due in 1 day
      And 1 second passes on this machine's clock
      And an AI agent reads this machine's status summary
      Then the scheduled prune of the repository "nas" ran, warning that it couldn't look at restic's locks
      And the summary says the repository "nas" needs attention because restic is writing to it, its prunes running again but restic's locks unseen

    # The turn judges restic again, and that look is kept too.
    Scenario: A scheduled prune that waited for a backup and finds restic writing at its turn makes the repository need attention
      Given this machine is backing up to the repository "nas"
      When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
      And 10 minutes pass on this machine's clock
      And restic takes a lock on the repository "nas"
      And this machine's backup to the repository "nas" ends
      And 30 seconds pass on this machine's clock
      And an AI agent reads this machine's status summary
      Then the summary says the repository "nas" needs attention because restic is writing to it, its scheduled prunes refused

    Scenario: A scheduled prune queued behind another repository's run that finds restic writing at its turn makes the repository need attention
      Given another repository's maintenance run is going, so a run of "nas" waits for its turn
      When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
      And 10 minutes pass on this machine's clock
      Then the scheduled prune of the repository "nas" waits for its turn, queued in the operation log
      When restic takes a lock on the repository "nas"
      And the other repository's maintenance run ends
      And 1 second passes on this machine's clock
      And an AI agent reads this machine's status summary
      Then the summary says the repository "nas" needs attention because restic is writing to it, its scheduled prunes refused

    # I1: the look comes before the lease and takes none, and the lease
    # stays why the prune is refused.
    Scenario: A paired machine without the repository's lease still says restic is writing, and still says when it stopped
      Given this machine is paired with a hub and holds no lease on the repository "nas"
      And restic holds a lock on the repository "nas"
      When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
      And 1 second passes on this machine's clock
      And an AI agent reads this machine's status summary
      Then the scheduled prune of the repository "nas" was refused, as this machine holds no lease on it
      And the operation log holds no run of the repository "nas"
      And the summary says the repository "nas" needs attention because restic is writing to it, its scheduled prunes refused
      When restic lets go of its lock on the repository "nas"
      And 1 day passes on this machine's clock
      And the scheduled prune of the repository "nas" comes due, its next one due in 1 day
      And 1 second passes on this machine's clock
      And an AI agent reads this machine's status summary
      Then the scheduled prune of the repository "nas" was refused, as this machine holds no lease on it
      And the summary says nothing of restic writing to the repository "nas"

    # A person's refusal is the answer to their request.
    Scenario: A prune a person starts neither makes the repository need attention nor ends it
      Given restic holds a lock on the repository "nas"
      When a person prunes the repository "nas", and is refused
      And an AI agent reads this machine's status summary
      Then the summary says nothing of restic writing to the repository "nas"
      When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
      And 1 hour passes on this machine's clock
      And restic lets go of its lock on the repository "nas"
      And a person prunes the repository "nas"
      And an AI agent reads this machine's status summary
      Then the summary says the repository "nas" needs attention because restic is writing to it, its scheduled prunes refused

    Scenario: A scheduled prune whose look at restic can't be kept runs all the same
      Given the schedule store refuses to keep what scheduled prunes find of restic
      When the scheduled prune of the repository "nas" comes due, its next one due in 1 day
      And 1 second passes on this machine's clock
      Then the scheduled prune of the repository "nas" ran, recorded with the trigger "schedule"
      And nothing is kept of what scheduled prunes of the repository "nas" found of restic

  Rule: Only a look that began after the last one that found restic writing ends it

    Background:
      Given the plans "home" on "nas" and "work" on "office", each run every hour
      And the repository "nas" is maintained here, checked and pruned on its schedules

    Scenario: A look that began before the refusal ended doesn't end the attention, and one that began after it does
      Given a scheduled prune of the repository "nas" found restic writing, looking from 60 to 50 minutes ago
      And a scheduled prune of the repository "nas" found restic quiet, looking from 55 to 40 minutes ago
      When an AI agent reads the status summary
      Then the summary says the repository "nas" needs attention because restic is writing to it, its scheduled prunes refused
      Given a scheduled prune of the repository "nas" found restic quiet, looking from 49 to 30 minutes ago
      When an AI agent reads the status summary
      Then the summary says nothing of restic writing to the repository "nas"

    Scenario: A look that couldn't see restic's locks changes what the summary says, until one finds restic writing or quiet
      Given a scheduled prune of the repository "nas" found restic writing, looking from 90 to 89 minutes ago
      And a scheduled prune of the repository "nas" couldn't look at restic's locks, looking from 80 to 79 minutes ago
      When an AI agent reads the status summary
      Then the summary says the repository "nas" needs attention because restic is writing to it, its prunes running again but restic's locks unseen
      Given a scheduled prune of the repository "nas" found restic writing, looking from 70 to 69 minutes ago
      When an AI agent reads the status summary
      Then the summary says the repository "nas" needs attention because restic is writing to it, its scheduled prunes refused
      Given a scheduled prune of the repository "nas" found restic quiet, looking from 60 to 59 minutes ago
      When an AI agent reads the status summary
      Then the summary says nothing of restic writing to the repository "nas"

  Rule: It shows only while this machine prunes the repository on a schedule

    Background:
      Given the plans "home" on "nas" and "work" on "office", each run every hour
      And the repository "nas" is maintained here, checked and pruned on its schedules
      And a scheduled prune of the repository "nas" found restic writing, looking from 60 to 50 minutes ago

    Scenario Outline: A repository this machine doesn't maintain says nothing of restic, until it maintains it again
      Given the maintenance of the repository "nas" is now "<maintenance>"
      When an AI agent reads the status summary
      Then the summary says nothing of restic writing to the repository "nas"
      Given the maintenance of the repository "nas" is now "local"
      When an AI agent reads the status summary
      Then the summary says the repository "nas" needs attention because restic is writing to it, its scheduled prunes refused

      Examples:
        | maintenance |
        | hub         |
        | none        |

    # With no schedule, no scheduled prune is refused and none can end it.
    Scenario: A repository whose prune schedule is removed says nothing of restic
      When an AI agent reads the status summary
      Then the summary says the repository "nas" needs attention because restic is writing to it, its scheduled prunes refused
      Given the repository "nas" is no longer pruned on a schedule
      When an AI agent reads the status summary
      Then the summary says nothing of restic writing to the repository "nas"

    Scenario: A prune schedule put back before a scheduled prune finds restic quiet says so again
      Given the repository "nas" is no longer pruned on a schedule
      When an AI agent reads the status summary
      Then the summary says nothing of restic writing to the repository "nas"
      Given the repository "nas" is maintained here, checked and pruned on its schedules
      When an AI agent reads the status summary
      Then the summary says the repository "nas" needs attention because restic is writing to it, its scheduled prunes refused

  Rule: What was found belongs to the repository, by its ID, or by its alias while its entry records none

    Background:
      Given the plans "home" on "nas" and "work" on "office", each run every hour
      And the repository "nas" is maintained here, checked and pruned on its schedules

    Scenario: An entry that records the repository's ID takes what was found of that repository, whatever its alias was
      Given a scheduled prune of the repository "nas", then named "attic", found restic writing, looking from 60 to 50 minutes ago
      And a scheduled prune of the repository "nas", then another repository "cellar", found restic quiet, looking from 40 to 30 minutes ago
      When an AI agent reads the status summary
      Then the summary says the repository "nas" needs attention because restic is writing to it, its scheduled prunes refused

    Scenario: An entry that records no ID takes what was found under its alias
      Given the entry of the repository "nas" records no repository ID
      And a scheduled prune of the repository "nas", then another repository "cellar", found restic writing, looking from 60 to 50 minutes ago
      And a scheduled prune of the repository "nas", then named "attic", found restic quiet, looking from 40 to 30 minutes ago
      When an AI agent reads the status summary
      Then the summary says the repository "nas" needs attention because restic is writing to it, its scheduled prunes refused

    Scenario: A repository found quiet under a new alias no longer needs attention under the old one
      Given the entry of the repository "nas" records no repository ID
      And a scheduled prune of the repository "nas" found restic writing, looking from 60 to 50 minutes ago
      And a scheduled prune of the repository "nas", then named "attic", found restic quiet, looking from 40 to 30 minutes ago
      When an AI agent reads the status summary
      Then the summary says nothing of restic writing to the repository "nas"

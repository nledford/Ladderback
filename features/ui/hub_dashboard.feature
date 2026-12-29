@ui
Feature: The hub's dashboard of its machines
  On a running hub, the Dashboard shows one card for each machine (§16,
  decision 175): the hub's own first, marked "This hub", then each approved
  machine in the order it was approved. A card says that its machine is
  online now, while the hub holds its connection, or else when it last
  connected (§16, decision 159), its status in a badge, the progress of the
  operation it runs in the shared progress bar, which is never announced
  (§16, decision 83), its last good backup and, after it, a last run that
  didn't succeed, when it runs next, how many plans it has, and the version
  of Ladderback it runs, with a quiet note when that is older or newer than
  the hub's own, which is never attention (#1707). The badge stands first
  after the card's heading, at one height on every card of a row, and a
  card whose machine needs attention, as the hub decides it (decision 198):
  its plans not reported, none, one failed, never backed up, overdue, past
  due on a release before that decision, or a repository's scheduled
  checks or prunes skipped three times or more in a row (decision 184,
  point 6), says why in words after a mark, right after its badge. A
  reason only a newer release names, or no verdict at all, reads as
  needing attention, saying so. The last good backup is the verdict's:
  the oldest of the counted plans', its plan named when more than one
  counts, and the page reads its machines again when the hub says the
  verdict can next change. Beside the verdict's reason, a card says each
  condition of its machine's repositories its report names, at most 4, then
  how many more the report counts, or, where it names none, how many it
  counts (decision 231, #2236). A sentence above
  the cards counts the machines and names, as links, those that need
  attention, in one pattern at every count but one ("1 of 3 machines needs
  attention:"). Each time a card or the sentence tells reads as its age
  against the page's clock, in whole minutes, hours or days ("2 days ago",
  "in 40 minutes"), the instant itself kept in its time element, and reads
  on as that clock passes a unit (#1882). Each card's hostname is the link to its machine's page, its
  first stop for Tab,
  where its latest operations and plans are
  (features/ui/machine_page.feature), and the hub's own card ends with a
  Back up menu that starts a backup of one of its plans. Beside the menu's
  button, in room kept for it, a line says the plan's backup is starting,
  the button busy meanwhile, then that it started, which is said politely
  too, until the card shows the plan's run or the next press (#1953). In the
  card, above the button and describing it, an alert says, assertively, a
  start the hub refused, naming the plan, or one it didn't answer as not
  confirmed, never as not started, since the hub may have queued it all the
  same: one patience covers the start, and, when the hub refuses its token,
  the read of a fresh one and the start sent again (#1718); the alert goes
  when the card shows the plan's run (#1954). While the hub doesn't say
  which machine it is, the approved machines show without its own card,
  with a sentence saying so, until it answers (#1692). Both that sentence and
  the one that says the hub didn't answer are said politely through the
  announcer once each time they appear (WCAG 4.1.3). What changes of the
  machines once the page has shown them is said through the announcer too,
  once (#1729, #1881; decision 202): a machine that comes to need attention,
  and why, politely; a plan's backup that fails, assertively, and one that
  succeeds, politely; a machine going offline or coming online, politely.
  What the page's reads show is said in one announcement once they have
  added nothing for 5 seconds of the page's clock, assertive when a backup
  failed. Nothing is said as the page opens, or while it is paused: the
  resume says what changed meanwhile, once. The scenarios here show
  machines that paired from their terminals and hold no connection; the hub
  showing a connected machine online is in
  `features/fleet/staying_connected.feature`, and a scenario that needs one
  online has the hub's answers say so. The page follows the hub's
  events, and "Pause live updates" holds it still until it is pressed again
  (A3; §16, decision 65). It is the hub's start page, after the start page's
  notices, so the product name in the banner leads to it, and the Machines
  tab links to it. Its old address, `/dashboard`, leads to the start page on
  a hub, and is a page not found on a machine that isn't one (§16, decision
  173).

  Scenario: The hub's own card comes first, then each approved machine's in the order they were approved
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And a machine named "demo-desktop" is approved on the hub
    And a machine named "demo-tablet" waits for approval on the hub
    When I open the web UI
    Then the first card is the hub's own, marked "This hub"
    And the page offers no link "Add a machine"
    And the cards after it are, in order:
      | machine      |
      | demo-laptop  |
      | demo-desktop |
    And the page shows no machine named "demo-tablet"
    And the page has no accessibility violations

  # Signing out stops following the hub's machines and forgets them, so the
  # next session's dashboard says it waits for its own read rather than
  # showing the last session's cards as current (#1894). The hub has no
  # plans, so it needs attention.
  Scenario: Signed out and back in on a hub, the dashboard says it waits for the machines before showing their cards
    Given a hub with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    When I open the web UI
    Then the page says "This machine needs attention:"
    When the hub holds back its answers to the dashboard's readings of the hub's machines
    And I press Tab until focus is on the button "Settings"
    And I press Enter
    And I press Tab until focus is on the button "Sign out"
    And I press Enter
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Enter
    Then the page says "Loading the machines…"
    When the hub gives the answers it held back to the dashboard's readings of the hub's machines
    Then the page says "This machine needs attention:"
    And the page doesn't show "Loading the machines…"

  Scenario: Each card tells its machine's status, last good backup, next run and plans
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And a machine named "demo-desktop" is approved on the hub
    And a machine named "demo-tablet" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 1 more it left out:
      | plan      | last run  | last run minutes ago | next run in minutes |
      | documents | succeeded | 60                   | 30                  |
      | music     |           |                      |                     |
    And the hub took these reports of "demo-desktop":
      | operation | happening | minutes ago | code |
      | 1         | started   | 5           |      |
    And "demo-desktop" reported operation 1 backing up 512 of 2048 bytes at "2026-11-09T10:01:00Z"
    When I open the web UI
    Then the card "demo-laptop" tells its status "Succeeded"
    And the card "demo-laptop" tells "Plans": "3, 1 scheduled"
    And the card "demo-laptop" tells its "Last good backup" and "Next run" as times
    And the card "demo-laptop" has no attention mark
    And the card "demo-desktop" tells its status "Running"
    And the progress bar "Progress of the operation running on demo-desktop" shows 25 percent
    And the card "demo-tablet" tells its status "Not run yet"
    And the card "demo-tablet" tells "Plans": "Not reported yet"
    And the page has no live region but the announcer's
    And the page has no accessibility violations

  # Decision 210: the card counts its machine's refused claims, and a card
  # whose machine has none leaves the fact out.
  Scenario: A card says how many of its machine's claims the hub refused
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And a machine named "demo-desktop" is approved on the hub
    And the hub refused the claim of "demo-laptop" on the repository "a", held by "demo-desktop"
    And the hub refused the claim of "demo-laptop" on the repository "b", which another machine uses
    When I open the web UI
    Then the card "demo-laptop" tells "Maintenance": "2 claims refused"
    And the card "demo-desktop" doesn't tell "Maintenance"
    And the page has no accessibility violations

  # The bar names the plan once the machine's plans say which runs (#1791);
  # until then, as for "demo-desktop" above, it says its step.
  Scenario: A card whose machine backs up one plan says "Running" once, its progress bar naming the plan
    Given a hub with sign-in off
    And a machine named "demo-desktop" is approved on the hub
    And "demo-desktop" reported these plans to the hub, and 0 more it left out:
      | plan   | last run | last run minutes ago | next run in minutes |
      | photos | running  | 5                    | 60                  |
    And the hub took these reports of "demo-desktop":
      | operation | happening | minutes ago | code |
      | 1         | started   | 5           |      |
    And "demo-desktop" reported operation 1 backing up 512 of 2048 bytes at "2026-11-09T10:01:00Z"
    When I open the web UI
    Then the card "demo-desktop" tells its status "Running"
    And the progress bar "Backing up photos" shows 25 percent
    And the progress bar "Backing up photos" shows the words it is named by
    And the card "demo-desktop" says "running" once in words

  # The machine stamps each report with when it took it: 2 KiB at 10:00 and
  # 4 KiB at 10:01 is 2 KiB a minute, 16 KiB to go (#2329). The card hears
  # the same reading again on every read of the fleet, here a minute on;
  # that doesn't change the pace, so the time left stays, and the bar, never
  # announced, says nothing.
  Scenario: A card's time left is measured by its machine's clock, so a reading heard again tells the same
    Given the page's clock can be moved on
    And a hub with sign-in off
    And a machine named "demo-desktop" is approved on the hub
    And "demo-desktop" is online on the hub
    And the hub took these reports of "demo-desktop":
      | operation | happening | minutes ago | code |
      | 1         | started   | 5           |      |
    And "demo-desktop" reported operation 1 backing up 2048 of 20480 bytes at "2026-11-09T10:00:00Z"
    When I open the web UI
    Then the progress bar "Progress of the operation running on demo-desktop" shows 10 percent
    When the hub hears that "demo-desktop" reported operation 1 backing up 4096 of 20480 bytes at "2026-11-09T10:01:00Z"
    And the page's clock moves on 30 seconds
    Then the progress bar "Progress of the operation running on demo-desktop" reads "Backing up… 20%, 4 KiB of 20 KiB, about 8 minutes left"
    When the page's clock moves on 60 seconds
    And the hub hears again the progress of operation 1 on "demo-desktop"
    And the page's clock moves on 30 seconds
    Then the progress bar "Progress of the operation running on demo-desktop" reads "Backing up… 20%, 4 KiB of 20 KiB, about 8 minutes left"
    And the live regions stay silent

  # The hub keeps only the latest progress of any of a machine's operations,
  # so a card turns from operation 1 to operation 2 in the same step, with a
  # higher count (#2330). Operation 1's pace says nothing of operation 2's:
  # measured across both, 2 KiB at 10:00 to 6 KiB at 10:02 would tell about
  # 7 minutes left. Operation 2's own pace, 2 KiB a minute from 10:02 with
  # 12 KiB to go, tells 6. The bar, never announced, says nothing.
  Scenario: A machine card whose run gives way to another starts its time left again
    Given the page's clock can be moved on
    And a hub with sign-in off
    And a machine named "demo-desktop" is approved on the hub
    And "demo-desktop" is online on the hub
    And the hub took these reports of "demo-desktop":
      | operation | happening | minutes ago | code |
      | 1         | started   | 5           |      |
      | 2         | started   | 4           |      |
    And "demo-desktop" reported operation 1 backing up 2048 of 20480 bytes at "2026-11-09T10:00:00Z"
    When I open the web UI
    And the hub hears that "demo-desktop" reported operation 1 backing up 4096 of 20480 bytes at "2026-11-09T10:01:00Z"
    And the page's clock moves on 30 seconds
    Then the progress bar "Progress of the operation running on demo-desktop" reads "Backing up… 20%, 4 KiB of 20 KiB, about 8 minutes left"
    When the hub hears that "demo-desktop" reported operation 2 backing up 6144 of 20480 bytes at "2026-11-09T10:02:00Z"
    And the page's clock moves on 30 seconds
    Then the progress bar "Progress of the operation running on demo-desktop" reads "Backing up… 30%, 6 KiB of 20 KiB"
    When the hub hears that "demo-desktop" reported operation 2 backing up 8192 of 20480 bytes at "2026-11-09T10:03:00Z"
    And the page's clock moves on 30 seconds
    Then the progress bar "Progress of the operation running on demo-desktop" reads "Backing up… 40%, 8 KiB of 20 KiB, about 6 minutes left"
    And the live regions stay silent

  # Monday's backup succeeded, Wednesday's failed, an hour ago (#1726).
  Scenario: A card tells its machine's last good backup beside the failed run after it
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And a machine named "demo-desktop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run | last run minutes ago | last success minutes ago | next run in minutes |
      | documents | failed   | 60                   | 2940                     | 30                  |
    And "demo-desktop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run | last run minutes ago | last success minutes ago | next run in minutes |
      | documents | failed   | 5                    |                          | 30                  |
    When I open the web UI
    Then the card "demo-laptop" tells its status "Failed"
    And the card "demo-laptop" tells its "Last good backup" as 2940 minutes ago
    And the card "demo-laptop" tells its "Last run" as 60 minutes ago
    And the card "demo-laptop" tells, in order:
      | term             |
      | Last good backup |
      | Last run         |
      | Next run         |
      | Plans            |
      | Version          |
    And the card "demo-desktop" tells "Last good backup": "None yet"
    And the card "demo-desktop" tells its "Last run" as 5 minutes ago

  Scenario: A card tells its times as ages against the page's clock, each instant in its time element
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | next run in minutes |
      | documents | succeeded | 2880                 | 40                  |
    When I open the web UI
    Then the card "demo-laptop" tells "Last good backup": "2 days ago"
    And the card "demo-laptop" tells "Next run": "in 40 minutes"
    And the card "demo-laptop" tells its "Last good backup" and "Next run" as times
    And the card "demo-laptop" tells its "Last good backup" as 2880 minutes ago

  Scenario: A card's age reads on as the page's clock passes a unit
    Given the page's clock can be moved on
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | next run in minutes |
      | documents | succeeded | 50                   | 600                 |
    When I open the web UI
    Then the card "demo-laptop" tells "Last good backup": "50 minutes ago"
    And the card "demo-laptop" tells "Next run": "in 10 hours"
    When the page's clock moves on 600 seconds
    Then the card "demo-laptop" tells "Last good backup": "1 hour ago"

  Scenario: A paused dashboard holds its ages until it resumes
    Given the page's clock can be moved on
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | next run in minutes |
      | documents | succeeded | 50                   | 600                 |
    When I open the web UI
    And I skip to the content
    And I press Tab until focus is on the button "Pause live updates"
    And I press Enter
    And the page's clock moves on 600 seconds
    Then the card "demo-laptop" tells "Last good backup": "50 minutes ago"
    When I press Enter
    Then the card "demo-laptop" tells "Last good backup": "1 hour ago"

  Scenario: A card says how many of its machine's plans run on a schedule when not all do
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And a machine named "demo-desktop" is approved on the hub
    And a machine named "demo-tablet" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | next run in minutes |
      | documents | succeeded | 60                   | 30                  |
      | music     | succeeded | 60                   |                     |
    And "demo-desktop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | next run in minutes |
      | documents | succeeded | 60                   |                     |
      | photos    | succeeded | 60                   |                     |
    And "demo-tablet" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | next run in minutes |
      | documents | succeeded | 60                   | 30                  |
      | photos    | succeeded | 60                   | 90                  |
    When I open the web UI
    Then the card "demo-laptop" tells "Plans": "2, 1 scheduled"
    And the card "demo-desktop" tells "Plans": "2, none scheduled"
    And the card "demo-tablet" tells "Plans": "2"

  Scenario: Each card tells its machine's version, noting quietly one older or newer than the hub's
    Given a hub with sign-in off
    And a machine named "demo-desktop" is approved on the hub
    And a machine named "demo-tablet" is approved on the hub
    And a machine named "demo-laptop" is approved on the hub
    And a machine named "demo-phone" is approved on the hub
    And the machine "demo-laptop" last said it runs Ladderback "0.0.1"
    And the machine "demo-desktop" last said it runs Ladderback "999.0.0+3f937cf"
    And the machine "demo-tablet" last said it runs Ladderback "nightly"
    When I open the web UI
    Then the page says "1 of 5 machines needs attention:"
    And the hub's own card tells "Version": the running version
    And the card "demo-laptop" tells "Version": "0.0.1 Older than the hub."
    And the card "demo-desktop" tells "Version": "999.0.0+3f937cf Newer than the hub."
    And the card "demo-tablet" tells "Version": "nightly"
    And the card "demo-phone" tells "Version": "Not reported yet"
    And the card "demo-laptop" has no attention mark
    And the card "demo-desktop" has no attention mark
    And the cards after it are, in order:
      | machine      |
      | demo-desktop |
      | demo-tablet  |
      | demo-laptop  |
      | demo-phone   |
    And the page has no accessibility violations

  # A machine before decision 198 tells no overdue instant, so the hub keeps
  # decision 175's rule for it: a run more than 5 minutes past while the
  # machine is offline. The hub itself has no plans, which needs attention too.
  Scenario: The sentence names a machine of an older release offline past its schedule, whose card is marked with words
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And a machine named "demo-desktop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | next run in minutes |
      | documents | succeeded | 1500                 | -60                 |
    When I open the web UI
    Then the page says "2 of 3 machines need attention:"
    And the page links to the page of the machine "demo-laptop" with words starting "documents on demo-laptop was due 1 hour ago"
    And the card "demo-laptop" is marked as needing attention, its words starting "documents was due 1 hour ago and hasn't run."
    And the hub's own card is marked as needing attention, its words starting "It has no plans."
    And the card "demo-desktop" has no attention mark
    And the page has no accessibility violations

  Scenario: A failed run marks its machine's card, and the sentence's link leads to the machine's page by keyboard
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan   | last run | last run minutes ago | next run in minutes |
      | photos | failed   | 120                  |                     |
    When I open the web UI
    Then the card "demo-laptop" tells its status "Failed"
    And the card "demo-laptop" is marked as needing attention, its words starting "The last run of photos failed."
    When I skip to the content
    And I press Tab until focus is on the link "The last run of photos on demo-laptop failed."
    And I press Enter
    Then focus is on the main heading "demo-laptop"
    And the page's address is the page of the machine "demo-laptop"
    And the page has no accessibility violations

  Scenario: A card is marked when its machine's scheduled prunes of a repository were skipped three times in a row, and the sentence's link leads to its page by keyboard
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | next run in minutes |
      | documents | succeeded | 60                   | 30                  |
    And "demo-laptop" reported the scheduled prunes of "nas" skipped three times in a row, the last because "held-by-backups"
    When I open the web UI
    Then the page says "2 of 2 machines need attention:"
    And the card "demo-laptop" tells its status "Succeeded"
    And the card "demo-laptop" is marked as needing attention, its words starting "Scheduled prunes of nas didn't run at least three times in a row, each time skipped or refused, the last skip while backups to it ran."
    When I skip to the content
    And I press Tab until focus is on the link "Scheduled prunes of nas on demo-laptop didn't run at least three times in a row, each time skipped or refused, the last skip while backups to it ran."
    And I press Enter
    Then focus is on the main heading "demo-laptop"
    And the page's address is the page of the machine "demo-laptop"
    And the page has no accessibility violations

  Scenario: The hub's own card is marked when its scheduled checks of a repository were skipped three times in a row
    Given a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the plan "demo-home" has been backed up 1 times
    And the daemon says the scheduled checks of "demo" were skipped three times in a row, the last because "on-battery"
    When I open the web UI
    Then the page says "This machine needs attention:"
    And the hub's own card is marked as needing attention, its words starting "Scheduled checks of demo were skipped at least three times in a row, the last time while the machine ran on battery."
    And the page links to the hub's own page with words starting "Scheduled checks of demo on"
    And the page has no accessibility violations

  # I11 (decisions 223 and 231, #2232): a repository whose index is
  # incomplete needs attention until a check finds it whole, and nothing
  # dismisses it.
  Scenario: The hub's own card is marked when the index of one of its repositories is incomplete
    Given a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the plan "demo-home" has been backed up 1 times
    And the daemon says the index of "demo" is incomplete
    When I open the web UI
    Then the page says "This machine needs attention:"
    And the hub's own card is marked as needing attention, its words starting "The index of demo doesn't list data a snapshot uses; that snapshot may not restore whole until a check here finds the index whole."
    And the page links to the hub's own page with words starting "The index of demo on"
    And the page has no accessibility violations

  # I11 (decisions 223 and 231, #2234): a repository missing packs
  # needs attention until a check finds them all, and nothing dismisses it.
  Scenario: The hub's own card is marked when packs of one of its repositories are missing
    Given a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the plan "demo-home" has been backed up 1 times
    And the daemon says packs of "demo" are missing
    When I open the web UI
    Then the page says "This machine needs attention:"
    And the hub's own card is marked as needing attention, its words starting "Some packs of demo are gone from its storage or aren't the size its index says, so snapshots that use them may not restore whole until a check here finds them all."
    And the page links to the hub's own page with words starting "Some packs of demo on"
    And the page has no accessibility violations

  # #2446 (decision 255): its scheduled prunes are refused while restic
  # writes, and only a later scheduled prune ends it.
  Scenario: The hub's own card is marked when restic is writing to one of its repositories
    Given a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the plan "demo-home" has been backed up 1 times
    And the daemon says restic is writing to "demo"
    When I open the web UI
    Then the page says "This machine needs attention:"
    And the hub's own card is marked as needing attention, its words starting "A scheduled prune of demo found restic writing to it and was refused. One that finds restic has stopped ends this."
    And the page links to the hub's own page with words starting "A scheduled prune of demo on"
    And the page has no accessibility violations

  Scenario: The hub's own card says when restic's locks on one of its repositories can't be seen
    Given a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the plan "demo-home" has been backed up 1 times
    And the daemon says restic was writing to "demo", whose locks can't be seen now
    When I open the web UI
    Then the hub's own card is marked as needing attention, its words starting "A scheduled prune of demo found restic writing to it, and Ladderback can't see restic's locks there now, so it can't tell whether restic has stopped."
    And the page links to the hub's own page with words starting "A scheduled prune of demo on"

  # The report has no place for unseen locks, so the hub's words of another
  # machine are true whether or not they are (#2446).
  Scenario: A paired machine's card says restic is writing to its repository, and the sentence links to its page
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | next run in minutes |
      | documents | succeeded | 60                   | 30                  |
    And "demo-laptop" reported these repository conditions to the hub, and 0 more it left out:
      | repository | recorded ID | condition      | ended by a check there |
      | nas        | a           | restic-writing | yes                    |
    When I open the web UI
    Then the card "demo-laptop" is marked as needing attention, its words starting "A scheduled prune of nas found restic writing to it and was refused. One that finds restic has stopped ends this."
    And the page links to the page of the machine "demo-laptop" with words starting "A scheduled prune of nas on demo-laptop"
    And the page has no accessibility violations

  # Decision 231: a repository's condition is said beside the machine's
  # coverage, never in its place: neither hides the other.
  Scenario: The hub's own card says both a failed plan and an incomplete index
    Given a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the plan "demo-home" has been backed up 1 times
    And the daemon says the index of "demo" is incomplete and the last run of "demo-home" failed
    When I open the web UI
    Then the hub's own card is marked as needing attention twice, its words starting "The last run of demo-home failed." and "The index of demo doesn't list data"
    And the page links to the hub's own page with words starting "The last run of demo-home on"
    And the page links to the hub's own page with words starting "The index of demo on"

  # Decision 231 (#2236): a paired machine's card says its coverage's reason
  # and each repository condition its report names, at most 4, neither hiding
  # the other, then how many more the report counts (I11).
  Scenario: A paired machine's card says its failed plan, the four repository conditions its report names, and that there is one more
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan   | last run | last run minutes ago | next run in minutes |
      | photos | failed   | 120                  |                     |
    And "demo-laptop" reported these repository conditions to the hub, and 1 more it left out:
      | repository | recorded ID | condition        | ended by a check there |
      | cellar     | a           | index-incomplete | yes                    |
      | cellar     | a           | packs-missing    | yes                    |
      | nas        | b           | index-incomplete | no                     |
      | nas        | b           | packs-missing    | no                     |
    When I open the web UI
    Then the card "demo-laptop" is marked as needing attention for each of these, in order:
      | words starting                                                                                                        |
      | The last run of photos failed.                                                                                        |
      | The index of cellar doesn't list data a snapshot uses                                                                 |
      | Some packs of cellar are gone from its storage                                                                        |
      | The index of nas doesn't list data a snapshot uses                                                                    |
      | Some packs of nas are gone from its storage                                                                           |
      | 1 more reason in its repositories isn't named here. To see it, open the Snapshots page in Ladderback on this machine. |
    And the page has no accessibility violations

  # A report may count conditions and name none, as when each is one only a
  # later release names (#2235): the card and the sentence say so.
  Scenario: A card whose machine's report names none of the repository conditions it counts says so, and the sentence's link leads to its page by keyboard
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | next run in minutes |
      | documents | succeeded | 60                   | 30                  |
    And "demo-laptop" reported 2 repository conditions to the hub and named none
    When I open the web UI
    Then the page says "2 of 2 machines need attention:"
    And the card "demo-laptop" is marked as needing attention, its words starting "Its repositories need attention for 2 reasons that aren't named here. To see them, open the Snapshots page in Ladderback on this machine."
    When I skip to the content
    And I press Tab until focus is on the link "The repositories on demo-laptop need attention for 2 reasons that aren't named here. To see them, open the Snapshots page in Ladderback on demo-laptop."
    And I press Enter
    Then focus is on the main heading "demo-laptop"
    And the page's address is the page of the machine "demo-laptop"
    And the page has no accessibility violations

  # The sentence names a repository's condition once, on the machine whose
  # check ends it (decision 231, point 2); the other machine's card still
  # says it, and the sentence says that machine needs attention too.
  Scenario: A machine whose one repository condition the sentence names on another machine is still linked, and its card still says the condition
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And a machine named "demo-desktop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | next run in minutes |
      | documents | succeeded | 60                   | 30                  |
    And "demo-desktop" reported these plans to the hub, and 0 more it left out:
      | plan   | last run  | last run minutes ago | next run in minutes |
      | photos | succeeded | 60                   | 30                  |
    And "demo-laptop" reported these repository conditions to the hub, and 0 more it left out:
      | repository | recorded ID | condition     | ended by a check there |
      | nas        | a           | packs-missing | no                     |
    And "demo-desktop" reported these repository conditions to the hub, and 0 more it left out:
      | repository | recorded ID | condition     | ended by a check there |
      | cellar     | a           | packs-missing | yes                    |
    When I open the web UI
    Then the page says "3 of 3 machines need attention:"
    And the page links to the page of the machine "demo-desktop" with words starting "Some packs of cellar on demo-desktop are gone from its storage"
    And the page links to the page of the machine "demo-laptop" with words starting "The repositories on demo-laptop need attention for 1 reason, which its card says."
    And the card "demo-laptop" is marked as needing attention, its words starting "Some packs of nas are gone from its storage"
    And the card "demo-desktop" is marked as needing attention, its words starting "Some packs of cellar are gone from its storage"
    And the page has no accessibility violations

  Scenario: A machine that comes to count repository conditions its report doesn't name is said once, assertively
    Given the page's clock can be moved on
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | last success minutes ago | next run in minutes |
      | documents | succeeded | 60                   | 60                       | 30                  |
    And "demo-laptop" is online on the hub
    When I open the web UI
    Then the card "demo-laptop" has no attention mark
    When the hub hears that "demo-laptop" has 2 repository conditions its report doesn't name
    Then the card "demo-laptop" is marked as needing attention, its words starting "Its repositories need attention for 2 reasons"
    When the page's clock moves on 5 seconds
    Then the assertive region reads "The repositories on demo-laptop need attention for 2 reasons that aren't named here. To see them, open the Snapshots page in Ladderback on demo-laptop."
    And the assertive region keeps reading "The repositories on demo-laptop need attention for 2 reasons that aren't named here. To see them, open the Snapshots page in Ladderback on demo-laptop."
    And the polite region is empty

  Scenario: At 320 pixels with text at 200 percent a card that names four repository conditions and counts one more stands inside the page
    Given a viewport of 320 by 640 pixels
    And the reader sets the text size to 200 percent
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | next run in minutes |
      | documents | succeeded | 60                   | 30                  |
    And "demo-laptop" reported these repository conditions to the hub, and 1 more it left out:
      | repository | recorded ID | condition        | ended by a check there |
      | cellar     | a           | index-incomplete | yes                    |
      | cellar     | a           | packs-missing    | yes                    |
      | nas        | b           | index-incomplete | no                     |
      | nas        | b           | packs-missing    | no                     |
    When I open the web UI
    Then the card "demo-laptop" is marked as needing attention for each of these, in order:
      | words starting                                     |
      | The index of cellar doesn't list data              |
      | Some packs of cellar are gone                      |
      | The index of nas doesn't list data                 |
      | Some packs of nas are gone                         |
      | 1 more reason in its repositories isn't named here |
    And the cards stand in one column, each inside the page
    And the page doesn't scroll sideways
    And the page has no accessibility violations

  # Decision 198: the hub decides whether a machine is covered, and the
  # card and the sentence say its reason. A plan scheduled since 2 days ago
  # that never ran is past its first run of the schedule.
  Scenario: A card whose scheduled plan never backed up says so, and the sentence's link leads to the machine's page by keyboard
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run | last run minutes ago | next run in minutes | overdue in minutes |
      | documents |          |                      | 60                  | -1380              |
    When I open the web UI
    Then the card "demo-laptop" is marked as needing attention, its words starting "documents has no backup yet."
    And the card "demo-laptop" tells "Last good backup": "None yet"
    When I skip to the content
    And I press Tab until focus is on the link "documents on demo-laptop has no backup yet."
    And I press Enter
    Then focus is on the main heading "demo-laptop"
    And the page has no accessibility violations

  Scenario: A card whose plans run on no schedule says so when the last good backup is more than a week old
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | last success minutes ago |
      | documents | succeeded | 11520                | 11520                    |
    When I open the web UI
    Then the card "demo-laptop" is marked as needing attention, its words starting "documents is overdue: its last good backup was 8 days ago, and no plan of this machine runs on a schedule."
    And the page links to the page of the machine "demo-laptop" with words starting "documents on demo-laptop is overdue"
    And the card "demo-laptop" tells "Last good backup": "8 days ago"
    And the page has no accessibility violations

  Scenario: At 320 pixels with text at 200 percent a card whose last good backup is too old says so, and nothing scrolls sideways
    Given a viewport of 320 by 640 pixels
    And the reader sets the text size to 200 percent
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | last success minutes ago | next run in minutes | overdue in minutes |
      | documents | succeeded | 4320                 | 4320                     | 60                  | -2880              |
    When I open the web UI
    Then the card "demo-laptop" is marked as needing attention, its words starting "documents is overdue: its last good backup was 3 days ago."
    And the page links to the page of the machine "demo-laptop" with words starting "documents on demo-laptop is overdue: its last good backup was 3 days ago."
    And the card "demo-laptop" tells "Last good backup": "3 days ago"
    And the cards stand in one column, each inside the page
    And the page doesn't scroll sideways
    And the page has no accessibility violations

  # documents backed up an hour ago, while photos, scheduled an hour ago,
  # never ran and isn't overdue yet: the card's last good backup is photos'.
  Scenario: A card whose plan backed up beside a sibling that never ran tells the sibling's last good backup
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | last success minutes ago | next run in minutes | overdue in minutes |
      | documents | succeeded | 60                   | 60                       | 1380                | 2820               |
      | photos    |           |                      |                          | 1380                | 1380               |
    When I open the web UI
    Then the card "demo-laptop" tells "Last good backup": "None yet for photos"
    And the card "demo-laptop" has no attention mark
    And the page has no accessibility violations

  # The hub's own plan has backed up, and the paired machine's plan backed
  # up an hour ago and isn't overdue for a day: the hub's verdict covers
  # both (decision 198), so the sentence says none needs attention, no card
  # has a mark, and the header's link is "Machines" alone (decision 200).
  Scenario: With every machine covered the sentence says none needs attention and no card has a mark
    Given a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the plan "demo-home" has been backed up 1 times
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | last success minutes ago | next run in minutes | overdue in minutes |
      | documents | succeeded | 60                   | 60                       | 1380                | 2820               |
    When I open the web UI
    Then the page says "None of 2 machines needs attention."
    And the card "demo-laptop" has no attention mark
    And the hub's own card has no attention mark
    And the navigation's first link comes to read "Machines"
    And the page has no accessibility violations

  # The hub says when its verdict can next change; the page reads its
  # machines again then, with no event and no reload.
  Scenario: A card comes to need attention when its plan falls overdue, with no reload
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | last success minutes ago | next run in minutes | overdue in seconds |
      | documents | succeeded | 60                   | 60                       | 1                   | 8                  |
    When I open the web UI
    Then the card "demo-laptop" has no attention mark
    When the page carries a mark that a reload would lose
    Then the card "demo-laptop" is marked as needing attention, its words starting "documents is overdue: its last good backup was 1 hour ago."
    And the page still carries its mark

  # What changed of the machines is said through the announcer, once, as
  # the page's reads settle (#1729, #1881; decision 202). Each scenario
  # waits for the page's first read before the hub hears anything, and for
  # the read that shows the change before moving the page's clock on.
  Scenario: A machine that comes to need attention is said once, politely, with why
    Given the page's clock can be moved on
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | last success minutes ago | next run in minutes | overdue in seconds |
      | documents | succeeded | 60                   | 60                       | 1                   | 8                  |
    When I open the web UI
    Then the card "demo-laptop" has no attention mark
    And the card "demo-laptop" is marked as needing attention, its words starting "documents is overdue"
    When the page's clock moves on 5 seconds
    Then the polite region reads "demo-laptop needs attention. documents on demo-laptop is overdue: its last good backup was 1 hour ago."
    And the polite region keeps reading "demo-laptop needs attention. documents on demo-laptop is overdue: its last good backup was 1 hour ago."
    And the assertive region is empty

  Scenario: A machine's backup that fails is said once, assertively
    Given the page's clock can be moved on
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" is online on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | last success minutes ago | next run in minutes |
      | documents | succeeded | 60                   | 60                       | 30                  |
    When I open the web UI
    Then the card "demo-laptop" has no attention mark
    When the hub hears that the backup of "documents" on "demo-laptop" failed
    Then the card "demo-laptop" tells its status "Failed"
    When the page's clock moves on 5 seconds
    Then the assertive region reads "The backup of documents on demo-laptop failed."
    And the assertive region keeps reading "The backup of documents on demo-laptop failed."
    And the polite region is empty

  Scenario: A machine's backup that succeeds is said once, politely
    Given the page's clock can be moved on
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" is online on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run | last run minutes ago | last success minutes ago | next run in minutes |
      | documents | failed   | 30                   | 60                       | 30                  |
    When I open the web UI
    Then the card "demo-laptop" tells its status "Failed"
    When the hub hears that the backup of "documents" on "demo-laptop" succeeded
    Then the card "demo-laptop" tells its status "Succeeded"
    When the page's clock moves on 5 seconds
    Then the polite region reads "The backup of documents on demo-laptop succeeded."
    And the polite region keeps reading "The backup of documents on demo-laptop succeeded."
    And the assertive region is empty

  Scenario: A machine going offline is said once, politely
    Given the page's clock can be moved on
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" is online on the hub
    When I open the web UI
    Then the card "demo-laptop" says "Online now" once in words
    When the hub hears that "demo-laptop" went offline
    Then the card "demo-laptop" no longer says "Online now"
    When the page's clock moves on 5 seconds
    Then the polite region reads "demo-laptop went offline."
    And the polite region keeps reading "demo-laptop went offline."
    And the assertive region is empty

  Scenario: Two machines changing at once are said in one announcement, assertively when a backup failed
    Given the page's clock can be moved on
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And a machine named "demo-desktop" is approved on the hub
    And "demo-laptop" is online on the hub
    And "demo-desktop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | last success minutes ago | next run in minutes |
      | documents | succeeded | 60                   | 60                       | 30                  |
    When I open the web UI
    Then the card "demo-laptop" says "Online now" once in words
    When the hub hears at once:
      | machine      | news                       |
      | demo-laptop  | went offline               |
      | demo-desktop | backup of documents failed |
    Then the card "demo-laptop" no longer says "Online now"
    And the card "demo-desktop" tells its status "Failed"
    When the page's clock moves on 5 seconds
    Then the assertive region reads "2 machines changed. The backup of documents on demo-desktop failed. demo-laptop went offline."
    And the assertive region keeps reading "2 machines changed. The backup of documents on demo-desktop failed. demo-laptop went offline."
    And the polite region is empty

  Scenario: Nothing is said as the dashboard opens or while it is paused, and the resume says what changed once, by keyboard
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" is online on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run | last run minutes ago | next run in minutes |
      | documents | failed   | 60                   | 30                  |
    When I open the web UI
    Then the card "demo-laptop" is marked as needing attention, its words starting "The last run of documents failed."
    And the live regions stay silent
    When I skip to the content
    And I press Tab until focus is on the button "Pause live updates"
    And I press Enter
    Then the polite region reads "Live updates are paused."
    When the hub hears that "demo-laptop" went offline
    Then the button "Pause live updates" is described by "Live updates are paused. One change is waiting."
    And the polite region keeps reading "Live updates are paused."
    When I press Enter
    Then the polite region reads "Live updates are on again. One machine changed while they were paused. demo-laptop went offline."
    And the polite region keeps reading "Live updates are on again. One machine changed while they were paused. demo-laptop went offline."
    And focus stays on the button "Pause live updates"
    And the page has no accessibility violations

  # The two plans fall overdue on the hub's clock while focus rests on a
  # link; the page reads the machines again then (decision 198).
  Scenario: A link in the sentence keeps focus when other machines come to need attention
    Given a hub with sign-in off
    And a machine named "demo-desktop" is approved on the hub
    And a machine named "demo-tablet" is approved on the hub
    And a machine named "demo-laptop" is approved on the hub
    And "demo-desktop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | last success minutes ago | next run in minutes | overdue in seconds |
      | documents | succeeded | 60                   | 60                       | 1                   | 8                  |
    And "demo-tablet" reported these plans to the hub, and 0 more it left out:
      | plan   | last run  | last run minutes ago | last success minutes ago | next run in minutes | overdue in seconds |
      | photos | succeeded | 60                   | 60                       | 1                   | 8                  |
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan   | last run | last run minutes ago | next run in minutes |
      | photos | failed   | 120                  |                     |
    When I open the web UI
    Then the page says "2 of 4 machines need attention:"
    When I skip to the content
    And I press Tab until focus is on the link "The last run of photos on demo-laptop failed."
    Then the page says "4 of 4 machines need attention:"
    And the page links to the page of the machine "demo-desktop" with words starting "documents on demo-desktop is overdue"
    And the page links to the page of the machine "demo-tablet" with words starting "photos on demo-tablet is overdue"
    And focus stays on the link "The last run of photos on demo-laptop failed."

  Scenario: A card's hostname is its first stop for Tab and leads to its machine's page by keyboard
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    When I open the web UI
    And I skip to the content
    And I press Tab until focus is on the link "demo-laptop"
    Then the link "demo-laptop" is the title of the card "demo-laptop", its first stop for Tab
    And the hub's own card is titled by a link to its page named by its hostname alone
    When I press Enter
    Then focus is on the main heading "demo-laptop"
    And the page's address is the page of the machine "demo-laptop"
    And the page is titled after the machine: "demo-laptop – Ladderback"

  Scenario: At 320 pixels with text at 200 percent the cards stand in one column and nothing scrolls sideways
    Given a viewport of 320 by 640 pixels
    And the reader sets the text size to 200 percent
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 1 more it left out:
      | plan      | last run  | last run minutes ago | next run in minutes |
      | documents | succeeded | 2880                 | 40                  |
    When I open the web UI
    Then the card "demo-laptop" tells "Last good backup": "2 days ago"
    And the card "demo-laptop" tells "Plans": "2, 1 scheduled"
    And the cards stand in one column, each inside the page
    And the page doesn't scroll sideways
    And the page has no accessibility violations

  Scenario: On a wide page the cards stand side by side
    Given a viewport of 1280 by 800 pixels
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    When I open the web UI
    Then the card "demo-laptop" stands beside the hub's own

  Scenario: On every card the status badge comes first after the heading, at one height across a row, then the attention mark
    Given a viewport of 1280 by 800 pixels
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan   | last run | last run minutes ago | next run in minutes |
      | photos | failed   | 120                  |                     |
    When I open the web UI
    Then the hub's own card tells its status "Not run yet" first after its heading, then the words "Needs attention: It has no plans."
    And the card "demo-laptop" tells its status "Failed" first after its heading, then the words "Needs attention: The last run of photos failed."
    And the hub's own status badge "Not run yet" and the status badge "Failed" of the card "demo-laptop" stand at one height

  # A plan's next run can move on with no operation, as when a scheduled
  # run is skipped, so no operation's change reads the hub's status again:
  # the minute's tick that finds the run past due does (#1689).
  Scenario: The hub's own card reads the hub's status again once its next run falls past due, and shows the run moved on
    Given the page's clock can be moved on
    And a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the hub plans the next run of its plan "demo-home" in 2 minutes, and once that has passed, 46 minutes after it
    When I open the web UI
    Then the hub's own card tells "Next run": "in 2 minutes"
    When the page's clock moves on 480 seconds
    Then the hub's own card tells "Next run": "in 40 minutes"

  Scenario: The hub's own Back up menu starts a backup of the plan chosen, by keyboard, and closes back to its button
    Given a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    When I open the web UI
    And I skip to the content
    And I press Tab until focus is on the hub's own Back up button
    And I press Enter
    And I press Tab until focus is on the button "Start backup of demo-home"
    And I press Enter
    Then the hub's own Back up button is collapsed
    And focus is on the hub's own Back up button
    And the polite region reads "Backup of demo-home started."
    And the hub's own card tells its status "Succeeded"
    And the page has no accessibility violations

  # The line beside the button says it, as the polite region does, once
  # (#1953); a run of the plan the card shows would take its place, so the
  # hub here runs none.
  Scenario: The hub's own card says beside its Back up button that the plan chosen by keyboard started backing up, and the button doesn't move
    Given a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the hub accepts a request to start a backup but runs nothing
    When I open the web UI
    And I skip to the content
    And I press Tab until focus is on the hub's own Back up button
    And I note where the hub's own Back up button stands
    And I press Enter
    And I press Tab until focus is on the button "Start backup of demo-home"
    And I press Enter
    Then the hub's own card says "Backup of demo-home started." beside its Back up button
    And the polite region reads "Backup of demo-home started."
    And the polite region keeps reading "Backup of demo-home started."
    And the hub's own Back up button stands where it stood
    And the hub's own Back up button is not busy, its chevron back in its place
    And focus is on the hub's own Back up button
    And the page has no accessibility violations

  Scenario: The hub's own card says beside its Back up button that the plan chosen by pointer started backing up
    Given a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the hub accepts a request to start a backup but runs nothing
    When I open the web UI
    And I press the pointer on the hub's own Back up button
    And I press the pointer on the button "Start backup of demo-home"
    Then the hub's own card says "Backup of demo-home started." beside its Back up button
    And the polite region reads "Backup of demo-home started."
    And the polite region keeps reading "Backup of demo-home started."

  # The line goes once the card shows the plan's run, as the alert does
  # (#1953): the hub queues the start only once the line was seen.
  Scenario: The line beside the hub's own Back up button that a plan's backup started goes once the plan's run shows on the card
    Given a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the hub accepts a request to start a backup at once, but queues it only once a step lets it go
    When I open the web UI
    And I skip to the content
    And I press Tab until focus is on the hub's own Back up button
    And I press Enter
    And I press Tab until focus is on the button "Start backup of demo-home"
    And I press Enter
    Then the hub's own card says "Backup of demo-home started." beside its Back up button
    When the hub queues the held start
    Then the hub's own card tells its status "Succeeded"
    And the hub's own card no longer says "Backup of demo-home started."

  Scenario: While the hub holds its answer to a start, the hub's own card says the plan's backup is starting and its Back up button is busy
    Given a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the hub holds a request to start a backup for 4 seconds, then accepts it but runs nothing
    When I open the web UI
    And I skip to the content
    And I press Tab until focus is on the hub's own Back up button
    And I note where the hub's own Back up button stands
    And I press Enter
    And I press Tab until focus is on the button "Start backup of demo-home"
    And I press Enter
    Then the hub's own card says "Starting backup of demo-home…" beside its Back up button
    And the hub's own Back up button is busy, a spinner a screen reader skips in its chevron's place
    And focus is on the hub's own Back up button
    And the hub's own Back up button stands where it stood
    When I press Enter
    Then the hub's own Back up button is collapsed
    And the hub's own card says "Backup of demo-home started." beside its Back up button
    And the hub's own Back up button is not busy, its chevron back in its place
    And the hub's own Back up button stands where it stood
    And the polite region reads "Backup of demo-home started."

  Scenario: At 320 pixels with text at 200 percent the line beside the hub's own Back up button moves nothing, and nothing scrolls sideways
    Given a viewport of 320 by 640 pixels
    And the reader sets the text size to 200 percent
    And a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the hub accepts a request to start a backup but runs nothing
    When I open the web UI
    And I skip to the content
    And I press Tab until focus is on the hub's own Back up button
    And I note where the hub's own Back up button stands
    And I press Enter
    And I press Tab until focus is on the button "Start backup of demo-home"
    And I press Enter
    Then the hub's own card says "Backup of demo-home started." beside its Back up button
    And the hub's own Back up button stands where it stood
    And the page doesn't scroll sideways
    And no text is clipped

  # A start the hub may have queued all the same is said as not confirmed,
  # never as not started, in the card whose button started it (#1954).
  Scenario: The hub's own card says a start the hub doesn't answer wasn't confirmed, naming the plan, and nothing above the cards says so
    Given a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the hub doesn't answer a request to start a backup
    When I open the web UI
    And I skip to the content
    And I press Tab until focus is on the hub's own Back up button
    And I press Enter
    And I press Tab until focus is on the button "Start backup of demo-home"
    And I press Enter
    Then the hub's own card shows a warning alert "The hub didn't confirm the backup of demo-home within 15 seconds. It may still start: if this card doesn't show it running soon, start it again." between its facts and its Back up button
    And the assertive region reads "The hub didn't confirm the backup of demo-home within 15 seconds. It may still start: if this card doesn't show it running soon, start it again."
    And no alert stands above the cards
    And focus is on the hub's own Back up button
    When I press Enter
    Then the button "Start backup of demo-home" can be pressed again
    And the page has no accessibility violations

  Scenario: The hub's own card's sentence that a start wasn't confirmed goes once the plan's run shows on the card
    Given a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the hub holds a request to start a backup until a step lets it go, then queues it all the same
    When I open the web UI
    And I skip to the content
    And I press Tab until focus is on the hub's own Back up button
    And I press Enter
    And I press Tab until focus is on the button "Start backup of demo-home"
    And I press Enter
    Then the hub's own card shows a warning alert "The hub didn't confirm the backup of demo-home within 15 seconds. It may still start: if this card doesn't show it running soon, start it again." between its facts and its Back up button
    When the hub queues the held start
    Then the hub's own card tells its status "Succeeded"
    And the hub's own card shows no alert, and its Back up button no description

  Scenario: The hub's own card says a start the hub refused, naming the plan, with the hub's own reason
    Given a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the hub refuses a request to start a backup of "demo-home", one already waiting
    When I open the web UI
    And I skip to the content
    And I press Tab until focus is on the hub's own Back up button
    And I press Enter
    And I press Tab until focus is on the button "Start backup of demo-home"
    And I press Enter
    Then the hub's own card shows an error alert "The backup of demo-home didn't start. A backup of plan demo-home is already waiting for its turn, so no other was started. It will back up the files as they are when it starts." between its facts and its Back up button
    And the assertive region reads "The backup of demo-home didn't start. A backup of plan demo-home is already waiting for its turn, so no other was started. It will back up the files as they are when it starts."
    And no alert stands above the cards
    And the page has no accessibility violations

  Scenario: The hub's own card says a start wasn't confirmed when the hub refuses its token and then doesn't answer the read of a fresh one
    Given a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the hub refuses the token of a request to start a backup after 10 seconds, then doesn't answer the page's read of its session
    When I open the web UI
    And I skip to the content
    And I press Tab until focus is on the hub's own Back up button
    And I press Enter
    And I press Tab until focus is on the button "Start backup of demo-home"
    And I press Enter
    Then the hub's own card shows a warning alert "The hub didn't confirm the backup of demo-home within 15 seconds. It may still start: if this card doesn't show it running soon, start it again." between its facts and its Back up button
    And the page said so within 19 seconds of the hub getting the start
    And focus is on the hub's own Back up button
    When I press Enter
    Then the button "Start backup of demo-home" can be pressed again

  Scenario: The hub's own Back up menu gives a start refused for its token one patience in all, the start sent again included
    Given a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the hub refuses the token of a request to start a backup after 10 seconds, then doesn't answer the start sent again
    When I open the web UI
    And I skip to the content
    And I press Tab until focus is on the hub's own Back up button
    And I press Enter
    And I press Tab until focus is on the button "Start backup of demo-home"
    And I press Enter
    Then the hub's own card shows a warning alert "The hub didn't confirm the backup of demo-home within 15 seconds. It may still start: if this card doesn't show it running soon, start it again." between its facts and its Back up button
    And the page said so within 19 seconds of the hub getting the start
    And focus is on the hub's own Back up button
    When I press Enter
    Then the button "Start backup of demo-home" can be pressed again

  Scenario Outline: The hub's own Back up menu opens inside the window on a narrow page, at <size> percent text
    Given a viewport of 320 by 640 pixels
    And the reader sets the text size to <size> percent
    And a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    When I open the web UI
    And I skip to the content
    And I press Tab until focus is on the hub's own Back up button
    And I press Enter
    Then the menu of the hub's own Back up button lies inside the window
    And the hub's own Back up button is the last control of its card

    Examples:
      | size |
      | 100  |
      | 200  |

  # At 390 by 844 with the card scrolled to its end, the menu opened wholly
  # below the window (#1956); a panel at the window's foot opens over its
  # button (#1930).
  Scenario: On a 390 by 844 pixel phone, the hub's own Back up button at the window's foot opens its whole menu inside the window
    Given a viewport of 390 by 844 pixels
    And a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And a machine named "demo-laptop" is approved on the hub
    And a machine named "demo-nas" is approved on the hub
    And a machine named "demo-desktop" is approved on the hub
    When I open the web UI
    And I skip to the content
    And I press Tab until focus is on the hub's own Back up button
    And the page scrolls until the hub's own Back up button stands at the window's foot
    And I press Enter
    Then the whole menu of the hub's own Back up button lies inside the window
    And focus is on the hub's own Back up button

  Scenario: A hub with no plan has no Back up menu on its card
    Given a hub with sign-in off
    When I open the web UI
    Then the hub's own card has no link but its title's, and no button

  Scenario: A paired machine's card has no Back up menu
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    When I open the web UI
    Then the card "demo-laptop" has the link "demo-laptop" and no button

  Scenario: A dashboard the hub didn't answer says so politely, and asks again until it does
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And the hub fails its first two answers about its machines
    When I open the web UI
    Then the page says "The hub didn't answer, so its machines can't be shown. The page asks again in a few seconds."
    And the page doesn't show "at a glance"
    And the polite region reads "The hub didn't answer, so its machines can't be shown. The page asks again in a few seconds."
    And the polite region keeps reading "The hub didn't answer, so its machines can't be shown. The page asks again in a few seconds."
    And the page shows the machine "demo-laptop"

  Scenario: A dashboard shows the approved machines while the hub doesn't say which machine it is, says so politely, and shows its own card once it does
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And the hub doesn't answer when asked which machine it is
    When I open the web UI
    Then the page says "The hub didn't say which machine it is, so this hub's own machine can't be shown. The page asks again in a few seconds."
    And the polite region reads "The hub didn't say which machine it is, so this hub's own machine can't be shown. The page asks again in a few seconds."
    And the polite region keeps reading "The hub didn't say which machine it is, so this hub's own machine can't be shown. The page asks again in a few seconds."
    And the page shows the machine "demo-laptop"
    And the page has no accessibility violations
    When the hub answers when asked which machine it is
    Then the first card is the hub's own, marked "This hub"
    And the page no longer says "The hub didn't say which machine it is, so this hub's own machine can't be shown. The page asks again in a few seconds."

  Scenario: A machine approved while the dashboard is open shows at once, and a pause holds the page until it resumes
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And a machine named "demo-desktop" waits for approval on the hub
    When I open the web UI
    Then the page shows the machine "demo-laptop"
    When I skip to the content
    And I press Tab until focus is on the button "Pause live updates"
    And I press Enter
    And a person approves "demo-desktop" on another page of the hub
    Then the button "Pause live updates" is described by "Live updates are paused. One change is waiting."
    And the page shows no machine named "demo-desktop"
    And focus stays on the button "Pause live updates"
    When I press Enter
    Then the polite region reads "Live updates are on again. One machine changed while they were paused."
    And the page shows the machine "demo-desktop"
    And the page has no live region but the announcer's

  Scenario: A hub's start page says its notices first, then shows each machine's card
    Given a hub with sign-in off
    And the agent found its data folder was copied from another computer
    And a machine named "demo-laptop" is approved on the hub
    When I open the web UI
    Then the main heading reads "Dashboard"
    And the page is titled "Dashboard – Ladderback"
    And the page shows the machine "demo-laptop"
    And the page says the data folder came from another computer
    And the region "This data folder came from another computer" comes before the cards
    And the page doesn't show "There are no plans yet"
    And the page has no accessibility violations

  # The page answers first (DESIGN.md's Overview; #1883): Pause live
  # updates in the heading's row, where nothing live moves it, then the
  # notices, then the sentence that says where the machines stand, at the
  # label's weight in the text's own size, never a hero number (The Flat
  # Ledger Rule), then the cards. What the page shows and in what order is
  # said only while no machine is approved, and in the guide.
  Scenario: Pause live updates comes after the heading, then the sentence first after the notices, at the label's weight, then the cards
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    When I open the web UI
    Then the page says "1 of 2 machines needs attention:"
    And the first paragraph after the page's notices says "1 of 2 machines needs attention:"
    And the sentence "1 of 2 machines needs attention:" stands at the label's weight, in the text's own size
    And the button "Pause live updates" comes before the sentence "1 of 2 machines needs attention:"
    And the button "Pause live updates" comes before the cards
    And the page doesn't show "at a glance"
    And the page has no accessibility violations

  # Pause live updates stands in the heading's row, so neither the first
  # read's answer nor a machine that comes to need attention moves it from
  # under the reader's pointer (#1883).
  Scenario: Pause live updates stays where it stands from the first load to the cards, and as a machine comes to need attention
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | last success minutes ago | next run in minutes | overdue in seconds |
      | documents | succeeded | 60                   | 60                       | 1                   | 8                  |
    And the hub holds back its answers to the dashboard's first readings of the hub's machines
    When I open the web UI
    Then the page says "Loading the machines…"
    And the page doesn't show "at a glance"
    When I note where the button "Pause live updates" stands
    And the hub gives the answers it held back to the dashboard's readings of the hub's machines
    Then the card "demo-laptop" has no attention mark
    And the button "Pause live updates" stands where it stood
    And the card "demo-laptop" is marked as needing attention, its words starting "documents is overdue"
    And the button "Pause live updates" stands where it stood

  # Narrow, the default page width, is 60rem: about 129 characters a line
  # at 1440 pixels without a measure of the paragraph's own (#1563); Full
  # width's own bound on a paragraph, 70ch, about 97 (page_width.rs).
  Scenario Outline: With no machine approved the page says what it shows after the sentence, in lines of a readable length, in <width>
    Given a viewport of 1440 by 900 pixels
    And the page width chosen in this browser is "<width>"
    And a hub with sign-in off
    When I open the web UI
    Then the page says "This machine needs attention:"
    And the first paragraph after the page's notices says "This machine needs attention:"
    And the sentence "This machine needs attention:" comes before the paragraph starting "Each machine at a glance"
    And no line of the paragraph starting "Each machine at a glance" runs past 80 characters

    Examples:
      | width      |
      | Narrow     |
      | Full width |

  Scenario: The sentence that stands in for the hub's own card it couldn't read runs in lines of a readable length
    Given a viewport of 1440 by 900 pixels
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And the hub doesn't answer when asked for its own machine's status
    When I open the web UI
    Then the page says "The hub didn't answer for its own machine's status, so that machine can't be shown, and it counts as needing attention. The page asks again in a few seconds."
    And no line of the paragraph starting "The hub didn't answer for its own machine's status" runs past 80 characters

  # The sentence stood at about 500 pixels on a 390 by 844 phone, and the
  # hub's card, its Back up menu last, below the fold (#1883). The promise is
  # for a hub past its one-time setup: while its Recovery Kit waits, the kit's
  # banner may push the card below the fold (#1467).
  Scenario: On a 390 by 844 pixel phone the sentence and the hub's own card, to its Back up menu, stand on the first screen
    Given a viewport of 390 by 844 pixels
    And a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the plan "demo-home" has been backed up 1 times
    And a machine named "demo-laptop" is approved on the hub
    And the hub's Recovery Kit has been confirmed
    When I open the web UI
    Then the page says "None of 2 machines needs attention."
    And the sentence "None of 2 machines needs attention." stands on the first screen
    And the button "Pause live updates" comes before the sentence "None of 2 machines needs attention."
    And the hub's own Back up button stands on the first screen
    And the page doesn't scroll sideways

  Scenario: At 320 pixels with text at 200 percent and no machine approved, Pause live updates and the sentence come first and nothing scrolls sideways
    Given a viewport of 320 by 640 pixels
    And the reader sets the text size to 200 percent
    And a hub with sign-in off
    When I open the web UI
    Then the page says "This machine needs attention:"
    And the sentence "This machine needs attention:" comes before the paragraph starting "Each machine at a glance"
    And the button "Pause live updates" comes before the sentence "This machine needs attention:"
    And the page doesn't scroll sideways
    And no text is clipped
    And the page has no accessibility violations

  Scenario: The product name in the banner leads a hub's reader to its machines, by keyboard, where the link Machines is current
    Given a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the plan "demo-home" has been backed up 1 times
    And a machine named "demo-laptop" is approved on the hub
    When I open the address "/operations"
    And I press Tab until focus is on the link "Ladderback"
    And I press Enter
    Then focus is on the main heading "Dashboard"
    And the page shows the machine "demo-laptop"
    And the link "Machines" in the banner is marked as the current page
    And the link "Ladderback" is not the current page, drawn in the weight of the text around it
    And the page is titled "Dashboard – Ladderback"
    And the page has no accessibility violations

  Scenario: A hub's old dashboard address leads to its start page
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    When I open the address "/dashboard"
    Then the page shows the machine "demo-laptop"
    And the page's address is "/"
    And the main heading reads "Dashboard"
    And the page is titled "Dashboard – Ladderback"

  Scenario: The dashboard's address is a page not found on a machine that isn't a hub
    When I open the address "/dashboard"
    Then the main heading reads "Page not found"
    And the page is titled "Page not found – Ladderback"
    And the page has no accessibility violations

  Scenario: The Machines tab leads to the hub's start page, where the machines are
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the link "See the machines on the dashboard"
    And I press Enter
    Then focus is on the main heading "Dashboard"
    And the page's address is "/"
    And the page shows the machine "demo-laptop"

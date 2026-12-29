@ui
Feature: Maintenance of a repository on the Snapshots page
  The Snapshots page shows a repository's history grouped by owner: a section
  for each plan of this agent, and apart from them the orphaned history no
  plan of this agent owns. A forget, an adoption, a prune and a check are
  each reviewed in a dialog before they run, and nothing changes until the
  review is confirmed. The journeys use the keyboard alone, against a daemon
  this run started with a demo plan and a scratch repository, so every
  backup, forget and prune they start is real. Maintenance from this agent
  is turned on or off on the same page, each after a dialog that says what
  it means. A repository left to Ladderback warns that restic and the rustic
  command line must not maintain it, and one left to nobody says so for when
  Ladderback maintains it from another machine (I5). Unmanaged history and
  canceling a running maintenance are not tried here.

  Scenario: The snapshots page groups a repository's history under its plan
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 2 times
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the page shows the section heading "Plan home"
    And the plan "home" shows 2 snapshot rows

  Scenario: The repository picker marks the repository it shows, by weight and aria-current
    Given a demo plan "home" with a tiny scratch repository
    And the repository "copy" is also configured with a tiny scratch repository
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    Then the button "demo" is not marked as current, drawn at its resting weight
    When I press Enter
    Then the button "demo" is marked as current, drawn bolder
    And the button "copy" is not marked as current, drawn at its resting weight
    When I press Shift+Tab until focus is on the button "copy"
    And I press Enter
    Then the button "copy" is marked as current, drawn bolder
    And the button "demo" is not marked as current, drawn at its resting weight

  Scenario: A repository this agent does not maintain shows its history and says why it offers no maintenance
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 2 times
    And the plan "home" is now called "away"
    And the repository "demo" has no maintenance setting
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the page shows the section heading "Orphaned history"
    And the page lists 2 snapshots
    And the main content shows the line "This machine does not maintain this repository, so it cannot forget, prune or check it, or adopt history into its plans."
    And the page offers no button "Forget snapshots"
    And the page offers no button "Prune unused data"
    And the page offers no button "Check the repository"
    And the page offers no adoption button into the plan "away"
    And the page shows an information alert containing "If Ladderback maintains this repository from another machine, don't run forget, prune, rewrite or repair on it with restic or the rustic command line. Only one place may maintain a repository, and a restic prune deletes at once data that Ladderback keeps for a while in case a backup still needs it, which can break snapshots."
    And the page shows no warning alert containing "restic"

  Scenario: A paired machine's paused maintenance is shown on the repository as a warning, by keyboard alone
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 2 times
    And the daemon says maintenance of "demo" from this machine is paused since "2026-11-01T12:00:00Z"
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the page shows a warning alert containing "Maintenance from this machine has been paused since Nov 1, 2026, because its hub hasn't granted it a lease on this repository yet."
    And the page offers the button "Forget snapshots"
    And the page has no accessibility violations

  Scenario: A paired machine whose claim the hub refused names the machine that maintains the repository, and stops maintaining it by keyboard alone
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 2 times
    And the daemon says the hub refused this machine's claim of "demo" on "2026-11-03T12:00:00Z", paused since "2026-11-01T12:00:00Z", as "Nick's NAS" maintains it
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the page shows a warning alert containing "Nick's NAS maintains this repository, so the hub refused this machine's claim on Nov 3, 2026. Maintenance from this machine has been paused since Nov 1, 2026. Stop maintaining it from this machine, or set its maintenance to hub."
    And the page has no accessibility violations
    When I press Tab until focus is on the button "Stop maintaining from this machine"
    And I press Enter
    Then the dialog "Stop maintaining demo from this machine" opens with focus inside it
    When I press Tab until focus is on the button "Turn off maintenance"
    And I press Enter
    Then the polite region comes to contain "This machine no longer maintains demo."

  Scenario: A repository this machine maintains warns that restic and the rustic command line must not maintain it
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 2 times
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the page shows a warning alert containing "Leave this repository's maintenance to Ladderback: don't run forget, prune, rewrite or repair on it with restic or the rustic command line. Only one place may maintain a repository, and Ladderback can't stop them. A restic prune deletes at once data that Ladderback keeps for a while in case a backup still needs it, which can break snapshots. A restic check is safe, but don't run the prune it suggests."
    And the page has no accessibility violations

  Scenario: A repository left to the hub to maintain warns that restic must not maintain it too
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 2 times
    And the repository "demo" is left to the hub to maintain
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the main content shows the line "This machine does not maintain this repository, so it cannot forget, prune or check it, or adopt history into its plans."
    And the page shows a warning alert containing "Leave this repository's maintenance to Ladderback: don't run forget, prune, rewrite or repair on it with restic or the rustic command line."

  Scenario: Maintenance from this agent is turned on after a warning that only one place may maintain a repository
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 2 times
    And the repository "demo" has no maintenance setting
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Maintain from this machine"
    And I press Enter
    Then the dialog "Maintain demo from this machine" opens with focus inside it
    And focus is on the button "Cancel"
    And the dialog "Maintain demo from this machine" says "Only one place may maintain a repository"
    When I press Escape
    Then the dialog "Maintain demo from this machine" is closed
    And focus is on the button "Maintain from this machine"
    And the page offers no button "Forget snapshots"
    When I press Enter
    And I press Tab until focus is on the button "Turn on maintenance"
    And I press Enter
    Then the dialog "Maintain demo from this machine" is closed
    And the polite region comes to contain "This machine now maintains demo."
    And the page offers the button "Forget snapshots"
    And the page offers the button "Stop maintaining from this machine"
    And the page shows a warning alert containing "Leave this repository's maintenance to Ladderback"
    And the page shows no information alert containing "If Ladderback maintains this repository from another machine"

  Scenario: A paired machine that turns maintenance on for a repository its hub doesn't lease is shown paused at once
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 2 times
    And the repository "demo" has no maintenance setting
    And the daemon says maintenance of "demo" from this machine is paused since "2026-11-01T12:00:00Z" once it maintains it
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Maintain from this machine"
    And I press Enter
    And I press Tab until focus is on the button "Turn on maintenance"
    And I press Enter
    Then the polite region comes to contain "This machine now maintains demo."
    And the page shows a warning alert containing "Maintenance from this machine has been paused since Nov 1, 2026, because its hub hasn't granted it a lease on this repository yet."

  Scenario: Maintenance from this agent is turned off after saying what stops
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 2 times
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Stop maintaining from this machine"
    And I press Enter
    Then the dialog "Stop maintaining demo from this machine" opens with focus inside it
    And focus is on the button "Cancel"
    And the dialog "Stop maintaining demo from this machine" says "nothing removes old snapshots until another place maintains it"
    When I press Tab until focus is on the button "Turn off maintenance"
    And I press Enter
    Then the dialog "Stop maintaining demo from this machine" is closed
    And the polite region comes to contain "This machine no longer maintains demo."
    And the main content shows the line "This machine does not maintain this repository, so it cannot forget, prune or check it, or adopt history into its plans."
    And the page offers no button "Forget snapshots"
    And the page offers the button "Maintain from this machine"
    And the page shows an information alert containing "If Ladderback maintains this repository from another machine"
    And the page shows no warning alert containing "Leave this repository's maintenance to Ladderback"

  Scenario: A change of who maintains a repository the daemon refuses is said in an error alert of the dialog's own, which stays open
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 2 times
    And the daemon refuses each change of who maintains a repository
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Stop maintaining from this machine"
    And I press Enter
    And I press Tab until focus is on the button "Turn off maintenance"
    And I press Enter
    Then the dialog "Stop maintaining demo from this machine" alerts "could not read or write its configuration file /etc/ladderback/config.toml"
    And the page shows an error alert containing "could not read or write its configuration file /etc/ladderback/config.toml"
    And the page has no accessibility violations
    When I press Escape
    Then focus is on the button "Stop maintaining from this machine"
    And the assertive region stays empty

  Scenario: The dialog that turns maintenance on has no accessibility violations
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 2 times
    And the repository "demo" has no maintenance setting
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Maintain from this machine"
    And I press Enter
    Then the dialog "Maintain demo from this machine" opens with focus inside it
    And the page has no accessibility violations

  Scenario: A forget is reviewed before it runs and changes nothing until it is confirmed
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" keeps the last 1 snapshots
    And the plan "home" has been backed up 3 times
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Forget snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" opens with focus inside it
    And focus is on the button "Cancel"
    And the dialog "Forget snapshots of demo" says "home"
    And the dialog "Forget snapshots of demo" offers the button "Forget 2 snapshots"
    When I press Escape
    Then the dialog "Forget snapshots of demo" is closed
    And focus is on the button "Forget snapshots"
    And the plan "home" shows 3 snapshot rows

  Scenario: A review of a forget has no accessibility violations
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" keeps the last 1 snapshots
    And the plan "home" has been backed up 3 times
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Forget snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" opens with focus inside it
    And the page has no accessibility violations

  Scenario: Confirming a forget removes what the review named and announces it
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" keeps the last 1 snapshots
    And the plan "home" has been backed up 3 times
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Forget snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" opens with focus inside it
    When I press Tab until focus is on the button "Forget 2 snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" is closed
    And the polite region comes to contain "Forget finished."
    And the plan "home" shows 1 snapshot rows

  Scenario: A forget with nothing to remove offers only to close the review
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" keeps the last 5 snapshots
    And the plan "home" has been backed up 2 times
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Forget snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" opens with focus inside it
    And the dialog "Forget snapshots of demo" offers only the button "Close"
    When I press Enter
    Then the dialog "Forget snapshots of demo" is closed
    And the plan "home" shows 2 snapshot rows

  Scenario: A forget review names the history it leaves alone
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 2 times
    And the plan "home" is now called "away"
    And the plan "away" has been backed up 3 times
    And the plan "away" keeps the last 1 snapshots
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Forget snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" opens with focus inside it
    And the dialog "Forget snapshots of demo" says "orphaned"
    And the dialog "Forget snapshots of demo" offers the button "Forget 2 snapshots"

  Scenario: A repository holding snapshots from another host warns of it on the page and in the review
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" keeps the last 1 snapshots
    And the plan "home" has been backed up 2 times
    And another machine called "demo-desktop" has backed up the plan "home" once
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the main content warns "This repository holds snapshots from another host, demo-desktop. Ladderback forgets and prunes it from here, and cannot tell whether that host does too. Make sure only one machine maintains it."
    When I press Tab until focus is on the button "Forget snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" opens with focus inside it
    And the dialog "Forget snapshots of demo" is described as saying "This repository holds snapshots from another host, demo-desktop. Ladderback forgets and prunes it from here, and cannot tell whether that host does too. Make sure only one machine maintains it."
    And the page has no accessibility violations

  Scenario: History no plan of this agent owns is listed under its own heading
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 2 times
    And the plan "home" is now called "away"
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the page shows the section heading "Orphaned history"

  Scenario: Adopting orphaned history is reviewed, then rewrites it into the plan
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 2 times
    And the plan "home" is now called "away"
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the adoption button into the plan "away"
    And I press Enter
    Then the dialog "Adopt history into away" opens with focus inside it
    And focus is on the button "Cancel"
    When I press Tab until focus is on the button "Adopt 2 snapshots"
    And I press Enter
    Then the dialog "Adopt history into away" is closed
    And the plan "away" shows 2 snapshot rows
    And the page shows no section heading "Orphaned history"

  Scenario: A prune review of data written moments ago marks nothing yet, and offers no prune
    Given a demo plan "home" with a tiny scratch repository
    And the repository holds data no snapshot uses
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Prune unused data"
    And I press Enter
    Then the dialog "Prune demo" opens with focus inside it
    And the dialog "Prune demo" says "marked"
    And the dialog "Prune demo" offers only the button "Close"

  Scenario: A check review says it changes nothing, then the check runs
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 1 times
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Check the repository"
    And I press Enter
    Then the dialog "Check demo" opens with focus inside it
    And the dialog "Check demo" says "changes nothing"
    When I press Tab until focus is on the button "Start check"
    And I press Enter
    Then the dialog "Check demo" is closed
    And the polite region comes to contain "Check finished. It found nothing wrong."

  Scenario: A check that finds a pack no index lists counts it and names no repair command
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 1 times
    And a backup killed before it saved its index left a pack in the repository that no index lists
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Check the repository"
    And I press Enter
    Then the dialog "Check demo" opens with focus inside it
    When I press Tab until focus is on the button "Start check"
    And I press Enter
    Then the dialog "Check demo" is closed
    And the polite region comes to contain "It found one thing to tidy"
    And the main content shows a line containing "that no index lists"
    And the main content shows a line containing "adds it to the index when it ends"
    And the main content names no other program and no repair command

  Scenario: A check that finds a pack the index lists at another size says so in exact bytes and names no repair command
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 1 times
    And a pack of the repository is 7 bytes longer than the index lists it
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Check the repository"
    And I press Enter
    Then the dialog "Check demo" opens with focus inside it
    When I press Tab until focus is on the button "Start check"
    And I press Enter
    Then the dialog "Check demo" is closed
    And the main content shows a line containing "bytes, but the repository holds it at"
    And the main content shows a line containing "Don't repair the index with another program"
    And the main content names no other program and no repair command

  Scenario: A repository's last check is shown, and shown anew once a check ends, by keyboard alone
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 1 times
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the main content shows the line "No check of this repository has run to its end on this machine yet."
    When I press Tab until focus is on the button "Check the repository"
    And I press Enter
    Then the dialog "Check demo" opens with focus inside it
    When I press Tab until focus is on the button "Start check"
    And I press Enter
    Then the dialog "Check demo" is closed
    And the polite region comes to contain "Check finished. It found nothing wrong."
    And the main content shows a line containing "It read the structure of the repository only."
    And the main content shows the line "It found nothing wrong."
    And the main content shows no line "No check of this repository has run to its end on this machine yet."

  Scenario: A repository whose scheduled prunes were skipped three times in a row needs attention, said in a warning alert
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 1 times
    And the daemon says the scheduled prunes of "demo" were skipped three times in a row, the last because "held-by-backups"
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the page shows a warning alert containing "Needs attention: this repository's scheduled prune didn't run at least three times in a row, each time skipped or refused, the last skip on Nov 28, 2026"
    And the page shows a warning alert containing "Backups to it were still running when the next one came due."
    And the page has no accessibility violations

  # I11 (decisions 223 and 231, #2233): a repository whose index is
  # incomplete needs attention until a check finds it whole. The page says
  # so assertively, with its next step and the guide's section on damage,
  # and nothing dismisses it.
  Scenario: A repository whose index is incomplete says what to do about it, by keyboard alone
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 1 times
    And the daemon says the index of "demo" is incomplete
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the page shows a warning alert containing "Needs attention: the index of this repository doesn't list data a snapshot uses, so that snapshot may not restore whole."
    And the page shows a warning alert containing "Check the repository now: only a check that finds the index whole ends this."
    And the assertive region comes to contain "the index of this repository doesn't list data a snapshot uses"
    And the link "What to do about damage, in the guide on GitHub (goes to another site)" leads to the section "What to do about damage" of "docs/guide/check-finds-damage.md" in this release
    And the page has no accessibility violations
    When I press Tab until focus is on the link "What to do about damage, in the guide on GitHub (goes to another site)"
    And I press Tab until focus is on the button "Check demo now"
    And I press Enter
    Then the dialog "Check demo" opens with focus inside it

  # I11, decision 231: only a check on a machine that maintains the
  # repository ends the condition, so one that doesn't says to maintain it
  # here first, and offers no check it can't run.
  Scenario: A repository whose index is incomplete and that this machine doesn't maintain says to maintain it here first
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 1 times
    And the repository "demo" has no maintenance setting
    And the daemon says the index of "demo" is incomplete
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the page shows a warning alert containing "Needs attention: the index of this repository doesn't list data a snapshot uses"
    And the page shows a warning alert containing "For now, only a check on this machine ends this: maintain the repository from this machine, then check it."
    And the link "What to do about damage, in the guide on GitHub (goes to another site)" leads to the section "What to do about damage" of "docs/guide/check-finds-damage.md" in this release
    And the page offers no button "Check demo now"

  # I11: the alert stands for the condition, so it goes once the daemon no
  # longer says it, as after a check that finds the index whole.
  Scenario: The alert about an incomplete index goes once the daemon no longer says the index is incomplete
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 1 times
    And the daemon says the index of "demo" is incomplete
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the page shows a warning alert containing "Needs attention: the index of this repository doesn't list data a snapshot uses"
    When the daemon no longer says the index of "demo" is incomplete
    And I press Shift+Tab until focus is on the button "demo"
    And I press Enter
    Then the page comes to show no warning alert containing "index of this repository"
    And the page offers no link "What to do about damage, in the guide on GitHub (goes to another site)"
    And the page offers no button "Check demo now"

  # A check run from the alert that finds the index whole takes the alert
  # away with the button that held focus; focus goes to the maintenance
  # heading, never to the page, even when the status read that took the alert
  # away is answered after the history (A1).
  Scenario: A check from the alert that ends the incomplete index leaves focus on the maintenance heading
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 1 times
    And the daemon says the index of "demo" is incomplete
    And the daemon answers each read of its status only after the history read with it
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Check demo now"
    And I press Enter
    Then the dialog "Check demo" opens with focus inside it
    When the daemon no longer says the index of "demo" is incomplete
    And I press Tab until focus is on the button "Start check"
    And I press Enter
    Then the dialog "Check demo" is closed
    And the polite region comes to contain "Check finished. It found nothing wrong."
    And the page comes to show no warning alert containing "index of this repository"
    And focus is on the heading "Maintenance of demo"

  # Decision 231: a repository can need attention for several conditions at
  # once, and one check ends each a check ends, so the page offers that check
  # once, after every alert, and closing its review returns focus to it (A1).
  Scenario: A repository with an incomplete index and missing packs offers one check, and focus returns to it
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 1 times
    And the daemon says the index of "demo" is incomplete and packs of it are missing
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the page shows a warning alert containing "Needs attention: the index of this repository doesn't list data a snapshot uses"
    And the page shows a warning alert containing "Needs attention: some packs the index of this repository lists are gone from its storage"
    And the page offers exactly one button "Check demo now"
    When I press Tab until focus is on the button "Check demo now"
    And I press Enter
    Then the dialog "Check demo" opens with focus inside it
    When I press Escape
    Then the dialog "Check demo" is closed
    And focus is on the button "Check demo now"
    And the page offers exactly one button "Check demo now"

  # I11 (decisions 223 and 231, #2234): a repository missing packs
  # needs attention until a check finds them all. The page says so
  # assertively, with its next step and the guide's section on damage, and
  # nothing dismisses it.
  Scenario: A repository missing packs says what to do about it, by keyboard alone
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 1 times
    And the daemon says packs of "demo" are missing
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the page shows a warning alert containing "Needs attention: some packs the index of this repository lists are gone from its storage or aren't the size the index says, so snapshots that use them may not restore whole."
    And the page shows a warning alert containing "Check that the disk or the service the repository is on still holds its files, then check the repository: only a check that finds every pack ends this."
    And the assertive region comes to contain "some packs the index of this repository lists are gone from its storage"
    And the link "What to do about damage, in the guide on GitHub (goes to another site)" leads to the section "What to do about damage" of "docs/guide/check-finds-damage.md" in this release
    And the page has no accessibility violations
    When I press Tab until focus is on the link "What to do about damage, in the guide on GitHub (goes to another site)"
    And I press Tab until focus is on the button "Check demo now"
    And I press Enter
    Then the dialog "Check demo" opens with focus inside it

  # I11, decision 231: only a check on a machine that maintains the
  # repository ends the condition, so one that doesn't says to maintain it
  # here first, and offers no check it can't run.
  Scenario: A repository missing packs that this machine doesn't maintain says to maintain it here first
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 1 times
    And the repository "demo" has no maintenance setting
    And the daemon says packs of "demo" are missing
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the page shows a warning alert containing "Needs attention: some packs the index of this repository lists are gone from its storage"
    And the page shows a warning alert containing "For now, only a check on this machine ends this: maintain the repository from this machine, then check it."
    And the link "What to do about damage, in the guide on GitHub (goes to another site)" leads to the section "What to do about damage" of "docs/guide/check-finds-damage.md" in this release
    And the page offers no button "Check demo now"

  # #2446 (decision 255, points 11 and 12): a scheduled prune ends it, never
  # a check or a person, so the alert says what ends it and offers nothing.
  Scenario: A repository restic is writing to says its scheduled prunes are refused and what ends that, and offers no check
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 1 times
    And the daemon says restic is writing to "demo"
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the page shows a warning alert containing "Needs attention: a scheduled prune found restic writing to this repository and was refused. Nothing dismisses this."
    And the page shows a warning alert containing "A later scheduled prune ends this once restic has stopped: 7 days after its last snapshot, and once its lock on the repository is gone."
    And the assertive region comes to contain "a scheduled prune found restic writing to this repository and was refused"
    And the page offers no button "Check demo now"
    And the page has no accessibility violations

  # Such a storage never shows that restic stopped, so the alert names the
  # one thing that ends it there.
  Scenario: A repository restic was writing to whose locks can't be seen says so, and what ends that
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 1 times
    And the daemon says restic was writing to "demo", whose locks can't be seen now
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the page shows a warning alert containing "Needs attention: a scheduled prune found restic writing to this repository, and Ladderback can't see restic's locks there now, so it can't tell whether restic has stopped."
    And the page shows a warning alert containing "Make sure restic isn't running against the repository while it's pruned. While its locks can't be seen, as on a REST server or through rclone, this ends only once this machine no longer prunes the repository on a schedule."
    And the assertive region comes to contain "it can't tell whether restic has stopped"
    And the page offers no button "Check demo now"
    And the page has no accessibility violations

  Scenario: A forget whose plan would keep nothing is refused when it is reviewed, in an error alert said assertively
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 1 times
    And the plan "home" keeps the last 0 snapshots
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Forget snapshots"
    And I press Enter
    Then the page shows an error alert containing "would keep none of its snapshots"
    And the assertive region comes to contain "would keep none of its snapshots"

  Scenario: The snapshots page with a repository's history has no accessibility violations
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 2 times
    And the plan "home" is now called "away"
    And the plan "away" has been backed up 1 times
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the page shows the section heading "Plan away"
    And the page shows the section heading "Orphaned history"
    And the page has no accessibility violations

  # Every answer of the daemon arrives late in the next two scenarios, so each
  # wait of the page lasts long enough to be read.
  Scenario: The waits before a review are shown and announced
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" keeps the last 5 snapshots
    And the plan "home" has been backed up 2 times
    And the daemon's answers to the UI are delayed by 3 seconds
    When I open the address "/snapshots"
    Then the page shows the button "demo"
    When I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the page shows the paragraph "Loading…"
    When I press Tab until focus is on the button "Forget snapshots"
    And I press Enter
    Then the polite region comes to contain "Preparing the review…"
    And the dialog "Forget snapshots of demo" opens with focus inside it

  Scenario: A review that is being confirmed says so and cannot be dismissed
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" keeps the last 1 snapshots
    And the plan "home" has been backed up 3 times
    And the daemon's answers to the UI are delayed by 3 seconds
    When I open the address "/snapshots"
    Then the page shows the button "demo"
    When I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Forget snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" opens with focus inside it
    When I press Tab until focus is on the button "Forget 2 snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" says "Starting the forget"
    And the dialog "Forget snapshots of demo" has its button "Forget 2 snapshots" unavailable
    And the dialog "Forget snapshots of demo" has its button "Cancel" unavailable
    When I press Escape
    Then the dialog "Forget snapshots of demo" stays open
    And the dialog "Forget snapshots of demo" is closed
    And the polite region comes to contain "A forget is running."

  Scenario: The start of a forget is announced
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" keeps the last 1 snapshots
    And the plan "home" has been backed up 3 times
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Forget snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" opens with focus inside it
    When I press Tab until focus is on the button "Forget 2 snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" is closed
    And the polite region comes to contain "A forget is running."

  # The page says at once that the run waits, from the start's answer, before
  # it reads the run.
  Scenario: The start of a forget that waits for its turn is announced as waiting
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" keeps the last 1 snapshots
    And the plan "home" has been backed up 3 times
    And the daemon answers each maintenance start as waiting for its turn
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Forget snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" opens with focus inside it
    When I press Tab until focus is on the button "Forget 2 snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" is closed
    And the polite region comes to contain "A forget is waiting for its turn."
    And the main content shows the line "A forget is waiting for its turn."

  # The button that cancels the run is drawn once for it, so focus stays on it
  # when the run's turn comes and the line says it runs (A1).
  Scenario: Focus stays on the run's Cancel button when its turn comes
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" keeps the last 1 snapshots
    And the plan "home" has been backed up 3 times
    And the daemon answers each maintenance start as waiting for its turn
    And each read of a maintenance run says it is running
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Forget snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" opens with focus inside it
    When I press Tab until focus is on the button "Forget 2 snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" is closed
    And the main content shows the line "A forget is waiting for its turn."
    When I press Tab until focus is on the button "Cancel the run"
    Then the main content shows the line "A forget is running."
    And focus stays on the button "Cancel the run"

  # What the engine says is English whatever the language of the page, and the
  # page marks it so.
  Scenario: The engine's words in a refusal are an error alert, said assertively and marked as English
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 2 times
    And the repository has been removed
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the page shows an error alert containing "No repository was found at this location"
    And the assertive region comes to contain "No repository was found at this location"
    And the alert marks the sender's words as English
    And the page has no accessibility violations

  Scenario: The end of the last run is not shown once another review is asked for
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" keeps the last 1 snapshots
    And the plan "home" has been backed up 3 times
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Forget snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" opens with focus inside it
    When I press Tab until focus is on the button "Forget 2 snapshots"
    And I press Enter
    Then the main content shows the line "Forget finished."
    When I press Tab until focus is on the button "Forget snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" opens with focus inside it
    And the main content shows no line "Forget finished."

  # The answers arrive four seconds late in the next two scenarios, so the run
  # is on the page for long enough to act on it.
  Scenario: Picking the repository again reads its history afresh and leaves the run on the page
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" keeps the last 1 snapshots
    And the plan "home" has been backed up 3 times
    And the daemon's answers to the UI are delayed by 4 seconds
    When I open the address "/snapshots"
    Then the page shows the button "demo"
    When I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Forget snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" opens with focus inside it
    When I press Tab until focus is on the button "Forget 2 snapshots"
    And I press Enter
    Then the main content shows the line "A forget is running."
    When I press Shift+Tab until focus is on the button "demo"
    And I press Enter
    Then the page shows the paragraph "Loading…"
    And the main content shows the line "A forget is running."
    And the main content shows the line "Forget finished."

  Scenario: Focus stays on the page when the control it was on goes with the run
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" keeps the last 1 snapshots
    And the plan "home" has been backed up 3 times
    And the daemon's answers to the UI are delayed by 4 seconds
    When I open the address "/snapshots"
    Then the page shows the button "demo"
    When I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Forget snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" opens with focus inside it
    When I press Tab until focus is on the button "Forget 2 snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" is closed
    When I press Tab until focus is on the button "Cancel the run"
    Then the main content shows the line "Forget finished."
    And focus is on the heading "Maintenance of demo"

  Scenario: A repository no plan backs up to says it holds nothing, and a forget says why it has nothing to do
    Given a demo plan "home" with a tiny scratch repository
    And the config names no plan
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the main content shows the line "No snapshots yet."
    When I press Tab until focus is on the button "Forget snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" opens with focus inside it
    And the dialog "Forget snapshots of demo" says "No plan of this machine backs up to this repository"
    And the dialog "Forget snapshots of demo" offers only the button "Close"

  Scenario: Orphaned history that no plan of this agent could take says why it cannot be adopted
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 2 times
    And the config names no plan
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the page shows the section heading "Orphaned history"
    And the main content shows the line "No plan of this machine could take this history, so it cannot be adopted."

  Scenario Outline: The Snapshots page is in the language of the page, history of both kinds showing
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 2 times
    And the plan "home" is now called "away"
    When I open the address "/snapshots?locale=<locale>"
    And I skip to the content
    And I press Tab until focus is on the button of the repository "demo"
    And I press Enter
    Then the page lists 2 snapshots
    And every visible text but the data of the tables and lists is transformed
    And the page title is transformed

    Examples:
      | locale |
      | en-XA  |
      | ar-XB  |

  Scenario: The Snapshots page reflows on a small screen
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 2 times
    And each snapshot's ID reaches the page in the widest hex digits
    And the plan "home" is now called "away"
    And a viewport of 320 by 256 pixels
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    Then the page shows the section heading "Orphaned history"
    And no word of a table is broken across lines
    And the page doesn't scroll sideways
    And no text is clipped
    And the page has no accessibility violations

  # rustic picks a snapshot's ID at random, so the widest IDs are given to the
  # page rather than left to chance (#1129).
  Scenario: The history tables keep their words whole on a small screen, the review of a forget open
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" keeps the last 1 snapshots
    And the plan "home" has been backed up 3 times
    And each snapshot's ID reaches the page in the widest hex digits
    And a viewport of 320 by 256 pixels
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Forget snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" opens with focus inside it
    And no word of a table is broken across lines
    And each table's row header leaves two fifths of its frame to the cells beside it
    And the page doesn't scroll sideways
    And no text is clipped
    And the page has no accessibility violations

  # Text spacing (WCAG 1.4.12) makes an ID about a sixth wider: the widest
  # case its room is set by.
  Scenario: The history tables keep the widest snapshot IDs whole on a small screen with wider text spacing, the review of a forget open
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" keeps the last 1 snapshots
    And the plan "home" has been backed up 3 times
    And each snapshot's ID reaches the page in the widest hex digits
    And a viewport of 320 by 256 pixels
    And the reader increases the text spacing
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Forget snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" opens with focus inside it
    And no word of a table is broken across lines
    And each table's row header leaves two fifths of its frame to the cells beside it
    And the page doesn't scroll sideways
    And no text is clipped
    And the page has no accessibility violations

  Scenario: The review of a forget keeps to a readable width on a wide screen
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" keeps the last 1 snapshots
    And the plan "home" has been backed up 3 times
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Forget snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" opens with focus inside it
    And the dialog "Forget snapshots of demo" is no wider than 768 pixels

  Scenario: The Snapshots page reflows with larger text and wider spacing, a review open
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" keeps the last 1 snapshots
    And the plan "home" has been backed up 3 times
    And each snapshot's ID reaches the page in the widest hex digits
    And a viewport of 320 by 256 pixels
    And the reader sets the text size to 200 percent
    And the reader increases the text spacing
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "demo"
    And I press Enter
    And I press Tab until focus is on the button "Forget snapshots"
    And I press Enter
    Then the dialog "Forget snapshots of demo" opens with focus inside it
    And each table's row header leaves two fifths of its frame to the cells beside it
    And the page doesn't scroll sideways
    And no text is clipped
    And the page has no accessibility violations

  Scenario: A mistake in the configuration file is shown on the Snapshots page where it is as an error alert, by keyboard alone
    Given a daemon with a scratch demo repository and no repositories
    And someone has written a setting the daemon does not know on line 6 of its configuration file
    When I open the web UI
    And I press Tab until focus is on the link "Snapshots"
    And I press Enter
    Then focus is on the main heading "Snapshots"
    And the page shows an error alert containing "did not accept its configuration file"
    And the page shows an error alert containing "line 6: repositories.demo.color"
    And the assertive region comes to contain "did not accept its configuration file"
    And the alert marks the sender's words as English
    And the page doesn't show "demo-password"
    And the page has no accessibility violations

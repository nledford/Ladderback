@ui
Feature: A machine's page on the hub
  Each machine on a hub's dashboard has a page of its own,
  `/machines/<machine-id>`, named by its hostname (§16, decision 175). It
  says that the machine is online now, while the hub holds its connection,
  or else when it last connected (§16, decision 159), and shows its latest
  operations as its reports told them (when each started and ended, how it
  came out, why a failure failed in the machine's own words, as its own
  Operations page says it, and its warnings in the catalog's words with
  their counts, a code the hub doesn't know shown as the code with a note
  that the machine runs a newer release (decision 187)), and a Log on a
  failed or warned run that shows the run's log in a section below the
  table, one run at a time, so the table never widens with it: read from
  the machine a page at a time, with what the run's own page says of its
  lines, or why it can't (decision 204), with a warning when the hub
  let go of its oldest reports. It shows the machine's plans as it last
  reported them (how and when each last ran, and when it runs next), a
  warning when it has more than it reports, and the progress of the
  operation it runs in the shared progress bar, which is never announced
  (§7.2; §16, decision 83). A machine's times read in the viewer's zone,
  and in its own beside them when the two differ (#115). The hub's own page
  shows its own plans and operations. The page follows the hub's events, and
  "Pause live updates" holds it still, as the dashboard does (A3; §16,
  decision 65). It is a page not found for a machine the hub hasn't
  approved, and on a machine that isn't a hub. While the hub doesn't say
  which machine it is, an approved machine's page shows, and any other
  says so in place of a page not found, since it may be the hub's own
  (#1692). That sentence, and the one that says the hub didn't answer, are
  said politely through the announcer once each time they appear, as the
  dashboard says them (WCAG 4.1.3). Going back or forward from one
  machine's page to another's is a route change like any other: focus
  moves to the heading of the page it lands on (§4.5, #1701). What changed
  of its machine is said through the announcer once, as the dashboard says
  it of all its machines (#1729, #1881; decision 202). At 1280 px the
  operations' table fits the page, a failure's sentence wrapping within its
  column; on a narrow screen it scrolls inside its own frame (§4.5, #2040).

  Scenario: A machine's page shows its latest operations, a failure in the machine's own words, its warnings and the reports let go of
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And the hub took these reports of "demo-laptop":
      | operation | happening | minutes ago | code        | arguments                                       | warnings                            |
      | 1         | started   | 90          |             |                                                 |                                     |
      | 1         | succeeded | 80          |             |                                                 | source-unreadable 3, hook-warning 1 |
      | 2         | started   | 30          |             |                                                 |                                     |
      | 2         | failed    | 25          | hook-failed | level=plan, position=2, ended=exit, exit_code=3 |                                     |
      | 3         | started   | 5           |             |                                                 |                                     |
    And the hub let go of 3 of the reports of "demo-laptop"
    When I open the page of the machine "demo-laptop"
    Then the main heading reads "demo-laptop"
    And the page is titled after the machine: "demo-laptop – Ladderback"
    And the table "Latest operations of demo-laptop" lists, newest first:
      | result    | details                                                                                                                                                                                                  |
      | Running   |                                                                                                                                                                                                          |
      | Failed    | Hook 2 of the plan's run-before list failed, so Ladderback stopped the operation before it began. It exited with status 3. Check the hook's command, or set its on-failure to warn to go on when it fails. |
      | Succeeded | 3 items couldn't be read and were left out                                                                                                                                                               |
    And the page says "The hub let go of 3 of this machine's oldest reports to keep within its limit, so older operations may be missing."
    And the page has no accessibility violations

  Scenario: A machine's page names each claim the hub refused it, who holds it, and the way out
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And a machine named "demo-desktop" is approved on the hub
    And the hub refused the claim of "demo-laptop" on the repository "a", held by "demo-desktop"
    And the hub refused the claim of "demo-laptop" on the repository "b", which another machine uses
    And the hub refused the claim of "demo-laptop" on the repository "c", held by a machine removed since
    When I open the page of the machine "demo-laptop"
    Then the page shows a warning alert containing "The hub refused this machine's claim to maintain aaaaaaaa: demo-desktop maintains it. Stop maintaining it from demo-laptop, or set its maintenance to hub there."
    And the page shows a warning alert containing "The hub refused this machine's claim to maintain bbbbbbbb: another machine uses it, so only the hub may maintain it. Stop maintaining it from demo-laptop, or set its maintenance to hub there."
    And the page shows a warning alert containing "When this machine last reported, the hub refused its claim to maintain cccccccc: a machine removed from the hub held its lease, which the hub keeps until it runs out, as that machine may still be maintaining it. The claim can be granted once that lease runs out, or stop maintaining it from demo-laptop."
    And the page has no accessibility violations

  Scenario: A failed run's Log says its log is on the machine while the machine is offline, and the keyboard opens it and goes back to the run
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And the hub took these reports of "demo-laptop":
      | operation | happening | minutes ago | code        | arguments                                       | warnings |
      | 1         | started   | 90          |             |                                                 |          |
      | 1         | succeeded | 80          |             |                                                 |          |
      | 2         | started   | 30          |             |                                                 |          |
      | 2         | failed    | 25          | hook-failed | level=plan, position=2, ended=exit, exit_code=3 |          |
    When I open the page of the machine "demo-laptop"
    And I skip to the content
    And I press Tab until focus is on the button "Log"
    Then the button "Log" is collapsed
    When I press Enter
    Then the button "Log" is expanded
    And focus is on the heading of the run's log
    And the page says "This run's log is on the machine, which isn't connected to the hub. Read it here once the machine connects again, or on the machine's own Operations page."
    And the page has no accessibility violations
    When I press Tab until focus is on the button "Back to the run"
    And I press Enter
    Then focus is on the button "Log"
    And the button "Log" is collapsed
    And the page shows no log of a run

  Scenario: A failed run's Log shows its lines, Show older lines keeps focus while older pages remain, and focus goes to the log's heading when the last page takes it away
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And the hub took these reports of "demo-laptop":
      | operation | happening | minutes ago | code        | arguments                                       | warnings |
      | 2         | started   | 30          |             |                                                 |          |
      | 2         | failed    | 25          | hook-failed | level=plan, position=2, ended=exit, exit_code=3 |          |
    And the machine answers the hub's reads of a run's log 1 lines a page
    When I open the page of the machine "demo-laptop"
    And I skip to the content
    And I press Tab until focus is on the button "Log"
    And I press Enter
    Then the log of the run lists, from the top, the messages:
      | operation demo-home ended: failed |
    When I press Tab until focus is on the button "Show older lines"
    And I press Enter
    Then the log of the run lists, from the top, the messages:
      | operation demo-home ended: failed |
      | demo-home: a file changed         |
    And focus is on the button "Show older lines"
    When I press Enter
    Then the log of the run lists, from the top, the messages:
      | operation demo-home ended: failed |
      | demo-home: a file changed         |
      | operation demo-home started       |
    And focus is on the heading of the run's log
    And the page offers no button "Show older lines"
    And the page has no accessibility violations

  Scenario: Try again after the machine didn't answer in time shows the run's lines, and focus goes to the log's heading
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And the hub took these reports of "demo-laptop":
      | operation | happening | minutes ago | code        | arguments                                       | warnings |
      | 2         | started   | 30          |             |                                                 |          |
      | 2         | failed    | 25          | hook-failed | level=plan, position=2, ended=exit, exit_code=3 |          |
    And the machine gives no answer to the hub's first read of a run's log
    When I open the page of the machine "demo-laptop"
    And I skip to the content
    And I press Tab until focus is on the button "Log"
    And I press Enter
    Then the page says "That machine didn't send the log in time. Try again, or read it on the machine's own Operations page."
    When I press Tab until focus is on the button "Try again"
    And I press Enter
    Then the log of the run lists, from the top, the messages:
      | operation demo-home ended: failed |
      | demo-home: a file changed         |
      | operation demo-home started       |
    And focus is on the heading of the run's log
    And the page offers no button "Try again"
    And the page has no accessibility violations

  Scenario: A failed run's Log says so when every line of the run is gone, as the operation's page does
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And the hub took these reports of "demo-laptop":
      | operation | happening | minutes ago | code        | arguments                                       | warnings |
      | 2         | started   | 30          |             |                                                 |          |
      | 2         | failed    | 25          | hook-failed | level=plan, position=2, ended=exit, exit_code=3 |          |
    And every line of the machine's run is gone
    When I open the page of the machine "demo-laptop"
    And I skip to the content
    And I press Tab until focus is on the button "Log"
    And I press Enter
    Then the page says "This run's lines are gone: a run's lines are kept for 30 days after it ends, and the oldest runs' lines go first when the logs of all runs pass 50 MB."
    And the page has no accessibility violations

  Scenario: Another run's Log shows its log in place of the first, and the Log pressed again closes it
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And the hub took these reports of "demo-laptop":
      | operation | happening | minutes ago | code        | arguments                                       | warnings |
      | 1         | started   | 90          |             |                                                 |          |
      | 1         | failed    | 80          | hook-failed | level=plan, position=1, ended=exit, exit_code=2 |          |
      | 2         | started   | 30          |             |                                                 |          |
      | 2         | failed    | 25          | hook-failed | level=plan, position=2, ended=exit, exit_code=3 |          |
    And the machine answers the hub's reads of a run's log 10 lines a page
    When I open the page of the machine "demo-laptop"
    And I skip to the content
    And I press Tab until focus is on the first button "Log"
    And I press Enter
    Then focus is on the heading of the run's log
    And the log of the run lists, from the top, the messages:
      | operation demo-home ended: failed |
      | demo-home: a file changed         |
      | operation demo-home started       |
    When I press Shift+Tab until focus is on the second button "Log"
    And I press Enter
    Then focus is on the heading of the run's log
    And the page shows one log of a run
    And the second button "Log" is expanded
    And the first button "Log" is collapsed
    When I press Shift+Tab until focus is on the second button "Log"
    And I press Enter
    Then the page shows no log of a run
    And the second button "Log" is collapsed

  Scenario Outline: At <width> pixels an open Log leaves the operations' table as wide as it was, and its lines' messages in view
    Given a viewport of <width> by 800 pixels
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And the hub took these reports of "demo-laptop":
      | operation | happening | minutes ago | code        | arguments                                       | warnings |
      | 2         | started   | 30          |             |                                                 |          |
      | 2         | failed    | 25          | hook-failed | level=plan, position=2, ended=exit, exit_code=3 |          |
    And the machine answers the hub's reads of a run's log 10 lines a page
    When I open the page of the machine "demo-laptop"
    And I note how wide the table "Latest operations of demo-laptop" is
    And I skip to the content
    And I press Tab until focus is on the button "Log"
    And I press Enter
    Then the log of the run lists, from the top, the messages:
      | operation demo-home ended: failed |
      | demo-home: a file changed         |
      | operation demo-home started       |
    And the table "Latest operations of demo-laptop" is no wider than it was
    And the table "Latest operations of demo-laptop" is no wider than the page's content
    And the column "Message" of the run's log comes into the window without the page scrolling sideways
    And the page has no accessibility violations

    Examples:
      | width |
      | 390   |
      | 1280  |

  Scenario: At 1280 pixels the operations' table fits its frame, and a failure's sentence wraps within its column
    Given a viewport of 1280 by 800 pixels
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And the hub took these reports of "demo-laptop":
      | operation | happening | minutes ago | code        | arguments                                       | warnings |
      | 2         | started   | 30          |             |                                                 |          |
      | 2         | failed    | 25          | hook-failed | level=plan, position=2, ended=exit, exit_code=3 |          |
    When I open the page of the machine "demo-laptop"
    Then the frame of the table "Latest operations of demo-laptop" doesn't scroll sideways
    And the table "Latest operations of demo-laptop" is no wider than the page's content
    And the table "Latest operations of demo-laptop" shows the cell saying "Hook 2 of the plan's run-before list failed, so Ladderback stopped the operation before it began. It exited with status 3. Check the hook's command, or set its on-failure to warn to go on when it fails." whole, inside its frame

  Scenario: A machine's failure the hub doesn't know shows as its code, with a note that the machine runs a newer release
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And the hub took these reports of "demo-laptop":
      | operation | happening | minutes ago | code         | engine's words | warnings       |
      | 1         | started   | 30          |              |                |                |
      | 1         | failed    | 25          | disk-on-fire | the disk burns | disk-smoking 2 |
    When I open the page of the machine "demo-laptop"
    Then the table "Latest operations of demo-laptop" lists, newest first:
      | result | details                                                                                                                                                       |
      | Failed | It failed with disk-on-fire, which the machine names in a newer release of Ladderback than the hub's, so the hub can't say more. Update the hub to read it. |
    And the table "Latest operations of demo-laptop" lists, newest first:
      | result | details                                                                                                   |
      | Failed | 2 warnings disk-smoking, which the machine names in a newer release of Ladderback than the hub's.         |

  Scenario: A machine's page in another time zone shows its own time beside the viewer's
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And the machine "demo-laptop" runs in the time zone "Pacific/Chatham"
    When I open the page of the machine "demo-laptop"
    Then the time "demo-laptop" last connected reads in the zone "Pacific/Chatham" too

  Scenario: A machine's page shows its plans as it last reported them, and says when it left some out
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 2 more it left out:
      | plan      | last run  | last run minutes ago | next run in minutes |
      | documents | succeeded | 60                   | 30                  |
      | photos    | failed    | 120                  |                     |
      | music     |           |                      | 90                  |
    When I open the page of the machine "demo-laptop"
    Then the table "Plans of demo-laptop" lists, in order:
      | plan      | last run    | next run     |
      | documents | Succeeded   |              |
      | photos    | Failed      | None planned |
      | music     | Not run yet |              |
    And the page says "This machine has 2 more plans than it reports to the hub, so those plans aren't shown."
    And the page has no accessibility violations

  Scenario: A machine's page says when the machine reported no plans, or none yet
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And a machine named "demo-tablet" is approved on the hub
    And "demo-tablet" reported no plans to the hub
    When I open the page of the machine "demo-laptop"
    Then the page says "This machine hasn't reported its plans yet."
    And the page says "No operation reported yet."
    When I open the page of the machine "demo-tablet"
    Then the page says "This machine reported no plans."

  Scenario: A machine's running operation shows its progress on its page, which the keyboard reaches
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And the hub took these reports of "demo-laptop":
      | operation | happening | minutes ago | code |
      | 1         | started   | 5           |      |
    And "demo-laptop" reported operation 1 backing up 512 of 2048 bytes at "2026-11-09T10:01:00Z"
    When I open the page of the machine "demo-laptop"
    And I skip to the content
    And I press Tab until focus is on the progressbar "Progress of the operation running on demo-laptop"
    Then the progress bar "Progress of the operation running on demo-laptop" shows 25 percent
    And the page has no live region but the announcer's
    And the page has no accessibility violations

  Scenario: Going back or forward from one machine's page to another's moves focus to that page's heading
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And a machine named "demo-tablet" is approved on the hub
    When I open the page of the machine "demo-laptop"
    And I press Tab until focus is on the link "Ladderback"
    And I press Enter
    And I press Tab until focus is on the link "demo-tablet"
    And I press Enter
    Then focus is on the main heading "demo-tablet"
    When I press Tab until focus is on the button "Pause live updates"
    And I go back 2 pages in the browser's history
    Then focus is on the main heading "demo-laptop"
    When I press Tab until focus is on the button "Pause live updates"
    And I go forward 2 pages in the browser's history
    Then focus is on the main heading "demo-tablet"

  Scenario: The hub's own page shows its own plans, and the backup its Back up menu started
    Given a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    When I open the web UI
    And I skip to the content
    And I press Tab until focus is on the hub's own Back up button
    And I press Enter
    And I press Tab until focus is on the button "Start backup of demo-home"
    And I press Enter
    Then the hub's own card tells its status "Succeeded"
    When I press Shift+Tab until focus is on the hub's own title link
    And I press Enter
    Then focus is on the hub's own main heading
    And the hub's own table of plans lists "demo-home" with its last run "Succeeded"
    And the hub's own table of latest operations lists one, "Succeeded"
    And the page has no accessibility violations

  Scenario: A machine's page says what changed of its machine alone
    Given the page's clock can be moved on
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And a machine named "demo-desktop" is approved on the hub
    And "demo-laptop" is online on the hub
    And "demo-desktop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | last success minutes ago | next run in minutes |
      | documents | succeeded | 60                   | 60                       | 30                  |
    When I open the page of the machine "demo-laptop"
    Then the page says "Online now."
    When the hub hears at once:
      | machine      | news                       |
      | demo-laptop  | went offline               |
      | demo-desktop | backup of documents failed |
    Then the page no longer says "Online now."
    When the page's clock moves on 5 seconds
    Then the polite region reads "demo-laptop went offline."
    And the polite region keeps reading "demo-laptop went offline."
    And the assertive region is empty

  Scenario: A machine's page is a page not found for a machine the hub hasn't approved
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And a machine named "demo-tablet" waits for approval on the hub
    When I open the page of the machine "demo-laptop"
    Then the main heading reads "demo-laptop"
    When I open the page of the machine "demo-tablet"
    Then the main heading reads "Page not found"
    And the page is titled "Page not found – Ladderback"
    When I open the address "/machines/018f0000-0000-7000-8000-00000000dead"
    Then the main heading reads "Page not found"
    And the page has no accessibility violations

  Scenario: A machine's page the hub didn't answer says so politely, and asks again until it does
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And the hub fails its first two answers about its machines
    When I open the page of the machine "demo-laptop"
    Then the page says "The hub didn't answer, so its machines can't be shown. The page asks again in a few seconds."
    And the polite region reads "The hub didn't answer, so its machines can't be shown. The page asks again in a few seconds."
    And the polite region keeps reading "The hub didn't answer, so its machines can't be shown. The page asks again in a few seconds."
    And the main heading reads "demo-laptop"

  Scenario: A machine's page shows while the hub doesn't say which machine it is, and another says so politely
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And the hub doesn't answer when asked which machine it is
    When I open the page of the machine "demo-laptop"
    Then the main heading reads "demo-laptop"
    And no region of the page is busy
    When I open the address "/machines/018f0000-0000-7000-8000-00000000dead"
    Then the page says "The hub didn't say which machine it is, so this hub's own machine can't be shown. The page asks again in a few seconds."
    And the polite region reads "The hub didn't say which machine it is, so this hub's own machine can't be shown. The page asks again in a few seconds."
    And the polite region keeps reading "The hub didn't say which machine it is, so this hub's own machine can't be shown. The page asks again in a few seconds."
    And the main heading reads "Machine"
    And the page has no accessibility violations

  Scenario: A machine's page is a page not found on a machine that isn't a hub
    When I open the address "/machines/018f0000-0000-7000-8000-00000000dead"
    Then the main heading reads "Page not found"
    And the page is titled "Page not found – Ladderback"

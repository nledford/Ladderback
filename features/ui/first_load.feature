@ui
Feature: A page's first load
  While a page waits for the daemon's first answer, it says the wait in words
  on a line of their own just before the region that answer fills, outside it,
  since a screen reader may leave a busy region unread until it stops being
  busy. The region is busy and shows the still shape of what is coming: a
  table's header and a few rows, a form's fields and its button, or cards in
  the cards' grid (§4.5). Once the answer comes, the content takes the
  region's place, and nothing on the page is busy or says the wait any more.

  The words and the still shape show only once the wait has lasted a fifth of
  a second, so an answer that comes sooner never flashes them, and once shown
  they stay at least 0.3 seconds, long enough to be seen rather than flicker.
  The region is busy from the start.

  Scenario: The start page says it waits for its plans just before a busy region in the shape of a table, and the table takes its place
    Given a demo plan "demo-home" with a scratch repository
    And the daemon holds back its answer to the start page's reading of the plans list
    When I open the web UI
    Then a region of the page is busy and shows the still shape of a table, its header and 3 rows of 2 columns
    And the page says "Loading…" just before its busy region, outside it
    And the page has no accessibility violations
    When the daemon gives the answer it held back to the start page's reading of the plans list
    Then no region of the page is busy
    And the table "Plans" has the row "demo-home"
    And the page doesn't show "Loading…"

  # The cards' grid (decision 189): the still shape stands where the cards
  # will, in their columns, so the first card takes the first shape's place.
  Scenario: The hub's dashboard says it waits for its machines just before a busy region in the shape of cards, and the cards take its place
    Given a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the plan "demo-home" has been backed up 1 times
    And a machine named "demo-laptop" is approved on the hub
    And the daemon holds back its answer to the dashboard's reading of the hub's machines
    When I open the web UI
    Then a region of the page is busy and shows the still shape of 2 cards in the cards' grid, each a heading, a badge and 3 facts
    And the page says "Loading the machines…" just before its busy region, outside it
    And the page has no accessibility violations
    When the daemon gives the answer it held back to the dashboard's reading of the hub's machines
    Then no region of the page is busy
    And the first card is the hub's own, marked "This hub"
    And the first card stands where the still shape of the first card stood, in the same columns
    And the page doesn't show "Loading the machines…"

  Scenario: Signing in says it waits for how long signing in lasts just before a busy region in the shape of a form, and the form takes its place
    Given a daemon with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    And the daemon holds back its answer to the Settings page's reading of how long signing in lasts
    When I open the address "/settings#signing-in"
    Then a region of the page is busy and shows the still shape of a form, 1 field and its button
    And the page says "Loading…" just before its busy region, outside it
    And the page has no accessibility violations
    When the daemon gives the answer it held back to the Settings page's reading of how long signing in lasts
    Then no region of the page is busy
    And the radio "30 days" of the group "Stay signed in for" is checked
    And the page doesn't show "Loading…"

  Scenario: The AI agents tab says it waits for what AI agents may do just before a busy region in the shape of a form, and the form takes its place
    Given a daemon with sign-in off
    And the daemon holds back its answer to the Settings page's reading of what AI agents may do without a token
    When I open the address "/settings#ai-agents"
    Then a region of the page is busy and shows the still shape of a form, 7 fields and its button
    And the page says "Loading…" just before its busy region, outside it
    And the page has no accessibility violations
    When the daemon gives the answer it held back to the Settings page's reading of what AI agents may do without a token
    Then no region of the page is busy
    And the group "Backups" has "Read" chosen
    And the page doesn't show "Loading…"

  Scenario: The Snapshots page whose reading of the repositories reaches no daemon stops waiting for them
    Given a demo plan "demo-home" with a scratch repository
    And the Snapshots page's reading of the repositories reaches no daemon
    When I open the address "/snapshots"
    Then the page shows the heading "Cannot reach Ladderback"
    And no region of the page is busy
    And the page doesn't show "Loading…"

  # Once its first answer came, a page's wait is over for good: the daemon
  # going away later says so in the heading, and leaves what the answer drew,
  # and the reader's place in it, as they were.
  Scenario: Picking a repository once the daemon has stopped keeps focus on the repository's button
    Given a demo plan "demo-home" with a scratch repository
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "Snapshots of demo"
    And the daemon has stopped
    And I press Enter
    Then the page shows the heading "Cannot reach Ladderback"
    And focus is on the button "Snapshots of demo"

  Scenario: A page whose answer comes within a fifth of a second never shows its wait
    Given a demo plan "demo-home" with a scratch repository
    And the page's clock stands still from the start until a step moves it on
    And the daemon holds back its answer to the start page's reading of the plans list
    When I open the web UI
    Then a region of the page is busy but shows nothing yet, neither the still shape of what is coming nor "Loading…"
    When the page's clock moves on 199 milliseconds
    Then a region of the page is busy but shows nothing yet, neither the still shape of what is coming nor "Loading…"
    When the daemon gives the answer it held back to the start page's reading of the plans list
    Then no region of the page is busy
    And the table "Plans" has the row "demo-home"
    And the page doesn't show "Loading…"

  Scenario: A page whose answer is slow shows its wait after a fifth of a second and keeps it at least 0.3 seconds
    Given a demo plan "demo-home" with a scratch repository
    And the page's clock stands still from the start until a step moves it on
    And the daemon holds back its answer to the start page's reading of the plans list
    When I open the web UI
    And the page's clock moves on 200 milliseconds
    Then a region of the page is busy and shows the still shape of a table, its header and 3 rows of 2 columns
    And the page says "Loading…" just before its busy region, outside it
    When the page's clock moves on 100 milliseconds
    And the daemon gives the answer it held back to the start page's reading of the plans list, and the page has it
    Then the page keeps the still shape of what is coming and says "Loading…" while its clock stands still
    When the page's clock moves on 199 milliseconds
    Then the page keeps the still shape of what is coming and says "Loading…" while its clock stands still
    When the page's clock moves on 1 millisecond
    Then no region of the page is busy
    And the table "Plans" has the row "demo-home"
    And the page doesn't show "Loading…"

  # WebKit laid a table's size container out empty in the pass it came in, so
  # the page grew shorter for that pass and the window's scroll was lowered
  # with it, which took a control focused below the region out of view
  # (#1761). The Snapshots page's history is a table in a section of the box
  # that stays as the region gives way to it; its rows are no more than its
  # still shape's, so the content stands no taller than its shape.
  Scenario: A control below the region that holds focus stays in sight when the content takes the region's place
    Given a demo plan "home" with a tiny scratch repository
    And the plan "home" has been backed up 2 times
    And a viewport of 1280 by 800 pixels
    And the daemon holds back its answer to the Snapshots page's reading of the repository's history
    When I open the address "/snapshots"
    And I skip to the content
    And I press Tab until focus is on the button "Snapshots of demo"
    And I press Enter
    And the main content shows the line "No stats have been read yet."
    And I press Tab until focus is on the button "Read the stats now"
    And the daemon gives the answer it held back to the Snapshots page's reading of the repository's history, and the page has it
    Then the table "Snapshots of plan home" has 2 rows
    And focus is on the button "Read the stats now", in sight

  # The start page's plans are a table directly in the box, and its window is
  # short enough that the page scrolls to its last link. Its two rows stand
  # taller than what is below that link, so a lowered scroll takes all of it
  # out of view (#1761's review).
  Scenario: The start page's last link stays in sight when its plans take the region's place
    Given two demo plans "home" and "work" with a tiny scratch repository
    And the plan "home" has been backed up 2 times
    And a viewport of 1280 by 400 pixels
    And the daemon holds back its answer to the start page's reading of the plans list
    When I open the address "/"
    And I skip to the content
    And I press Tab until focus is on the link "How to write a plan in config.toml by hand, on GitHub (goes to another site)"
    And the daemon gives the answer it held back to the start page's reading of the plans list, and the page has it
    Then the table "Plans" has 2 rows
    And focus is on the link "How to write a plan in config.toml by hand, on GitHub (goes to another site)", in sight

  # A size container lays out what it holds on its own, so the margins inside
  # it stopped collapsing with the page's: the box a first load gives way in
  # stood 2em below the page's words, not 1em (#1761's review).
  Scenario: The first load and what takes its place stand a paragraph's margin below the page's words
    Given a daemon with sign-in off
    And the daemon holds back its answer to the start page's reading of the plans list
    When I open the web UI
    Then the line "Loading…" stands 1em below the paragraph before it
    When the daemon gives the answer it held back to the start page's reading of the plans list, and the page has it
    Then the line "There are no plans yet." stands 1em below the paragraph before it

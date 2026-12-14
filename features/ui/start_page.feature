@ui
Feature: Start page
  Every page shares one skeleton: a skip link, landmarks and a single main
  heading. It works with a screen reader and with the keyboard alone (A1, A2,
  A4).

  Scenario Outline: The start page works when the browser asks for <setting>
    Given the browser asks for "<setting>"
    When I open the web UI
    Then the page has no accessibility violations
    And the page is titled "Ladderback"
    And the main heading reads "Welcome to Ladderback"
    When I press Tab
    Then focus is on the link "Skip to content"
    And no text is clipped

    Examples:
      | setting        |
      | light colors   |
      | dark colors    |
      | more contrast  |
      | reduced motion |

  # The focus ring is checked here as everywhere (3:1 against what it sits on,
  # 1.4.11), so Firefox's own forced-colors Highlight, #3399ff, which is 2.94:1
  # on white, failed it until the ring took the text's color. A scenario of
  # its own, not a row of the one above, because red-first needs every row of
  # a scenario to fail in the engine.
  Scenario: The start page works when the browser asks for forced colors
    Given the browser asks for "forced colors"
    When I open the web UI
    Then the page has no accessibility violations
    And the page is titled "Ladderback"
    And the main heading reads "Welcome to Ladderback"
    When I press Tab
    Then focus is on the link "Skip to content"
    And no text is clipped

  Scenario: The start page lists each plan with when it runs next
    Given the browser is in the time zone "Asia/Kolkata"
    And a demo plan "demo-home" on the schedule "0 3 * * *" and a demo plan "demo-photos" without one
    When I open the web UI
    Then the table "Plans" has the row "demo-home"
    And the row "demo-home" of the table "Plans" shows its planned run in its "Next run" column in the time zone "Asia/Kolkata"
    And the row "demo-photos" of the table "Plans" shows "Runs only when you start it" in its "Next run" column
    And the link "How to write a plan in config.toml by hand, on GitHub (goes to another site)" leads to the section "6.1 Source of truth" of "docs/design/scheduling-and-config.md" in this release
    And the page has no accessibility violations
    When I skip to the content
    And I press Tab until focus is on the link "Start a backup from the Operations page"
    And I press Enter
    Then focus is on the main heading "Operations"

  Scenario: The start page lists plans in Japanese
    Given a demo plan "demo-home" on the schedule "0 3 * * *" and a demo plan "demo-photos" without one
    When I open the address "/?locale=ja"
    Then the main heading reads "Ladderback へようこそ"
    And the table "プラン" has the row "demo-home"
    And the row "demo-photos" of the table "プラン" shows "開始したときだけ実行されます" in its "Next run" column
    And the page has no accessibility violations

  Scenario: The product name in the banner leads back to the start page, by keyboard
    When I open the address "/operations"
    And I press Tab until focus is on the link "Ladderback"
    And I press Enter
    Then focus is on the main heading "Welcome to Ladderback"
    And the link "Ladderback" in the banner is marked as the current page
    And the page has no accessibility violations

  Scenario: A glob of a plan that can never match is pointed out on its row in words
    Given a demo plan "demo-home" whose iglobs are "!.local/share/demo-cache" and "!.cache"
    When I open the web UI
    Then the table "Plans" has a row "demo-home" that shows "matches nothing: rustic matches a glob with a slash in the middle against the whole path"
    And the page doesn't show "!.cache"
    And the page has no accessibility violations

  Scenario: A start page without plans says to connect a repository first, and where plans are described
    When I open the web UI
    Then the page shows the paragraph "There are no plans yet. To add one, connect a repository on the Repositories page first, then add a plan for it on the Plans page. Each plan is listed here with its next run."
    And the link "How to write a plan in config.toml by hand, on GitHub (goes to another site)" leads to the section "6.1 Source of truth" of "docs/design/scheduling-and-config.md" in this release
    And the page has no accessibility violations
    When I skip to the content
    And I press Tab until focus is on the link "Connect a repository on the Repositories page"
    And I press Enter
    Then focus is on the main heading "Repositories"

  Scenario: The Japanese start page explains the first plan at a narrow window
    Given a viewport of 320 by 640 pixels
    When I open the address "/?locale=ja"
    Then the page shows the paragraph "プランはまだありません。追加するには、まずリポジトリのページでリポジトリを接続し、次にプランのページでプランを追加してください。各プランは次回の実行予定とともにここに表示されます。"
    And the page doesn't scroll sideways
    And no text is clipped
    And the page has no accessibility violations
    When I skip to the content
    And I press Tab until focus is on the link "リポジトリのページでリポジトリを接続"

  # The Plans page adds a plan (#1373): the start page sends a reader there,
  # never to config.toml, which stays an advanced user's link.
  Scenario: A start page without plans leads to the Plans page, where a plan is added, by keyboard
    When I open the web UI
    And I skip to the content
    And I press Tab until focus is on the link "Add a plan on the Plans page"
    And I press Enter
    Then focus is on the main heading "Plans"
    And the page has no accessibility violations

  # The start page's links are the shared link (§4.5), and the one to the
  # plan format leaves the app for GitHub, so it says so.
  Scenario: The start page's links are underlined, and the one to GitHub says it goes to another site
    When I open the web UI
    Then every link in the main content is underlined below its letters, 5 in all
    And the link "How to write a plan in config.toml by hand, on GitHub (goes to another site)" shows the words "How to write a plan in config.toml by hand, on GitHub", then an icon a screen reader skips
    And the link "How to write a plan in config.toml by hand, on GitHub (goes to another site)" is marked external, sends no referrer and opens where the reader is

  Scenario Outline: The start page's plans are in the language of the page
    Given a demo plan "demo-home" on the schedule "0 3 * * *" and a demo plan "demo-photos" without one
    When I open the address "/?locale=<locale>"
    Then the page shows the row "demo-photos"
    And every visible text but the data of the tables and lists is transformed
    And the page has no accessibility violations

    Examples:
      | locale |
      | en-XA  |
      | ar-XB  |

  Scenario: The skip link moves keyboard focus to the content
    When I open the web UI
    And I press Tab
    Then focus is on the link "Skip to content"
    When I press Enter
    Then focus is in the main content

  Scenario: The start page reflows on a small screen
    Given a viewport of 320 by 256 pixels
    When I open the web UI
    Then the page doesn't scroll sideways
    And no text is clipped
    And the page has no accessibility violations

  Scenario: The start page reflows on a small screen with larger text
    Given a viewport of 320 by 256 pixels
    And the reader sets the text size to 200 percent
    When I open the web UI
    Then the page doesn't scroll sideways
    And no text is clipped
    And the page has no accessibility violations
    When I press Tab
    Then focus is on the link "Skip to content"

  Scenario: The start page keeps its text when the reader increases text spacing
    Given a viewport of 320 by 256 pixels
    And the reader increases the text spacing
    When I open the web UI
    Then the page doesn't scroll sideways
    And no text is clipped
    And the page has no accessibility violations

  Scenario: The start page copes with larger text and wider spacing together
    Given a viewport of 320 by 256 pixels
    And the reader sets the text size to 200 percent
    And the reader increases the text spacing
    When I open the web UI
    Then the page doesn't scroll sideways
    And no text is clipped
    And the page has no accessibility violations

  Scenario: The page runs under the daemon's content security policy
    When I open the web UI
    Then the page has a content security policy
    And the browser blocked nothing the page asked for

  Scenario: The browser tab shows Ladderback's icon
    When I open the web UI
    Then the page names an icon for the browser tab, served as an image the browser keeps
    And the browser blocked nothing the page asked for

  Scenario: The browser refuses a script the page doesn't carry
    When I open the web UI
    And a script the page doesn't carry is added to it
    Then the script didn't run and the browser said it blocked it

  # A failed backup nobody hears of is what the notice is for (#1730). Until
  # Settings sets notifications up, its link goes to §11 of the design.
  Scenario: The start page says no rule would tell anyone of a failed backup
    Given the plan "home" runs every day and no notification rule
    When I open the web UI
    Then a notice says "No notification rule tells anyone when a backup fails."
    And the link "Set up notifications (goes to another site)" leads to the section "11. Notifications" of "docs/design/operations.md" in this release
    And the page has no accessibility violations

  Scenario: The notice names the plans whose failures no rule tells, at most three
    Given the plans "home", "docs", "photos" and "music" run every day, and a notification rule tells of the failures of "music" only
    When I open the web UI
    Then a notice says "No notification rule tells anyone when a backup of home, docs, photos fails."

  Scenario: With every plan's failures told, the start page has no such notice
    Given the plan "home" runs every day and a notification rule tells of its failures
    When I open the web UI
    Then the daemon says every scheduled plan's failed backup would be told
    And no notice says a notification rule tells no one of a failed backup

  # A lingering Linux service can't read the keyring before login, so a
  # failure told only through a keyring secret goes untold at night (decision
  # 225, point 11). The daemon's platform is stood in for, so the scenario
  # reads the same on a Mac.
  Scenario: The start page says to keep in a file the secrets a service can't read while you're logged out
    Given the plan "home" runs every day and its failures are told only through a channel whose URL is in the keyring
    And the daemon runs where the keyring can't be read while you're logged out
    When I open the web UI
    Then a notice says "Failures of home are told only through notification channels whose secrets are in the keyring, which Ladderback may not be able to read when you're not logged in. Keep those secrets in a file instead."
    And the page has no accessibility violations

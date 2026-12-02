@ui
Feature: The header bar
  Every page's header is one line where it fits: the product's name, which
  leads to the start page, at its start, and at its end the navigation: the
  links to the pages used most, then the Settings menu, a button that shows
  Settings, Log and, while signed in, Sign out (decision 152). The running
  version is in the footer, not here (decision 142). The menu is a
  disclosure, not an application menu: it opens on a press, never under the
  pointer, and closes with Escape, a page chosen, focus moving out of it or
  a press outside it. While the reader is on one of its pages, its button
  says so. A sign-out that fails says so in the page, not in the header,
  which keeps its height, and isn't said again once the session has ended.
  Below 58rem the line doesn't fit, so everything sits in a menu behind a
  hamburger button, an icon-only one named "Menu": the header is then the
  brand's line, with the button at its end, and, shown, a panel of one row
  for each page and for Sign out, in the same groups (decision 143).

  Scenario: Signed in at 1280 pixels, the product's name, the pages' links and the Settings button share one line, and the version is not in the header
    Given a viewport of 1280 by 720 pixels
    And a daemon with sign-in on and the admin password "demo-admin-pass"
    When I open the address "/repositories"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Enter
    Then focus is on the heading "Repositories"
    And the link "Ladderback", the pages' links and the button "Settings" share one line
    And the navigation shows these links, in order:
      | link            |
      | Operations      |
      | Plans           |
      | Snapshots       |
      | Repositories    |
      | Pending changes |
    And the button "Sign out" is hidden
    And the banner doesn't show the running version
    When I press Shift+Tab until focus is on the button "Settings"
    Then the button "Settings" is collapsed
    And the button "Settings" is in the navigation, after its links
    And the banner shows no button "Menu"
    When I press Tab
    Then focus is on a control in the main content
    And the page has no accessibility violations

  # The switch is one for every daemon, set by a hub's line, the longest
  # (decision 197): with Machines first it needs 768 px in the macOS system
  # font and 838 px in DejaVu Sans, CI's Linux font. With the frame's 1rem
  # at each side, 58rem (928 px) holds it in both with more than 5 % to
  # spare, by 58 px (7.0 %) in DejaVu Sans.
  Scenario Outline: The header is one line from 58rem up and the hamburger below it, at <width> pixels
    Given a viewport of <width> by 720 pixels
    When I open the address "/operations"
    Then <layout>
    And the page doesn't scroll sideways
    And no text is clipped

    Examples:
      | width | layout                                                                                 |
      | 928   | the link "Ladderback", the pages' links and the button "Settings" share one line |
      | 927   | the button "Menu" is collapsed                                                         |

  # Inside the page's frame a pseudolocale's longer words don't fit on the
  # brand's line, so the navigation moves whole onto a line of its own under
  # it, the Settings button still at its end.
  Scenario: Signed in with the longer words of a pseudolocale, the pages' links and the Settings button still share one line
    Given a viewport of 1280 by 720 pixels
    And the language chosen in this browser is "en-XA"
    And a daemon with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    When I open the address "/repositories"
    Then the pages' links and the banner's one button share the header's last line
    And the page doesn't scroll sideways

  # With the page's text twice as large the line is twice as long, so the
  # navigation wraps under the brand, and the open menu stays in the window.
  Scenario: With 200 percent text at 1280 pixels the header wraps inside the window, and the open Settings menu stays in it
    Given a viewport of 1280 by 720 pixels
    And the reader sets the text size to 200 percent
    When I open the address "/repositories"
    And I skip to the content
    And I press Shift+Tab until focus is on the button "Settings"
    And I press Enter
    Then the button "Settings" is expanded
    And the menu of the button "Settings" lies inside the window
    And the page doesn't scroll sideways
    And no text is clipped
    And the page has no accessibility violations

  Scenario: The Settings menu shows Settings, Log and Sign out, and Escape closes it and returns focus to its button
    Given a viewport of 1280 by 720 pixels
    And a daemon with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    When I open the address "/repositories"
    And I skip to the content
    And I press Shift+Tab until focus is on the button "Settings"
    And I press Enter
    Then the button "Settings" is expanded
    And the menu of the button "Settings" holds these, in order:
      | row      |
      | Settings |
      | Log      |
      | Sign out |
    And the menu of the button "Settings" stands under its button, ending where it ends
    And the panel of the button "Settings" draws a line between its rows "Log" and "Sign out"
    And the panel of the button "Settings" ends at its row "Sign out", with nothing drawn under it
    And the page has no accessibility violations
    When I press Tab
    Then focus is on the link "Settings"
    When I press Escape
    Then the button "Settings" is collapsed
    And focus is on the button "Settings"
    And the link "Log" is hidden

  # A page of the menu marks the menu's button, so where the reader is shows
  # with the menu closed.
  Scenario: On a page of the Settings menu its button is marked as the current page's group, bold with a bar, and elsewhere it isn't
    Given a viewport of 1280 by 720 pixels
    When I open the address "/log"
    Then the button "Settings" is marked as the current page's group, drawn bold with a bar at its inline start
    When I open the address "/plans"
    Then the button "Settings" is not marked as the current page's group
    And the link "Plans" is the current page, drawn bold
    And the link "Plans" is marked by a bar at its inline start, in the text's color

  Scenario: Choosing a page from the Settings menu closes it and goes there
    Given a viewport of 1280 by 720 pixels
    When I open the address "/operations"
    And I skip to the content
    And I press Shift+Tab until focus is on the button "Settings"
    And I press Enter
    And I press Tab until focus is on the link "Log"
    And I press Enter
    Then focus is on the heading "Log"
    And the button "Settings" is collapsed
    And the button "Settings" is marked as the current page's group, drawn bold with a bar at its inline start
    And the page has no accessibility violations

  # No focus trap: Tab past the menu's last row leaves it, and the menu
  # closes behind it, so it covers nothing focus lands on.
  Scenario: Tab past the Settings menu's last row leaves it and closes it
    Given a viewport of 1280 by 720 pixels
    And a daemon with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    When I open the address "/repositories"
    And I skip to the content
    And I press Shift+Tab until focus is on the button "Settings"
    And I press Enter
    And I press Tab until focus is on the button "Sign out"
    And I press Tab
    Then focus is on a control in the main content
    And the button "Settings" is collapsed

  Scenario: The Settings menu opens on a press, never under the pointer, and a press outside it closes it
    Given a viewport of 1280 by 720 pixels
    When I open the address "/operations"
    And I rest the pointer on the button "Settings"
    Then the button "Settings" is collapsed
    When I press Tab until focus is on the button "Settings"
    And I press Enter
    Then the button "Settings" is expanded
    When I press the pointer on the main heading
    Then the button "Settings" is collapsed

  Scenario Outline: A sign-out that reaches no daemon is an error alert said assertively, and leaves the header's height as it was, at <width> pixels with <size> percent text in <colors>
    Given a viewport of <width> by <height> pixels
    And the reader sets the text size to <size> percent
    And the browser asks for "<colors>"
    And a daemon with sign-in on and the admin password "demo-admin-pass"
    When I open the address "/repositories"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Enter
    Then focus is on the heading "Repositories"
    When the height of the header is noted
    And the daemon has stopped
    And I press Shift+Tab until focus is on the button "Settings"
    And I press Enter
    And I press Tab until focus is on the button "Sign out"
    And I press Enter
    Then focus is on the error alert containing "did not answer"
    And the button "Settings" is collapsed
    And the page shows an error alert containing "did not answer"
    And the assertive region comes to contain "did not answer"
    And the header keeps the height noted
    And the page doesn't scroll sideways
    And no text is clipped
    And the page has no accessibility violations

    Examples:
      | width | height | size | colors       |
      | 1280  | 720    | 100  | light colors |

  # Below 58rem Sign out is a row of the menu's panel, so the button shows the
  # panel first. The panel stands over the top of the page, where the alert
  # is, so the failed sign-out hands focus to the alert, which closes the
  # panel: a sighted reader sees it, a screen reader lands on it (decision 160).
  Scenario: A sign-out that reaches no daemon from the menu below 58rem is an error alert said assertively, which takes focus and closes the menu, and leaves the header's height as it was, at 320 pixels with 200 percent text in dark colors
    Given a viewport of 320 by 256 pixels
    And the reader sets the text size to 200 percent
    And the browser asks for "dark colors"
    And a daemon with sign-in on and the admin password "demo-admin-pass"
    When I open the address "/repositories"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Enter
    Then focus is on the heading "Repositories"
    When I press Shift+Tab until focus is on the button "Menu"
    And I press Enter
    Then the button "Menu" is expanded
    When the height of the header is noted
    And the daemon has stopped
    And I press Tab until focus is on the button "Sign out"
    And I press Enter
    Then focus is on the error alert containing "did not answer"
    And the button "Menu" is collapsed
    And the page shows an error alert containing "did not answer"
    And the assertive region comes to contain "did not answer"
    And the header keeps the height noted
    And the page doesn't scroll sideways
    And no text is clipped
    And the page has no accessibility violations

  Scenario: A failed sign-out's error alert isn't shown again once the session has ended another way and the admin signs in again
    Given a daemon with sign-in on and the admin password "demo-admin-pass"
    When I open the address "/settings#signing-in"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Enter
    Then focus is on the heading "Settings"
    When the next sign-out reaches no daemon
    And I press Shift+Tab until focus is on the button "Settings"
    And I press Enter
    And I press Tab until focus is on the button "Sign out"
    And I press Enter
    Then the page shows an error alert containing "did not answer"
    When I press Tab until focus is on the button "Sign out everywhere"
    And I press Enter
    And I press Tab until focus is on the button "Sign out every browser"
    And I press Enter
    Then focus is on the heading "Sign in to Ladderback"
    When I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Enter
    Then focus is on the heading "Settings"
    And the page shows no error alert containing "did not answer"

  # Below 58rem the pages' links and the Settings button no longer fit on the
  # brand's line, so every page and Sign out sit in a panel behind a hamburger
  # button, as on most small screens (decision 143): the brand's line ends
  # with the icon-only button, a finger's target, and the panel stands under
  # it when shown.
  Scenario Outline: On a screen narrower than 58rem the pages' links and Sign out sit behind an icon-only Menu button, at <size> percent text
    Given a viewport of <width> by <height> pixels
    And the reader sets the text size to <size> percent
    And a daemon with sign-in on and the admin password "demo-admin-pass"
    When I open the address "/repositories"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Enter
    Then focus is on the heading "Repositories"
    And the header is under 9 rem tall
    And the button "Menu" is collapsed
    And the button "Menu" shows an icon and no words
    And the button "Menu" is at least 44 pixels square
    And the pages' links are hidden
    And the button "Sign out" is hidden
    And the banner doesn't show the running version
    And the page doesn't scroll sideways
    And no text is clipped
    And the page has no accessibility violations

    Examples:
      | width | height | size |
      | 390   | 844    | 100  |
      | 320   | 640    | 100  |
      | 320   | 256    | 200  |

  # The panel holds the Settings menu's rows as rows of its own, after the
  # pages', with no button of its own: no menu in a menu. Its rows stand in
  # one column, so the eye reads them in the order Tab reaches them, and a
  # line sets the Settings menu's rows apart from the pages' (#1895).
  Scenario: The Menu button shows the pages' links, then Settings, Log and Sign out, as rows of a panel in one column, Tab reaches each in order, and Escape hides them and returns focus to the button
    Given a viewport of 390 by 844 pixels
    And a daemon with sign-in on and the admin password "demo-admin-pass"
    When I open the address "/repositories"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Enter
    Then focus is on the heading "Repositories"
    When I press Shift+Tab until focus is on the button "Menu"
    And I press Enter
    Then the button "Menu" is expanded
    And the button "Menu" names the menu panel
    And the link "Ladderback" and the button "Menu" share a line
    And the menu panel is a bordered box with rounded corners, under the brand's line
    And the banner shows no button "Settings"
    And the rows of the panel of the button "Menu" are these, in order, in 1 column, each at least 2.75 rem tall:
      | row             |
      | Operations      |
      | Plans           |
      | Snapshots       |
      | Repositories    |
      | Pending changes |
      | Settings        |
      | Log             |
      | Sign out        |
    And the panel of the button "Menu" draws a line between its rows "Pending changes" and "Settings"
    And the panel of the button "Menu" draws a line between its rows "Log" and "Sign out"
    And the link "Repositories" is the current page, drawn bold
    And the link "Repositories" is marked by a bar at its inline start that no other row has
    When I press Tab
    Then focus is on the link "Operations"
    When I press Tab until focus is on the link "Log"
    And I press Tab
    Then focus is on the button "Sign out"
    When I press Escape
    Then the button "Menu" is collapsed
    And the pages' links are hidden
    And focus is on the button "Menu"
    And the header is under 9 rem tall
    And the page has no accessibility violations

  # The panel stands over the page, as the Settings menu's does, rather than
  # in its flow (decision 160): opening it moves nothing on the page, and
  # closing it moves nothing back.
  Scenario: Opening the menu below 58rem moves nothing on the page: its panel stands over it
    Given a viewport of 390 by 844 pixels
    And a daemon with sign-in on and the admin password "demo-admin-pass"
    When I open the address "/repositories"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Enter
    Then focus is on the heading "Repositories"
    When I note where the main heading stands
    And I press Shift+Tab until focus is on the button "Menu"
    And I press Enter
    Then the button "Menu" is expanded
    And the main heading stands where it stood
    And the panel of the button "Menu" covers the main heading
    When I press Escape
    Then the main heading stands where it stood
    And the page has no accessibility violations

  # A panel over the page closes once focus leaves the header's navigation,
  # so it never covers what focus moved to (2.4.11), as the Settings menu's
  # does (#1582).
  Scenario: Tab past the menu's last row leaves it and closes it
    Given a viewport of 390 by 844 pixels
    And a daemon with sign-in on and the admin password "demo-admin-pass"
    When I open the address "/repositories"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Enter
    Then focus is on the heading "Repositories"
    When I press Shift+Tab until focus is on the button "Menu"
    And I press Enter
    And I press Tab until focus is on the button "Sign out"
    And I press Tab
    Then the button "Menu" is collapsed
    And the pages' links are hidden

  # On a touch screen, with no Escape, a press outside is how a reader who
  # changed their mind closes the menu, as the Settings menu's (#1582). The
  # press lands on the header's band, which takes no focus: focus goes
  # nowhere, which leaves the menu open, so only the press closes it.
  Scenario: A press of the pointer outside the open menu closes it
    Given a viewport of 390 by 844 pixels
    And a daemon with sign-in on and the admin password "demo-admin-pass"
    When I open the address "/repositories"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Enter
    Then focus is on the heading "Repositories"
    When I press Shift+Tab until focus is on the button "Menu"
    And I press Enter
    Then the button "Menu" is expanded
    When I press the pointer on the header's band beside the panel of the button "Menu"
    Then the button "Menu" is collapsed
    And the pages' links are hidden

  # At 320 pixels with 200 percent text the closed header leaves the page's
  # heading on the first screen, and the open panel is one column of rows
  # over the page (decision 160).
  Scenario: At 320 by 568 pixels with 200 percent text the header leaves the main heading on the first screen, and the open menu is one column over the page
    Given a viewport of 320 by 568 pixels
    And the reader sets the text size to 200 percent
    And a daemon with sign-in on and the admin password "demo-admin-pass"
    When I open the address "/repositories"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Enter
    Then focus is on the heading "Repositories"
    And the main heading is inside the window
    When I note where the main heading stands
    And I press Shift+Tab until focus is on the button "Menu"
    And I press Enter
    Then the rows of the panel of the button "Menu" are these, in order, in 1 column, each at least 2.75 rem tall:
      | row             |
      | Operations      |
      | Plans           |
      | Snapshots       |
      | Repositories    |
      | Pending changes |
      | Settings        |
      | Log             |
      | Sign out        |
    And the main heading stands where it stood
    And the page doesn't scroll sideways
    And no text is clipped

  # The panel's box and the current page's bar are what tell the reader where
  # the menu is and where they are, so they stay in the reader's colors.
  Scenario Outline: The menu panel's border and the current page's bar stand apart from what they lie on, in <colors>
    Given a viewport of 390 by 844 pixels
    And the browser asks for "<colors>"
    And a daemon with sign-in on and the admin password "demo-admin-pass"
    When I open the address "/repositories"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Enter
    Then focus is on the heading "Repositories"
    When I press Shift+Tab until focus is on the button "Menu"
    And I press Enter
    Then the menu panel's border and the bar of the link "Repositories" show, at least 3 to 1 against what they lie on
    And the page has no accessibility violations

    Examples:
      | colors        |
      | light colors  |
      | dark colors   |
      | forced colors |

  # The button is drawn below 58rem alone. Where it isn't, Escape has nothing
  # to close and nowhere to return focus to, so it changes nothing.
  Scenario: Escape in the header with the window widened past 58rem leaves the Menu button as it was
    Given a viewport of 390 by 844 pixels
    And a daemon with sign-in on and the admin password "demo-admin-pass"
    When I open the address "/repositories"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Enter
    Then focus is on the heading "Repositories"
    When I press Shift+Tab until focus is on the button "Menu"
    And I press Enter
    Then the button "Menu" is expanded
    When the window widens to 1280 pixels
    And I press Tab until focus is on the link "Pending changes"
    And I press Escape
    Then focus is on the link "Pending changes"
    When the window narrows to 390 pixels
    Then the button "Menu" is expanded
    And the pages' links are shown below the brand's line, each at least 2.75 rem tall
    And the page has no accessibility violations

  Scenario: Choosing a page from the menu closes it again
    Given a viewport of 390 by 844 pixels
    And a daemon with sign-in on and the admin password "demo-admin-pass"
    When I open the address "/repositories"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Enter
    Then focus is on the heading "Repositories"
    When I press Shift+Tab until focus is on the button "Menu"
    And I press Enter
    Then the button "Menu" is expanded
    When I press Tab
    And I press Enter
    Then focus is on the heading "Operations"
    And the button "Menu" is collapsed
    And the pages' links are hidden
    And the page has no accessibility violations

  Scenario: Choosing the current page from the menu closes it too
    Given a viewport of 390 by 844 pixels
    And a daemon with sign-in on and the admin password "demo-admin-pass"
    When I open the address "/repositories"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Enter
    Then focus is on the heading "Repositories"
    When I press Shift+Tab until focus is on the button "Menu"
    And I press Enter
    Then the button "Menu" is expanded
    When I press Tab until focus is on the link "Repositories"
    And I press Enter
    Then the button "Menu" is collapsed
    And the pages' links are hidden
    And the page has no accessibility violations

  Scenario: Signing out from the menu and in again finds the menu closed, whatever the Menu button showed
    Given a viewport of 390 by 844 pixels
    And a daemon with sign-in on and the admin password "demo-admin-pass"
    When I open the address "/repositories"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Enter
    Then focus is on the heading "Repositories"
    When I press Shift+Tab until focus is on the button "Menu"
    And I press Enter
    Then the button "Menu" is expanded
    When I press Tab until focus is on the button "Sign out"
    And I press Enter
    Then the main heading reads "Sign in to Ladderback"
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Enter
    Then focus is on the heading "Repositories"
    And the button "Menu" is collapsed
    And the pages' links are hidden
    And the page has no accessibility violations

  # The header's links are the shared link (§4.5) standing alone, in the
  # color of the text around them, the product's name and the pages' links
  # alike: with nothing around them to be told from, they show no underline
  # until the pointer is on one (#1452, decision 152). The current page is
  # told by its weight and a bar at its start, and the page's own action is
  # the first Ladder Blue on the screen (decision 141). A page of the
  # navigation is current on its own path and on every page below it, as a
  # snapshot's page is below the Snapshots page.
  Scenario Outline: The product's name and the pages' links stand without an underline, in the color of the text around them, and the page the reader is in is marked bold with a bar, in <colors>
    Given a viewport of 1280 by 720 pixels
    And the browser asks for "<colors>"
    When I open the address "/snapshots/demo/3f2a"
    Then no link in the banner is underlined, 6 in all
    And each link in the banner is drawn in its tone:
      | link            | color              |
      | Ladderback      | the text around it |
      | Operations      | the text around it |
      | Plans           | the text around it |
      | Snapshots       | the text around it |
      | Repositories    | the text around it |
      | Pending changes | the text around it |
    And the link "Snapshots" is the current page, drawn bold
    And the link "Snapshots" is marked by a bar at its inline start, in the text's color
    And the link "Ladderback" is not the current page, drawn in the weight of the text around it
    When I rest the pointer on the link "Plans"
    Then the link "Plans" is underlined below its letters
    And the page has no accessibility violations

    Examples:
      | colors       |
      | light colors |
      | dark colors  |

  Scenario: Under forced colors the product's name and the pages' links take the system's link color, show no underline at rest and keep the current page's bar
    Given a viewport of 1280 by 720 pixels
    And the browser asks for "forced colors"
    When I open the address "/operations"
    Then every link in the banner is drawn in the system's link color, 6 in all
    And no link in the banner is underlined, 6 in all
    And the link "Operations" is the current page, drawn bold
    And the link "Operations" is marked by a bar at its inline start, in the text's color

  # On a hub the machines it serves are its first job, so the navigation's
  # first link is Machines, to the dashboard at the start page, current
  # there and on each machine's page. The product's name still leads to the
  # start page, but no longer stands in for the dashboard, so it is never
  # the current page on a hub (#1893, decision 197).
  Scenario: On a hub the first link is Machines, current on the dashboard, and the product's name isn't the current page
    Given a viewport of 1280 by 720 pixels
    And a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the plan "demo-home" has been backed up 1 times
    When I open the address "/"
    Then the navigation shows these links, in order:
      | link            |
      | Machines        |
      | Operations      |
      | Plans           |
      | Snapshots       |
      | Repositories    |
      | Pending changes |
    And the link "Machines" is the current page, drawn bold
    And the link "Machines" is marked by a bar at its inline start, in the text's color
    And the link "Ladderback" is not the current page, drawn in the weight of the text around it
    And the page has no accessibility violations
    When I open the address "/operations"
    Then the link "Operations" is the current page, drawn bold
    And the link "Machines" is not the current page, drawn in the weight of the text around it

  # The page shown decides, not its path: an address that names a machine
  # the hub hasn't approved (a removed one, an old bookmark) shows the page
  # not found, which is in no page's section, though its path is below
  # Machines.
  Scenario: On a hub the link Machines is current on a machine's page, and no link is on the page not found at a machine's address
    Given a viewport of 1280 by 720 pixels
    And a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the plan "demo-home" has been backed up 1 times
    And a machine named "demo-laptop" is approved on the hub
    When I open the page of the machine "demo-laptop"
    Then the link "Machines" is the current page, drawn bold
    And the link "Ladderback" is not the current page, drawn in the weight of the text around it
    When I open the address "/machines/no-such-id"
    Then the page shows the heading "Page not found"
    And no link in the banner is the current page

  # A path below a page of the navigation that is no page of its own is
  # the page not found: no link says the reader is in its section. A
  # daemon that isn't a hub has no link Machines, and its product's name
  # is still the start page's current link, unmarked to the eye (decision
  # 141). A page at its address with a trailing slash is still that page.
  Scenario: On a daemon that isn't a hub, a page not found marks no link of the header current, whatever its path
    Given a viewport of 1280 by 720 pixels
    When I open the address "/"
    Then the navigation shows these links, in order:
      | link            |
      | Operations      |
      | Plans           |
      | Snapshots       |
      | Repositories    |
      | Pending changes |
    And the link "Ladderback" in the banner is marked as the current page
    When I open the address "/snapshots/demo"
    Then the page shows the heading "Page not found"
    And no link in the banner is the current page
    When I open the address "/settings/more"
    Then the page shows the heading "Page not found"
    And no link in the banner is the current page
    And the button "Settings" is not marked as the current page's group
    When I open the address "/operations/"
    Then the link "Operations" is the current page, drawn bold

  # With Machines first the hub's line is one link longer: at 58rem it fits
  # by 128 px in the macOS system font and by 58 px in DejaVu Sans, CI's
  # Linux font. With the Pending changes count (#1476) it may wrap in
  # DejaVu Sans (decision 197, "Known limits").
  Scenario: On a hub the header is one line at 58rem, with Machines first
    Given a viewport of 928 by 720 pixels
    And a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the plan "demo-home" has been backed up 1 times
    When I open the address "/operations"
    Then the navigation shows these links, in order:
      | link            |
      | Machines        |
      | Operations      |
      | Plans           |
      | Snapshots       |
      | Repositories    |
      | Pending changes |
    And the link "Ladderback", the pages' links and the button "Settings" share one line
    And the page doesn't scroll sideways
    And no text is clipped

  Scenario: On a hub with the longer words of a pseudolocale, the pages' links and the Settings button still share one line
    Given a viewport of 1280 by 720 pixels
    And the language chosen in this browser is "en-XA"
    And a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the plan "demo-home" has been backed up 1 times
    When I open the address "/operations"
    Then the navigation shows 6 links
    And the pages' links and the banner's one button share the header's last line
    And the page doesn't scroll sideways

  # Below 58rem the panel's rows stand in one column at any width the panel
  # has, so reading down it and pressing Tab meet the rows in one order, and
  # a line sets the Settings menu's rows apart from the pages' with sign-in
  # off too, where no Sign out follows them (#1895).
  Scenario: At 768 pixels with sign-in off the menu's rows stand in one column in the order Tab reaches them, the Settings menu's set apart by a line
    Given a viewport of 768 by 1024 pixels
    When I open the address "/operations"
    And I press Tab until focus is on the button "Menu"
    And I press Enter
    Then the rows of the panel of the button "Menu" are these, in order, in 1 column, each at least 2.75 rem tall:
      | row             |
      | Operations      |
      | Plans           |
      | Snapshots       |
      | Repositories    |
      | Pending changes |
      | Settings        |
      | Log             |
    And the panel of the button "Menu" draws a line between its rows "Pending changes" and "Settings"
    And the page has no accessibility violations
    When I press Tab
    Then focus is on the link "Operations"
    When I press Tab until focus is on the link "Pending changes"
    And I press Tab
    Then focus is on the link "Settings"

  # The bold of the current page's link takes no room of its own: each link
  # is as wide as its bold words, so moving from page to page moves no link
  # under the reader's eye, on the line and at the switch (#1896).
  Scenario Outline: Moving between pages moves no link of the header and not the Settings button, at <width> pixels
    Given a viewport of <width> by 720 pixels
    And a hub with sign-in off
    When I open the address "/"
    Then the navigation shows 6 links
    When I note where each link and button of the navigation starts
    And I open the address "/operations"
    Then the navigation shows 6 links
    And each link and button of the navigation starts where it started
    When I open the address "/proposals"
    Then the navigation shows 6 links
    And each link and button of the navigation starts where it started
    When I open the address "/log"
    Then the navigation shows 6 links
    And the button "Settings" is marked as the current page's group, drawn bold with a bar at its inline start
    And each link and button of the navigation starts where it started

    Examples:
      | width |
      | 1440  |
      | 928   |

  # With sign-in off nothing follows Log in the Settings menu, so nothing is
  # drawn under it: no hairline and no room for a Sign out that isn't there
  # (#1897). Signed in, the hairline sets Sign out apart.
  Scenario: With sign-in off the Settings menu ends at Log, with no line under it, at 1280 pixels
    Given a viewport of 1280 by 720 pixels
    When I open the address "/operations"
    And I press Tab until focus is on the button "Settings"
    And I press Enter
    Then the panel of the button "Settings" ends at its row "Log", with nothing drawn under it

  Scenario: With sign-in off the menu's panel ends at Log, with no line under it, at 390 pixels
    Given a viewport of 390 by 844 pixels
    When I open the address "/operations"
    And I press Tab until focus is on the button "Menu"
    And I press Enter
    Then the panel of the button "Menu" ends at its row "Log", with nothing drawn under it

  # On a hub the link Machines says how many machines need attention, as the
  # hub judges them (decision 198), in its words and so in its name, on
  # every page: the one count the header carries, in the text's own color,
  # never red (#1894). With none it is "Machines" alone. The hub has no
  # plans, so it needs attention too.
  Scenario: On a hub the link Machines says in words how many machines need attention, on every page
    Given a viewport of 1280 by 720 pixels
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan   | last run | last run minutes ago | next run in minutes |
      | photos | failed   | 120                  |                     |
    When I open the address "/operations"
    Then the navigation's first link comes to read "Machines (2 need attention)"
    And each link in the banner is drawn in its tone:
      | link                        | color              |
      | Ladderback                  | the text around it |
      | Machines (2 need attention) | the text around it |
      | Operations                  | the text around it |
      | Plans                       | the text around it |
      | Snapshots                   | the text around it |
      | Repositories                | the text around it |
      | Pending changes             | the text around it |
    And the page has no accessibility violations
    When I open the address "/"
    Then the navigation's first link comes to read "Machines (2 need attention)"
    And the link "Machines (2 need attention)" is the current page, drawn bold
    When I open the page of the machine "demo-laptop"
    Then the navigation's first link comes to read "Machines (2 need attention)"
    And the link "Machines (2 need attention)" is the current page, drawn bold

  # Away from the dashboard and a machine's page, the count is read as a
  # page opens and holds while the reader is on it, so nothing in the header
  # changes under them and its height holds (2.2.2; decision 200): a plan
  # falling overdue on the hub's clock shows once another page opens. The
  # page has read the plan overdue before the count is checked, so the
  # check holds what was read.
  Scenario: On a hub the count on the link Machines holds while the reader is on Operations, and the next page opened reads it again
    Given a viewport of 1280 by 720 pixels
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan   | last run | last run minutes ago | next run in minutes |
      | photos | failed   | 120                  |                     |
    And a machine named "demo-desktop" is approved on the hub
    And "demo-desktop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | last success minutes ago | next run in minutes | overdue in seconds |
      | documents | succeeded | 60                   | 60                       | 1                   | 8                  |
    When I open the address "/operations"
    Then the navigation shows 6 links
    And the navigation's first link comes to read "Machines (2 need attention)"
    When the page has read that "demo-desktop" needs attention
    Then the navigation's first link still reads "Machines (2 need attention)"
    When I press Tab until focus is on the link "Plans"
    And I press Enter
    Then the navigation's first link comes to read "Machines (3 need attention)"

  # On the dashboard the count follows the machines live, as the cards do.
  # The hub's own plan has backed up, so it needs no attention.
  Scenario: On the dashboard the count on the link Machines follows the machines live, and shows nothing while none needs attention
    Given a viewport of 1280 by 720 pixels
    And a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the plan "demo-home" has been backed up 1 times
    And a machine named "demo-desktop" is approved on the hub
    And "demo-desktop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | last success minutes ago | next run in minutes | overdue in seconds |
      | documents | succeeded | 60                   | 60                       | 1                   | 8                  |
    When I open the web UI
    Then the page shows the machine "demo-desktop"
    And the navigation shows 6 links
    And the navigation's first link comes to read "Machines"
    And the navigation's first link comes to read "Machines (1 needs attention)"

  # Pause live updates on the dashboard holds what the page shows, the
  # header's count with it (A3): it changes once the reader resumes. The
  # cards are read before the pause, so it holds what was read; the pause
  # counting the plan falling overdue as a change waiting shows the page
  # has read it before the count is checked.
  Scenario: A pause on the dashboard holds the count on the link Machines until it resumes
    Given a viewport of 1280 by 720 pixels
    And a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the plan "demo-home" has been backed up 1 times
    And a machine named "demo-desktop" is approved on the hub
    And "demo-desktop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | last success minutes ago | next run in minutes | overdue in seconds |
      | documents | succeeded | 60                   | 60                       | 1                   | 8                  |
    When I open the web UI
    Then the page shows the machine "demo-desktop"
    And the navigation's first link comes to read "Machines"
    When I skip to the content
    And I press Tab until focus is on the button "Pause live updates"
    And I press Enter
    Then the button "Pause live updates" is described by "Live updates are paused. One change is waiting."
    And the navigation's first link still reads "Machines"
    When I press Enter
    Then the navigation's first link comes to read "Machines (1 needs attention)"

  # A pause ends with the page that took it (decision 65): a machine's page
  # opened from a paused dashboard is live, and so is the count.
  Scenario: A pause on the dashboard ends with the page, so a machine's page opened from it is live, the count on the link Machines with it
    Given a viewport of 1280 by 720 pixels
    And a hub with sign-in off and a demo plan "demo-home" with a tiny scratch repository
    And the plan "demo-home" has been backed up 1 times
    And a machine named "demo-desktop" is approved on the hub
    And "demo-desktop" reported these plans to the hub, and 0 more it left out:
      | plan      | last run  | last run minutes ago | last success minutes ago | next run in minutes | overdue in seconds |
      | documents | succeeded | 60                   | 60                       | 1                   | 8                  |
    When I open the web UI
    Then the page shows the machine "demo-desktop"
    When I skip to the content
    And I press Tab until focus is on the button "Pause live updates"
    And I press Enter
    Then the button "Pause live updates" is pressed
    And the button "Pause live updates" is described by "Live updates are paused. One change is waiting."
    And the navigation's first link still reads "Machines"
    When I press Tab until focus is on the link "demo-desktop"
    And I press Enter
    Then the page's address is the page of the machine "demo-desktop"
    And the button "Pause live updates" is not pressed
    And the navigation's first link comes to read "Machines (1 needs attention)"

  # With a count the hub's line is longer than the frame holds in Linux's
  # fonts, so the navigation moves whole onto a line of its own under the
  # brand, as decision 197 designed: nothing clipped, nothing scrolled.
  Scenario: On a hub with a machine needing attention the header keeps its navigation whole on one line under the brand, at 928 pixels
    Given a viewport of 928 by 720 pixels
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan   | last run | last run minutes ago | next run in minutes |
      | photos | failed   | 120                  |                     |
    When I open the address "/operations"
    Then the navigation's first link comes to read "Machines (2 need attention)"
    And the pages' links and the banner's one button share the header's last line
    And the page doesn't scroll sideways
    And no text is clipped

  # A pseudolocale's longer words wrap the navigation's own list too, inside
  # the window.
  Scenario: On a hub with a machine needing attention and the longer words of a pseudolocale, the header stays inside the window
    Given a viewport of 1280 by 720 pixels
    And the language chosen in this browser is "en-XA"
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan   | last run | last run minutes ago | next run in minutes |
      | photos | failed   | 120                  |                     |
    When I open the address "/operations"
    Then the navigation's first link comes to name the count 2
    And the page doesn't scroll sideways
    And no text is clipped

  # At 320 pixels with 200 percent text the count stands in the menu's first
  # row, its words wrapping inside it: nothing clipped, nothing scrolled.
  Scenario: On a hub with a machine needing attention the menu's first row says so at 320 pixels with 200 percent text, inside the window
    Given a viewport of 320 by 568 pixels
    And the reader sets the text size to 200 percent
    And a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    And "demo-laptop" reported these plans to the hub, and 0 more it left out:
      | plan   | last run | last run minutes ago | next run in minutes |
      | photos | failed   | 120                  |                     |
    When I open the address "/operations"
    And I press Tab until focus is on the button "Menu"
    And I press Enter
    Then the navigation's first link comes to read "Machines (2 need attention)"
    And the page doesn't scroll sideways
    And no text is clipped
    And the page has no accessibility violations

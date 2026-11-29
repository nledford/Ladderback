@ui
Feature: The machine card
  The machine card (technical design §4.5; §16, decisions 175 and 189) is
  one machine at a glance on the hub's dashboard: an article named by its
  heading, the machine's hostname, which marks the hub's own card "This hub"
  in words. The hostname is a link to the machine's page, named by the
  hostname alone, and the card's first stop for Tab. Right after the heading
  stands its status in a status badge, at one height on every card of a
  row, then, when the machine needs attention, the words that say why,
  after an icon hidden from a screen reader; never by color alone, and
  never by a colored edge or fill. Then whether the machine is online and
  the progress of the operation it runs in the shared progress bar, which is
  never announced, and, while it backs up a plan the card can name, says so
  in words that name the plan rather than saying again that it runs. Then
  its facts in a description list laid out as a ledger, each term beside its
  value in two shared columns, or above it where the card is narrow. Its
  groups, its name and status, its state, its facts and its actions, stand
  farther apart than the parts within each. Its one action, on the hub's
  own card, is the Back up menu, which ends the card's actions. Its title's
  link, its menu and a running machine's progress bar are its stops for
  Tab, and the card itself is never one, nor a control. It is flat: the
  page's color in a 1px edge in Field Edge with the small corner, and no
  shadow (the Flat Ledger Rule). Cards stand in a grid that wraps by its own
  width: one column at 320 px with 200 % text, where no word breaks inside
  itself and no card runs much past a screen, and several side by side on a
  wide page.

  Scenario: A card's hostname is a link to its machine's page and its first stop for Tab, and the card itself is never one
    When I open the "Machine card" demo
    And I press Tab
    Then focus is on the link "demo-hub"
    And the link "demo-hub" is the title of the article "demo-hub This hub", its first stop for Tab, leading to "/machines/demo-hub"
    When I press Tab
    Then focus is on the button "Back up demo-hub"
    And the button "Back up demo-hub" is a disclosure menu's, the last control of the article "demo-hub This hub"
    When I press Tab
    Then focus is on the link "demo-laptop"
    And the link "demo-laptop" is the title of the article "demo-laptop", its first stop for Tab, leading to "/machines/demo-laptop"
    When I press Tab
    Then focus is on the link "demo-desktop"
    And no article of the "Machine card" demo holds a link but its title's
    And the article "demo-hub This hub" holds the heading "demo-hub This hub" at level 3
    And the article "demo-laptop" tells its facts in a description list

  Scenario: A card's status badge is the first thing after its heading, then the attention mark
    When I open the "Machine card" demo
    Then the article "demo-hub This hub" tells its status "Succeeded" first after its heading, with no attention mark
    And the article "demo-laptop" tells its status "Failed" first after its heading, then the words "Needs attention: The last run of photos failed."
    And the article "demo-desktop" tells its status "Running" first after its heading, with no attention mark

  Scenario: The status badges of cards side by side stand at one height, whatever their headings hold
    Given a viewport of 1440 by 900 pixels
    When I open the "Machine card" demo
    Then the demo's cards stand side by side
    And these status badges of the demo's cards stand at one height:
      | card              | status    |
      | demo-hub This hub | Succeeded |
      | demo-laptop       | Failed    |

  Scenario: The attention mark says why in words, after an icon a screen reader doesn't hear
    When I open the "Machine card" demo
    Then the article "demo-laptop" tells its status "Failed" first after its heading, then the words "Needs attention: The last run of photos failed."
    And the attention mark of the article "demo-laptop" has an icon hidden from a screen reader
    And the article "demo-hub This hub" has no attention mark

  Scenario: A running machine's card says "Running" once, its progress bar naming the plan it backs up
    When I open the "Machine card" demo
    Then the article "demo-desktop" tells its status "Running" first after its heading, with no attention mark
    And the progress bar "Backing up photos" shows 25 percent
    And the progress bar "Backing up photos" shows the words it is named by
    And the article "demo-desktop" says "running" once in words
    And the page has no live region but the announcer's

  Scenario Outline: A card is flat, in the page's color inside a 1px Field Edge, with no shadow, in <colors>
    Given the browser asks for "<colors>"
    When I open the "Machine card" demo
    Then each card of the demo is drawn on the page's background inside a 1px edge in "--field-edge", with no shadow
    And the page has no accessibility violations

    Examples:
      | colors       |
      | light colors |
      | dark colors  |

  Scenario: At 320 pixels with text at 200 percent the demo's cards stand in one column inside the page, no word breaking inside itself
    Given a viewport of 320 by 640 pixels
    And the reader sets the text size to 200 percent
    When I open the "Machine card" demo
    Then the demo's cards stand in one column, each inside the page
    And each part of each card of the "Machine card" demo stands inside it
    And no word of a card of the "Machine card" demo breaks inside itself
    And each status badge of the "Machine card" demo keeps its icon on its word's line
    And each card of the "Machine card" demo stands at most 1400 pixels tall
    And each term of each card of the "Machine card" demo stands above its value
    And the page doesn't scroll sideways

  Scenario: On a wide page a card's facts are a ledger, each value starting where the others do, beside its term
    Given a viewport of 1440 by 900 pixels
    When I open the "Machine card" demo
    Then the values of each card of the "Machine card" demo start at one inline position, each beside its term
    And the groups of each card of the "Machine card" demo stand farther apart than the parts within them

  Scenario: On a wide page the demo's cards stand side by side
    Given a viewport of 1280 by 800 pixels
    When I open the "Machine card" demo
    Then the demo's cards stand side by side

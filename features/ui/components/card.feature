@ui
Feature: The card
  The card (technical design §4.5; DESIGN.md, The Summary Card Rule) is the
  shared frame of a summary of one thing that stands on its own: an article
  named by its title, a heading at the level its caller gives, which takes
  focus from a script alone, and whose words are a link to the thing's own
  page where it has one, the card's first stop for Tab. Then its status,
  where it has one: a status badge first, then the attention mark that says
  why; then its body; then, where it has any, its actions, a row of
  controls at its foot and its inline end, which wraps where the card is
  narrow, and which a disclosure menu always ends. Cards side by side line
  their parts up, so their badges stand at one height. The card itself is
  never a control: never a link, a button or a stop for Tab, so a keyboard
  user passes only through its title's link and its actions. It is flat:
  the page's color inside a 1px edge in Field Edge with the small corner, no
  stripe and no shadow. Its padding follows the window's width, as a
  table's does, so a narrow card at 200 % text keeps room for its words. It
  takes no tone and no size.

  Scenario: A card is an article named by its title, which takes focus from a script alone
    When I open the "Card" demo
    Then the demo's card "Demo summary" is an article named by its heading at level 3
    And the demo's card "Demo summary with controls" is an article named by its heading at level 3
    And the demo's card "Demo summary at level 2" is an article named by its heading at level 2
    And the heading of the demo's card "Demo summary" takes focus from a script

  Scenario: A card without actions holds nothing that takes focus
    When I open the "Card" demo
    Then the demo's card "Demo summary" is no control and takes no focus
    And the demo's card "Demo summary" holds nothing that takes focus

  Scenario: A card's status stands first after its title, its badge before the attention mark
    When I open the "Card" demo
    Then the demo's card "Demo summary" tells its status "Succeeded" first after its title, with no attention mark
    And the demo's card "Demo summary with controls" tells its status "Failed" first after its title, then the words "Needs attention: Its demo check failed."
    And the attention mark of the demo's card "Demo summary with controls" has an icon hidden from a screen reader

  Scenario: Tab passes through a card's title link first, then its actions in their order, a disclosure menu last
    When I open the "Card" demo
    Then the demo's card "Demo summary with controls" is no control and takes no focus
    And the demo's card "Demo summary with controls" holds no link but its title's
    When I press Tab
    Then focus is on the link "Demo summary with controls"
    And the link "Demo summary with controls" is the title of the demo's card "Demo summary with controls", its first stop for Tab
    When I press Tab
    Then focus is on the button "Act on the demo summary with controls"
    When I press Tab
    Then focus is on the button "More for the demo summary with controls"
    And the button "More for the demo summary with controls" is a disclosure menu's, the last control of the demo's card "Demo summary with controls"
    When I press Tab
    Then focus has left the "Card" demo

  Scenario Outline: A card's parts stand inside it, its actions at its foot and its inline end, its menu opening inside the window, at <width> pixels with text at <size> percent
    Given a viewport of <width> by 800 pixels
    And the reader sets the text size to <size> percent
    When I open the "Card" demo
    Then each part of the demo's card "Demo summary with controls" stands inside it
    And the actions of the demo's card "Demo summary with controls" stand at its foot and its inline end, each inside it
    And the page doesn't scroll sideways
    When I press Tab until focus is on the button "More for the demo summary with controls"
    And I press Enter
    Then the menu of the button "More for the demo summary with controls" lies inside the window

    Examples:
      | width | size |
      | 320   | 200  |
      | 1280  | 100  |

  Scenario: At 320 pixels with text at 200 percent, a card's padding shrinks as a table's does, its words stand whole and its badges keep their icons
    Given a viewport of 320 by 800 pixels
    And the reader sets the text size to 200 percent
    When I open the "Card" demo
    Then each card of the "Card" demo keeps 8 pixels of padding inside its edge
    And each part of each card of the "Card" demo stands inside it
    And no word of a card of the "Card" demo breaks inside itself
    And each status badge of the "Card" demo keeps its icon on its word's line
    And the page doesn't scroll sideways

  Scenario Outline: A card is drawn flat, the page's color inside a 1px Field Edge with the small corner and no shadow, in <colors>
    Given the browser asks for "<colors>"
    When I open the "Card" demo
    Then each card of the "Card" demo is drawn on the page's background inside a 1px edge in "--field-edge" with the corner "--radius-small", and no shadow
    And the page has no accessibility violations

    Examples:
      | colors       |
      | light colors |
      | dark colors  |

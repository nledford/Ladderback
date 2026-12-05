@ui
Feature: The dialog
  A dialog opens from a button, keeps focus inside it, closes on Escape and
  returns focus to the button.

  Scenario: A dialog opens from a button, traps focus, closes on Escape and returns focus
    When I open the component gallery
    And I skip to the content
    And I press Tab until focus is on the button "Open the demo dialog"
    And I press Enter
    Then focus is inside the dialog "Demo dialog"
    And I press Tab until focus is on the button "Close the demo dialog"
    And I press Tab
    Then focus is on the first control of the dialog "Demo dialog"
    When I press Escape
    Then focus is on the button "Open the demo dialog"

  Scenario: A dialog can start on a button of its own, hand Escape to its page, and close once its page has answered
    When I open the component gallery
    And I skip to the content
    And I press Tab until focus is on the button "Open the demo warning"
    And I press Enter
    Then the dialog "Demo warning" opens with focus on the button "Keep the demo warning"
    And the dialog "Demo warning" is described as saying "Escape keeps this warning open"
    And the page has no accessibility violations
    When I press Escape
    Then the dialog "Demo warning" politely says "The page keeps the demo warning open."
    And the dialog "Demo warning" stays open
    When I press Tab
    Then focus is on the first control of the dialog "Demo warning"
    And focus is on the button "Answer the demo warning"
    When I press Enter
    Then the dialog "Demo warning" is closed
    And focus is on the button "Open the demo warning"

  Scenario: A dialog can be titled under its section and return focus to the control it names, even one drawn anew
    When I open the component gallery
    And I skip to the content
    And I press Tab until focus is on the button "Turn the demo setting on"
    And I press Enter
    Then the dialog "Demo setting" opens with focus on the button "Keep the demo setting"
    And the dialog "Demo setting" is titled by a heading at level 3
    And the dialog "Demo setting" is described as saying "drawn anew"
    And the page has no accessibility violations
    When I press Tab
    Then focus is on the button "Change the demo setting"
    When I press Enter
    Then the dialog "Demo setting" is closed
    And focus is on the button "Turn the demo setting off"

  # A browser tells the page a dialog closed with a `close` event it queues,
  # and Chromium has been seen to raise it after the reader's next key press
  # (#2039). Focus is back on the opener as the dialog closes, so that late
  # event has nothing left to do: it never takes focus back from where the
  # reader has moved it since.
  Scenario Outline: Focus returns as a dialog closes on Escape, and a late close event leaves it where the reader moved it
    When I open the component gallery
    And I skip to the content
    And I press Tab until focus is on the button "<opener>"
    And I press Enter
    And I press Escape while the browser holds back the dialog's close event
    Then focus is already on the button "<opener>"
    When I press Tab
    Then focus stays where Tab put it as the dialog's held close event comes

    Examples:
      | opener                   |
      | Turn the demo setting on |
      | Open a demo review       |

  # The control the dialog returns to is drawn anew as it closes, so the
  # browser's own return finds the old one gone: the dialog's return to
  # `returns_to`, as it closes, is all that puts focus on the new one.
  Scenario: Focus returns to a control drawn anew as its dialog closes, and a late close event leaves it where the reader moved it
    When I open the component gallery
    And I skip to the content
    And I press Tab until focus is on the button "Turn the demo setting on"
    And I press Enter
    And I press Tab until focus is on the button "Change the demo setting" in the dialog
    And I press Enter while the browser holds back the dialog's close event
    Then focus is already on the button "Turn the demo setting off"
    When I press Tab
    Then focus stays where Tab put it as the dialog's held close event comes

  # The Close button does all a close does as it is pressed: the polite
  # message held while the dialog was open is said before the late event.
  Scenario: The Close button closes its dialog at once, its held message said before a late close event
    When I open the component gallery
    And I skip to the content
    And I press Tab until focus is on the button "Open the demo dialog"
    And I press Enter
    And I press Tab until focus is on the button "Say politely: backup finished" in the dialog
    And I press Enter
    And I press Tab until focus is on the button "Close the demo dialog" in the dialog
    And I press Enter while the browser holds back the dialog's close event
    Then focus is already on the button "Open the demo dialog"
    And the polite region reads "Backup finished."
    When I press Tab
    Then focus stays where Tab put it as the dialog's held close event comes

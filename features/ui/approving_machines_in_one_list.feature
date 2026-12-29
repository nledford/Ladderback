@ui
Feature: Approving several machines waiting after the hub's recovery in one list
  While two or more machines wait after the hub was rebuilt from its
  Recovery Kit, "Approve several machines" opens one review that lists them
  all, each with a checkbox, its machine ID, what is flagged about it, its key
  fingerprint and what pairing changes on it, and approves the ones chosen with one step-up, all or none.
  The boxes start unchecked: each tick says its fingerprint was compared, and
  only the ticked ones are sent. No box ticked, two under one machine ID or
  name, or a ticked box whose machine no longer waits, checked against the
  live list on the press whether paused or not, is said on the boxes and
  sends nothing. A box whose machine leaves the list while the review is open
  is marked in its place, unannounced. A list the hub refuses is said in the
  review, and nothing is approved; a refusal that names a ticked machine is
  said on its box, which takes focus (§16, decision 185).

  Scenario: Two of three machines are chosen and approved with one step-up, by keyboard
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And a machine named "demo-desktop" waits for approval on the hub
    And the hub lists "demo-laptop" as waiting after the recovery
    And the hub lists "demo-desktop" as waiting after the recovery
    And a machine named "demo-nas" waits for approval on the hub
    And the hub lists "demo-nas" as waiting after the recovery
    And the hub approves the list of machines it is asked to
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Approve several machines"
    And I press Enter
    Then focus is on the button "Cancel"
    And the dialog "Approve machines back after the recovery" shows the key fingerprints "demo-laptop" and "demo-desktop" showed
    And the checkboxes "demo-laptop" and "demo-desktop" start unchecked
    And the page has no accessibility violations
    When I press Tab until focus is on the checkbox "demo-laptop" in the dialog
    And I press Space
    And I press Tab until focus is on the checkbox "demo-desktop" in the dialog
    And I press Space
    And I press Tab until focus is on the textbox "Hub key fingerprint" in the dialog
    And I type the hub key's fingerprint
    And I press Tab until focus is on the button "Approve the chosen machines" in the dialog
    And I press Enter
    Then the hub was asked to approve "demo-laptop" and "demo-desktop" under the keys it listed, in one request
    And the dialog "Approve machines back after the recovery" is closed
    And the page says "2 machines approved."
    And the table "Waiting for approval" no longer lists "demo-laptop"
    And the table "Waiting for approval" no longer lists "demo-desktop"
    And focus is on the heading "Waiting for approval"

  Scenario: Cancel gives focus back to the button
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And a machine named "demo-desktop" waits for approval on the hub
    And the hub lists "demo-laptop" as waiting after the recovery
    And the hub lists "demo-desktop" as waiting after the recovery
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Approve several machines"
    And I press Enter
    And I press Escape
    Then focus is on the button "Approve several machines"

  Scenario: A flagged machine's checkbox says what approving it drops
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And the hub lists a second "demo-laptop" under its machine ID with another key, both waiting after the recovery
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Approve several machines"
    And I press Enter
    Then the checkbox "demo-laptop, key" of the second key is described as saying "Another machine waits under this machine ID"
    And the page has no accessibility violations

  Scenario: Choosing none says so on the list, keeps the step-up, and asks the hub nothing
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And a machine named "demo-desktop" waits for approval on the hub
    And the hub lists "demo-laptop" as waiting after the recovery
    And the hub lists "demo-desktop" as waiting after the recovery
    And the hub approves the list of machines it is asked to
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Approve several machines"
    And I press Enter
    And I press Tab until focus is on the textbox "Hub key fingerprint" in the dialog
    And I type the hub key's fingerprint
    And I press Tab until focus is on the button "Approve the chosen machines" in the dialog
    And I press Enter
    Then the form's group "Machines to approve" is described as saying "Choose at least one machine to approve."
    And focus is on the checkbox "demo-laptop" in the dialog
    And the textbox "Hub key fingerprint" in the dialog still holds the hub key's fingerprint
    And the hub was asked nothing

  Scenario: Two machines under one machine ID can't both be chosen
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And the hub lists a second "demo-laptop" under its machine ID with another key, both waiting after the recovery
    And the hub approves the list of machines it is asked to
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Approve several machines"
    And I press Enter
    And I check both "demo-laptop" checkboxes
    And I press Tab until focus is on the textbox "Hub key fingerprint" in the dialog
    And I type the hub key's fingerprint
    And I press Tab until focus is on the button "Approve the chosen machines" in the dialog
    And I press Enter
    Then the group "Machines to approve" in the dialog is described as saying "Choose at most one machine under the machine ID of demo-laptop."
    And focus is on the checkbox "demo-laptop, key" of the second key, which is invalid
    And the hub was asked nothing
    And the page has no accessibility violations

  Scenario: A machine the hub says no longer waits is named, and nothing is approved
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And a machine named "demo-desktop" waits for approval on the hub
    And the hub lists "demo-laptop" as waiting after the recovery
    And the hub lists "demo-desktop" as waiting after the recovery
    And the hub refuses the list because "demo-desktop" no longer waits
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Approve several machines"
    And I press Enter
    And I press Tab until focus is on the checkbox "demo-laptop" in the dialog
    And I press Space
    And I press Tab until focus is on the checkbox "demo-desktop" in the dialog
    And I press Space
    And I press Tab until focus is on the textbox "Hub key fingerprint" in the dialog
    And I type the hub key's fingerprint
    And I press Tab until focus is on the button "Approve the chosen machines" in the dialog
    And I press Enter
    Then the dialog "Approve machines back after the recovery" says "no longer waits"
    And the dialog "Approve machines back after the recovery" says "Clear the box of the machine with the machine ID"
    And focus is on the checkbox "demo-desktop" in the dialog, which is invalid
    And the checkbox "demo-desktop" in the dialog is described as saying "No longer waits"
    And the dialog "Approve machines back after the recovery" has no alert, so the box says it once
    And the table "Waiting for approval" lists "demo-laptop" with the key fingerprint the machine showed

  Scenario: Two machines under one name can't both be chosen
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And a machine named "demo-desktop" waits for approval on the hub
    And the hub lists both as waiting after the recovery under the name "demo-laptop"
    And the hub approves the list of machines it is asked to
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Approve several machines"
    And I press Enter
    And I check both "demo-laptop" checkboxes
    And I press Tab until focus is on the textbox "Hub key fingerprint" in the dialog
    And I type the hub key's fingerprint
    And I press Tab until focus is on the button "Approve the chosen machines" in the dialog
    And I press Enter
    Then the group "Machines to approve" in the dialog is described as saying "Choose at most one machine named demo-laptop."
    And focus is on the later of the two "demo-laptop" checkboxes, which is invalid
    And the hub was asked nothing
    And the page has no accessibility violations

  Scenario: A machine another page approved is marked in its place, and the list isn't sent while it is chosen
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And a machine named "demo-desktop" waits for approval on the hub
    And the hub lists "demo-laptop" as waiting after the recovery
    And the hub lists "demo-desktop" as waiting after the recovery
    And the hub approves the list of machines it is asked to
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Approve several machines"
    And I press Enter
    And I press Tab until focus is on the checkbox "demo-laptop" in the dialog
    And I press Space
    And I press Tab until focus is on the checkbox "demo-desktop" in the dialog
    And I press Space
    And I press Tab until focus is on the textbox "Hub key fingerprint" in the dialog
    And I type the hub key's fingerprint
    And a person approves "demo-desktop" on another page of the hub
    Then the checkbox "demo-desktop" in the dialog is invalid, described as saying "No longer waits"
    And focus stays on the textbox "Hub key fingerprint" in the dialog
    And the table "Waiting for approval" no longer lists "demo-desktop"
    When I press Tab until focus is on the button "Approve the chosen machines" in the dialog
    And I press Enter
    Then focus is on the checkbox "demo-desktop" in the dialog, which is invalid
    And the hub was asked nothing
    And the page has no accessibility violations

  Scenario: A name a registered machine took marks the waiting machine's box
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And a machine named "demo-desktop" waits for approval on the hub
    And the hub lists "demo-laptop" as waiting after the recovery
    And the hub lists "demo-desktop" as waiting after the recovery
    And the hub refuses the list because "demo-nas" holds the name of "demo-desktop"
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Approve several machines"
    And I press Enter
    And I press Tab until focus is on the checkbox "demo-laptop" in the dialog
    And I press Space
    And I press Tab until focus is on the checkbox "demo-desktop" in the dialog
    And I press Space
    And I press Tab until focus is on the textbox "Hub key fingerprint" in the dialog
    And I type the hub key's fingerprint
    And I press Tab until focus is on the button "Approve the chosen machines" in the dialog
    And I press Enter
    Then focus is on the checkbox "demo-desktop" in the dialog, which is invalid
    And the checkbox "demo-desktop" in the dialog is described as saying "demo-nas holds this name"
    And the dialog "Approve machines back after the recovery" has no alert, so the box says it once

  Scenario: While the lists are paused, a machine approved elsewhere is marked on the press, and the hub is asked nothing
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And a machine named "demo-desktop" waits for approval on the hub
    And the hub lists "demo-laptop" as waiting after the recovery
    And the hub lists "demo-desktop" as waiting after the recovery
    And the hub approves the list of machines it is asked to
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Pause live updates"
    And I press Enter
    And a person approves "demo-desktop" on another page of the hub
    Then the button "Pause live updates" is described by "Live updates are paused. One change is waiting."
    When I press Tab until focus is on the button "Approve several machines"
    And I press Enter
    And I press Tab until focus is on the checkbox "demo-laptop" in the dialog
    And I press Space
    And I press Tab until focus is on the checkbox "demo-desktop" in the dialog
    And I press Space
    And I press Tab until focus is on the textbox "Hub key fingerprint" in the dialog
    And I type the hub key's fingerprint
    Then the checkbox "demo-desktop" in the dialog isn't invalid
    When I press Tab until focus is on the button "Approve the chosen machines" in the dialog
    And I press Enter
    Then focus is on the checkbox "demo-desktop" in the dialog, which is invalid
    And the checkbox "demo-desktop" in the dialog is described as saying "No longer waits"
    And the hub was asked nothing
    And the textbox "Hub key fingerprint" in the dialog still holds the hub key's fingerprint

  Scenario: A wrong fingerprint approves nothing, and focus goes to the field
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And a machine named "demo-desktop" waits for approval on the hub
    And the hub lists "demo-laptop" as waiting after the recovery
    And the hub lists "demo-desktop" as waiting after the recovery
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Approve several machines"
    And I press Enter
    And I press Tab until focus is on the checkbox "demo-laptop" in the dialog
    And I press Space
    And I press Tab until focus is on the checkbox "demo-desktop" in the dialog
    And I press Space
    And I press Tab until focus is on the textbox "Hub key fingerprint" in the dialog
    And I type a fingerprint that isn't the hub key's
    And I press Tab until focus is on the button "Approve the chosen machines" in the dialog
    And I press Enter
    Then focus is on the textbox "Hub key fingerprint" in the dialog
    And the dialog "Approve machines back after the recovery" says "That isn't right, so no machine was approved."
    And the table "Waiting for approval" lists "demo-laptop" with the key fingerprint the machine showed
    And the table "Waiting for approval" lists "demo-desktop" with the key fingerprint the machine showed

  Scenario: The step-up left empty approves nothing, and focus goes to the field
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And a machine named "demo-desktop" waits for approval on the hub
    And the hub lists "demo-laptop" as waiting after the recovery
    And the hub lists "demo-desktop" as waiting after the recovery
    And the hub approves the list of machines it is asked to
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Approve several machines"
    And I press Enter
    And I press Tab until focus is on the checkbox "demo-laptop" in the dialog
    And I press Space
    And I press Tab until focus is on the button "Approve the chosen machines" in the dialog
    And I press Enter
    Then focus is on the textbox "Hub key fingerprint" in the dialog
    And the dialog "Approve machines back after the recovery" says "That isn't right, so no machine was approved."
    And the hub was asked nothing

  Scenario: The button keeps its room while one machine is back after the recovery, and focus on it goes to the heading as it hides
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And a machine named "demo-desktop" waits for approval on the hub
    And the hub lists "demo-laptop" as waiting after the recovery
    And the hub lists "demo-desktop" as waiting after the recovery
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Approve several machines"
    And a person approves "demo-laptop" on another page of the hub
    Then focus is on the heading "Waiting for approval"
    And the button "Approve several machines" keeps its room, hidden from a screen reader
    When a person approves "demo-desktop" on another page of the hub
    Then the table "Waiting for approval" no longer lists "demo-desktop"
    And the button "Approve several machines" isn't on the page

  Scenario: Each machine in the list says what pairing changes on it, as it says it
    Given a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub and says what pairing changes on it
    And a machine named "demo-desktop" waits for approval on the hub
    And the hub lists "demo-laptop" as waiting after the recovery
    And the hub lists "demo-desktop" as waiting after the recovery
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Approve several machines"
    And I press Enter
    Then the dialog "Approve machines back after the recovery" has the heading "What pairing changes on demo-laptop" one level under its title
    And the list's review says of "demo-laptop" "Maintenance of photos from this machine is paused until this hub grants it. Once the machine is approved, the hub can grant it for each repository its report names."
    And the list's review says of "demo-laptop" "This machine leaves spare out of its report to this hub."
    And the list's review says of "demo-desktop" "This machine hasn't said what pairing changes on it."
    And the page has no accessibility violations
    When the machine "demo-desktop" says what pairing changes on it
    Then the list's review says of "demo-desktop" "Maintenance of photos from this machine is paused until this hub grants it."
    And the dialog "Approve machines back after the recovery" politely says "What pairing changes on demo-desktop has changed. Read it again before you approve."

  Scenario: What pairing changes on each machine in the list fits a small window with large text
    Given a viewport of 320 by 256 pixels
    And the reader sets the text size to 200 percent
    And a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub and says the most of what pairing changes on it
    And a machine named "demo-desktop" waits for approval on the hub
    And the hub lists "demo-laptop" as waiting after the recovery
    And the hub lists "demo-desktop" as waiting after the recovery
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Approve several machines"
    And I press Enter
    Then the list's review says of "demo-laptop" "and 2 more repositories from this machine is paused until this hub grants it."
    And the page doesn't scroll sideways
    And the dialog "Approve machines back after the recovery" doesn't scroll sideways

  Scenario: The list fits a small window with large text
    Given a viewport of 320 by 256 pixels
    And the reader sets the text size to 200 percent
    And a hub with sign-in off
    And a machine named "demo-laptop" waits for approval on the hub
    And a machine named "demo-desktop" waits for approval on the hub
    And the hub lists "demo-laptop" as waiting after the recovery
    And the hub lists "demo-desktop" as waiting after the recovery
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Approve several machines"
    And I press Enter
    Then the page doesn't scroll sideways
    And the dialog "Approve machines back after the recovery" doesn't scroll sideways
    When I press Tab until focus is on the button "Approve the chosen machines" in the dialog
    Then focus is on the button "Approve the chosen machines", in sight

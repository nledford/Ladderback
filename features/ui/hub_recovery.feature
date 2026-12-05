@ui
Feature: Ending hub recovery mode from the Machines page
  When a restored hub has heard a newer lease than its counters hold, it
  pauses grants and renewals until a person confirms that the old hub is
  stopped or gone. The Machines page explains why and lets the person end
  recovery mode with the hub key's step-up.

  Scenario: A person ends recovery mode by keyboard alone
    Given a hub with sign-in off
    And the hub is in recovery mode
    When I open the address "/settings#machines"
    And I skip to the content
    Then the page says "A machine showed this hub a newer lease than it counts, as after a restore from an older backup. Until you confirm the hub that granted it is stopped or gone, this hub grants and renews no lease, so two copies of the hub can't give one repository to two machines."
    When I press Tab until focus is on the button "End recovery mode"
    And I press Enter
    Then focus is on the button "Cancel"
    And the dialog "End recovery mode?" opens with focus inside it
    When I press Tab until focus is on the textbox "Hub key fingerprint" in the dialog
    And I type the hub key's fingerprint
    And I press Tab until focus is on the button "End recovery mode" in the dialog
    And I press Enter
    Then the dialog "End recovery mode?" is closed
    And the page says "Recovery mode ended. This hub grants leases again."
    And the page has no accessibility violations

  Scenario: On another computer, the page names hub-recover and asks for no confirmation
    Given a hub with sign-in off
    And the hub is in recovery mode on another computer than its data folder records
    When I open the address "/settings#machines"
    Then the page says "This hub's data folder was made on another computer. Until the old hub is known to be stopped or gone, this hub grants and renews no lease, so two copies of the hub can't give one repository to two machines. This page can't end recovery mode here: if the old hub is stopped or gone, stop this hub's daemon and run ladderback hub-recover at this computer's terminal with the seed of your Recovery Kit."
    And the page offers no button "End recovery mode"
    And the page has no accessibility violations

  Scenario: The Machines page says how long the recovery hold still runs, which ending recovery mode doesn't end
    Given a hub with sign-in off
    And the hub is in recovery mode
    And the hub's recovery hold has 608400 seconds left
    When I open the address "/settings#machines"
    And I skip to the content
    Then the page says "This hub was recovered recently, so it grants no lease and maintains nothing of its own for 7 more days and 1 hour, counted while it runs."
    When I press Tab until focus is on the button "End recovery mode"
    And I press Enter
    And I press Tab until focus is on the textbox "Hub key fingerprint" in the dialog
    And I type the hub key's fingerprint
    And I press Tab until focus is on the button "End recovery mode" in the dialog
    And I press Enter
    Then the dialog "End recovery mode?" is closed
    And the page says "Recovery mode ended. This hub grants leases again once its recovery wait has run."
    And the page says "This hub was recovered recently, so it grants no lease and maintains nothing of its own for 7 more days and 1 hour, counted while it runs."
    And the page has no accessibility violations

  Scenario: Ending recovery mode reads the recovery hold again, which may have run since the page was opened
    Given a hub with sign-in off
    And the hub is in recovery mode
    And the hub's recovery hold has 3600 seconds left, and has run once recovery mode ends
    When I open the address "/settings#machines"
    And I skip to the content
    Then the page says "This hub was recovered recently, so it grants no lease and maintains nothing of its own for 1 more hour, counted while it runs."
    When I press Tab until focus is on the button "End recovery mode"
    And I press Enter
    And I press Tab until focus is on the textbox "Hub key fingerprint" in the dialog
    And I type the hub key's fingerprint
    And I press Tab until focus is on the button "End recovery mode" in the dialog
    And I press Enter
    Then the dialog "End recovery mode?" is closed
    And the page says "Recovery mode ended. This hub grants leases again."
    And the page no longer says "This hub was recovered recently"
    And the page has no accessibility violations

  Scenario: The Machines page, left open, reads the recovery hold again and says when it has ended
    Given a hub with sign-in off
    And the page's clock can be moved on
    And the hub's recovery hold has 3600 seconds left, and has run by the page's next read
    When I open the address "/settings#machines"
    Then the page says "This hub was recovered recently, so it grants no lease and maintains nothing of its own for 1 more hour, counted while it runs."
    When the page is left unused for "00:05:00"
    Then the polite region reads "This hub's recovery wait has ended, so it grants leases and maintains its own again."
    And the page no longer says "This hub was recovered recently"
    And the page has no accessibility violations

  Scenario: A hold the hub can't read is said without a way around it
    Given a hub with sign-in off
    And the hub can't read its recovery hold
    When I open the address "/settings#machines"
    Then the page says "This hub can't read how long its recovery wait has run, so it grants no lease and maintains nothing of its own until a person mends its file hub-recovery-hold and restarts the hub. Its log says why."
    And the page offers no button "End recovery mode"
    And the page offers no button or link about the recovery hold
    And the page has no accessibility violations

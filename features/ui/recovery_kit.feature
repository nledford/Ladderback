@ui
Feature: The Recovery Kit on the hub's pages
  The recovery seed is the hub's root key, and the hub shows it as a
  Recovery Kit, a page meant to be printed: the seed in 13 groups of four,
  the recovery key's fingerprint, the hub's address and its key's
  fingerprint as they were when the kit was made, the date, the recovery
  number and three steps. The kit's page asks for the admin password each
  time it opens, holds the seed only while it shows it, and prints as the
  kit and nothing else. Until the person confirms the kit, by typing back
  the group of the seed the hub asks for on a page of its own, with the
  password again, a banner on the hub's pages and Settings say the kit is
  waiting. With sign-in off, or after its seven days, only the hub's
  recovery-kit command, on the hub's own computer, shows it (§16, decisions
  120, "The recovery key", and 121, "The Recovery Kit").

  Scenario: The kit opens by keyboard alone with the admin password, and a screen reader reads its seed a group at a time
    Given a hub with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    When I open the address "/recovery-kit"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Tab until focus is on the button "Open the Recovery Kit"
    And I press Enter
    Then focus is on the heading "Recovery Kit"
    And the kit shows the hub's recovery seed in 13 groups of four, each group named by its number, a name for each character and none for the hyphens
    And the kit shows the recovery key's fingerprint and the hub key's fingerprint in full
    And the kit shows the hub's address, today's date and the recovery number 0
    And the kit lists three numbered steps for recovering the hub
    And the page has no accessibility violations
    And the hub sent the kit with "Cache-Control: no-store"
    And neither the page's title nor its address holds any of the hub's recovery seed

  Scenario: A wrong admin password opens no kit, and is the field's own error
    Given a hub with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    When I open the address "/recovery-kit"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "not-the-password"
    And I press Enter
    Then the field "Admin password" shows the error "That isn't right, so the Recovery Kit wasn't shown. Try again."
    And the page holds none of the hub's recovery seed

  Scenario: With sign-in off, the kit's page says only the hub's command shows it, and asks for nothing
    Given a hub with sign-in off
    When I open the address "/recovery-kit"
    Then the page says "The Recovery Kit is shown in a browser only with sign-in on"
    And the page says "ladderback recovery-kit"
    And the page offers no textbox "Admin password"
    And the page sent the hub no ask for the Recovery Kit
    And the page has no accessibility violations

  Scenario: After seven days the kit's page says only the hub's command shows it, and still offers the confirmation
    Given a hub with sign-in on and the admin password "demo-admin-pass"
    And the hub's recovery seed was made 8 days ago
    And the admin is signed in with "demo-admin-pass"
    When I open the address "/recovery-kit"
    Then the page says "The Recovery Kit is shown in a browser only for 7 days after the hub made its recovery seed"
    And the page offers no textbox "Admin password"
    And the page sent the hub no ask for the Recovery Kit
    When I skip to the content
    And I press Tab until focus is on the link "Confirm the Recovery Kit"
    And I press Enter
    Then focus is on the main heading "Confirm the Recovery Kit"
    And the page asks for one group of the 13 by its number
    When I open the address "/settings#machines"
    Then the page shows a banner saying "The Recovery Kit is waiting to be confirmed. Only ladderback recovery-kit on the hub's own computer shows it now."
    And the link "Confirm the Recovery Kit" in that banner leads to "/recovery-kit/confirm"
    And the section "Recovery Kit" says "Only ladderback recovery-kit on the hub's own computer shows it now; confirm it from the banner at the top of this page."

  Scenario: Printing the kit prints the kit and nothing else
    Given a hub with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    When I open the Recovery Kit with the password "demo-admin-pass"
    And the page is printed
    Then the printout holds the hub's recovery seed and the warning of where a kit can leak
    And the printout holds the QR code of the hub's recovery seed
    And the printout holds no navigation, banner, button or link
    And the page has no accessibility violations

  Scenario: The hub's pages say the kit is waiting, and Settings says how it was last viewed
    Given a hub with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    When I open the address "/settings#machines"
    Then the page shows a banner saying "The Recovery Kit is waiting"
    And the link "Open the Recovery Kit" in that banner leads to "/recovery-kit"
    And the section "Recovery Kit" says "Nobody has viewed the Recovery Kit yet."
    When I open the Recovery Kit with the password "demo-admin-pass"
    And I open the address "/settings#machines"
    Then the section "Recovery Kit" says "The Recovery Kit is waiting"
    And the section "Recovery Kit" says "Last viewed on its page by the admin"
    And the page has no accessibility violations

  Scenario: The confirmation is a page of its own that holds none of the seed, and asks for the password and a group by its number
    Given a hub with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    When I open the Recovery Kit with the password "demo-admin-pass"
    Then the page says "Confirming asks for your password again."
    And focus is on the heading "Recovery Kit"
    When I press Tab until focus is on the link "Confirm the Recovery Kit"
    And I press Enter
    Then focus is on the main heading "Confirm the Recovery Kit"
    And the page holds none of the hub's recovery seed
    And the page asks for one group of the 13 by its number
    And the group's field is described by "Paste works. Capital or small letters are fine, and O, I and L are read as 0, 1 and 1."
    And the page offers the textbox "Admin password" apart from the group's field
    And the page has no accessibility violations

  Scenario: A group that isn't the one asked for doesn't confirm the kit
    Given a hub with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    When I go to the Recovery Kit's confirmation
    And I type a group that isn't the one asked for in the group's field
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Enter
    Then the group's field shows the error "That isn't the group the hub asked for. Check it against your copy of the Recovery Kit and try again."
    And the hub still holds its recovery seed

  Scenario: A wrong admin password confirms nothing, and is the field's own error
    Given a hub with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    When I go to the Recovery Kit's confirmation
    And I type the group asked for in small letters, with O for 0 and L for 1, in the group's field
    And I press Tab until focus is on the textbox "Admin password"
    And I type "not-the-password"
    And I press Enter
    Then the field "Admin password" shows the error "That isn't right, so the Recovery Kit wasn't confirmed. Try again."
    And the hub still holds its recovery seed

  Scenario: When the page's session ends, the kit's seed leaves the page before the dialog asking to sign in again can be closed
    Given a hub with sign-in on and the admin password "demo-admin-pass"
    And the page's clock can be moved on
    And the admin is signed in with "demo-admin-pass"
    When I open the Recovery Kit with the password "demo-admin-pass"
    And the page is left unused for "12:00:01"
    Then the dialog "Sign in again" opens with focus inside it
    When I press Escape
    Then the dialog "Sign in again" is closed
    And no group of the hub's recovery seed is left in the page's document

  Scenario: A page put in the browser's back/forward cache keeps none of the kit's seed
    Given a hub with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    When I open the Recovery Kit with the password "demo-admin-pass"
    And the browser puts the page in its back/forward cache
    Then no group of the hub's recovery seed is left in the page's document

  Scenario: The kit is confirmed with its group typed in small letters with Crockford's aliases, and the hub's pages stop saying it waits
    Given a hub with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    When I go to the Recovery Kit's confirmation
    And I type the group asked for in small letters, with O for 0 and L for 1, in the group's field
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Tab until focus is on the button "Confirm the Recovery Kit"
    And I press Enter
    Then the page says "The Recovery Kit is confirmed"
    And the hub no longer holds its recovery seed
    When I open the address "/recovery-kit"
    Then the page says "The Recovery Kit was confirmed, so this hub no longer holds its recovery seed and can't show it."
    And the page offers no textbox "Admin password"
    When I open the address "/settings#machines"
    Then the section "Recovery Kit" says "The Recovery Kit is confirmed, so this hub no longer holds its recovery seed."
    And the page shows no banner saying "The Recovery Kit is waiting"

  Scenario: Viewing the kit tells the hub's rules, and its seed reaches nothing but the kit's page
    Given a webhook listening on loopback that the rule "kit" sends "hub.recovery_kit_viewed" to
    And a hub with sign-in on and the admin password "demo-admin-pass" whose config sends its notifications by that rule
    And the admin is signed in with "demo-admin-pass"
    When I open the Recovery Kit with the password "demo-admin-pass"
    Then the webhook is told "hub.recovery_kit_viewed" once, naming the way "page"
    And the hub's recovery seed is in none of the hub's log, the webhook's requests, the page's address, title or storage, or any answer the hub sent the page but the kit's

  Scenario: The kit downloads by keyboard as one file that prints as the kit, once the hub has recorded the Download
    Given a webhook listening on loopback that the rule "kit" sends "hub.recovery_kit_viewed" to
    And a hub with sign-in on and the admin password "demo-admin-pass" whose config sends its notifications by that rule
    And the admin is signed in with "demo-admin-pass"
    When I open the Recovery Kit with the password "demo-admin-pass"
    Then focus is on the heading "Recovery Kit"
    When I press Tab until focus is on the button "Download the Recovery Kit"
    And I press Enter twice while the hub records the Download
    Then the page asked the hub for the Download once
    And the browser saves the kit as "ladderback-recovery-kit-" with today's date and ".html"
    And the file holds the hub's recovery seed in 13 groups and as a QR code, with no script and no external reference
    And neither the file's title nor any name in it holds any of the hub's recovery seed
    And the page kept no object URL of the file and no link to it
    And the webhook is told "hub.recovery_kit_viewed" naming the way "download"
    And the hub's recovery seed is in none of the hub's log, the webhook's requests, the page's address, title or storage, or any answer the hub sent the page but the kit's
    And the page's console holds none of the hub's recovery seed

  Scenario: The kit's QR code has a name that holds none of the seed
    Given a hub with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    When I open the Recovery Kit with the password "demo-admin-pass"
    Then the kit shows the image "QR code of the recovery seed above, for a phone's camera", whose name holds none of the hub's recovery seed
    And the page has no accessibility violations

  Scenario: A Download the hub doesn't record makes no file, and asks for the password again
    Given a hub with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    When I open the Recovery Kit with the password "demo-admin-pass"
    And the hub refuses the kit's Download as past the 10 minutes its password covers
    Then focus is on the heading "Recovery Kit"
    When I press Tab until focus is on the button "Download the Recovery Kit"
    And I press Enter
    Then the page says "The Recovery Kit wasn't downloaded. Open it again with your password to download it."
    And focus is on the heading "Recovery Kit"
    And the browser saved no file
    And the page kept no object URL of the file and no link to it
    And the page asks for the admin password again
    And no group of the hub's recovery seed is left in the page's document

  Scenario Outline: A Download the hub refuses as <refusal> makes no file and keeps focus on the page
    Given a hub with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    When I open the Recovery Kit with the password "demo-admin-pass"
    And the hub refuses the kit's Download with "<code>" and the status <status>
    Then focus is on the heading "Recovery Kit"
    When I press Tab until focus is on the button "Download the Recovery Kit"
    And I press Enter
    Then focus is on the heading "Recovery Kit"
    And the browser saved no file
    And no group of the hub's recovery seed is left in the page's document

    Examples:
      | refusal                   | code                   | status |
      | shown only by the command | kit-command-only       | 403    |
      | confirmed                 | recovery-kit-confirmed | 410    |

  Scenario Outline: The kit's pages are in the page's language
    Given a hub with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    When I open the address "/recovery-kit?locale=<locale>"
    And I skip to the content
    And I press Tab
    And I type "demo-admin-pass"
    And I press Enter
    Then the kit shows the hub's recovery seed
    And every visible text but the characters of the seed and the fingerprints is transformed
    And the page title is transformed
    When I open the address "/recovery-kit/confirm?locale=<locale>"
    Then every visible text is transformed

    Examples:
      | locale |
      | en-XA  |
      | ar-XB  |

@ui
Feature: Making a pairing token on the hub's page
  On a hub, Settings has a Machines tab where a person makes a pairing token
  for another machine, confirmed by a step-up each time. The dialog shows the
  token once, with the hub key's fingerprint in full, the certificate it
  trusts when its address shows one, and when it lapses, counted down on the
  page's own clock. A plain http address shows no certificate, so the form
  offers no choice of one for it and the dialog names none. Closing the
  dialog, by Close or Escape, keeps the token until it lapses, and the dialog
  says so beside Close while the token still works; Cancel this token ends
  it at once (§16, decisions 121 and 193). `unused_pairing_tokens.feature`
  lists and revokes kept tokens.
  With sign-in off, the tab warns that a hub reached through a reverse proxy
  must turn sign-in on, since the proxy makes a request from anywhere look
  as if it came from the hub's own computer (§16, decision 120, "Who may make
  a token, approve or re-key").

  Scenario: A token is made by keyboard alone and shown once, with the hub key's fingerprint in full
    Given a hub with sign-in off
    And the page may use the clipboard
    When I open the address "/settings#machines"
    And I skip to the content
    And I set the address machines will use to "https://hub.example:9443"
    And I press Tab until focus is on the textbox "Hub key fingerprint"
    And I type the hub key's fingerprint
    And I press Tab until focus is on the button "Make a pairing token"
    And I press Enter
    Then focus is on the button "Copy the token"
    And the dialog "Copy the pairing token" shows the hub key's fingerprint in full
    And the dialog "Copy the pairing token" says "in 15 minutes"
    And the dialog "Copy the pairing token" says "a certificate authority's certificate"
    And the dialog "Copy the pairing token" says "Closing this dialog keeps the token until it lapses"
    And the page has no accessibility violations
    When I press Enter
    Then the clipboard holds the pairing token the dialog showed
    When I press Shift+Tab until focus is on the textbox "The pairing token"
    Then the textbox "The pairing token" holds the pairing token the dialog showed

  Scenario: With sign-in off, the step-up asks for the hub key's fingerprint the hub's terminal printed, and takes it pasted
    Given a hub with sign-in off whose terminal printed its key's fingerprint
    And the page may use the clipboard
    When I open the address "/settings#machines"
    Then the textbox "Hub key fingerprint" is described by the fingerprint the hub's terminal printed
    And the page doesn't show "Hub key ID"
    When I skip to the content
    And I press Tab until focus is on the button "Copy the fingerprint"
    And I press Enter
    And I press Tab until focus is on the textbox "Hub key fingerprint"
    And I paste what the page copied
    And I press Tab until focus is on the button "Make a pairing token"
    And I press Enter
    Then the dialog "Copy the pairing token" shows the hub key's fingerprint in full

  Scenario: With sign-in on, the admin password confirms a token
    Given a hub with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Tab until focus is on the button "Make a pairing token"
    And I press Enter
    Then the dialog "Copy the pairing token" shows the hub key's fingerprint in full
    And the page shows no warning alert containing "reverse proxy"

  Scenario: With sign-in off, the Machines tab warns that a hub reached through a reverse proxy must turn sign-in on
    Given a hub with sign-in off
    When I open the address "/settings#machines"
    Then the page shows a warning alert containing "reached through a reverse proxy must turn sign-in on"
    And the link "A hub behind a reverse proxy, in the guide on GitHub (goes to another site)" leads to the section "A hub behind a reverse proxy" of "docs/guide/remote-access.md" in this release
    And the page has no accessibility violations

  Scenario: The announcer says the unused token was canceled, and the Machines tab has no live region of its own
    Given a hub with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    And the hub holds its answer to the page's first cancel of a pairing token
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Tab until focus is on the button "Make a pairing token"
    And I press Enter
    Then the dialog "Copy the pairing token" shows the hub key's fingerprint in full
    When I press Tab until focus is on the button "Cancel this token"
    And I press Enter
    And I press Escape
    And the hub answers the cancel it held
    Then the polite region reads "The unused pairing token was canceled."
    And the page has no live region but the announcer's

  Scenario: With sign-in off, the Machines tab has no live region but the announcer's as it loads
    Given a hub with sign-in off
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Copy the fingerprint"
    Then the page has no live region but the announcer's
    And the page has no accessibility violations

  Scenario: Copy the fingerprint is answered through the announcer, and the Machines tab has no live region of its own
    Given a hub with sign-in off
    And the page may use the clipboard
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Copy the fingerprint"
    And I press Enter
    Then the polite region reads "Copied."
    And the page has no live region but the announcer's

  Scenario: A browser that won't copy the ID is told to copy it by hand, through the announcer
    Given a hub with sign-in off
    And the browser refuses the page the clipboard
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Copy the fingerprint"
    And I press Enter
    Then the polite region reads "The browser would not let the page copy it. Select the fingerprint and copy it yourself."
    And the page has no live region but the announcer's

  Scenario: With sign-in off, a wrong fingerprint is the field's own error, which focus reads once
    Given a hub with sign-in off
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the textbox "Hub key fingerprint"
    And I type "not-the-fingerprint"
    And I press Tab until focus is on the button "Make a pairing token"
    And I press Enter
    Then focus is on the textbox "Hub key fingerprint"
    And the field "Hub key fingerprint" shows the error "That isn't right, so no token was made. Try again."
    And the field "Hub key fingerprint" is marked invalid
    And the page has no live region but the announcer's
    And the assertive region stays empty
    And the page has no accessibility violations

  Scenario: With sign-in on, a wrong admin password is the field's own error, which focus reads once
    Given a hub with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "not-the-password"
    And I press Tab until focus is on the button "Make a pairing token"
    And I press Enter
    Then focus is on the textbox "Admin password"
    And the field "Admin password" shows the error "That isn't right, so no token was made. Try again."
    And the field "Admin password" is marked invalid
    And the page has no live region but the announcer's
    And the assertive region stays empty
    And the page has no accessibility violations

  Scenario: A cancel the hub fails once the dialog is closed is said to leave the token working, which stays listed
    Given a hub with sign-in off
    And the hub holds the page's first cancel of a pairing token, then fails it
    When I make a pairing token on the Machines tab
    And I press Tab until focus is on the button "Cancel this token"
    And I press Enter
    And I press Escape
    Then the dialog "Copy the pairing token" is closed
    When the hub answers the cancel it held
    Then the page says "The hub couldn't cancel the unused pairing token, so it still works until it lapses."
    And the table "Unused pairing tokens" lists the token the dialog showed
    And nothing on the page holds the pairing token the dialog showed

  Scenario: Cancel this token ends it in the dialog, and focus goes to Make a new token
    Given a hub with sign-in off
    When I make a pairing token on the Machines tab
    And I press Tab until focus is on the button "Cancel this token"
    And I press Enter
    Then focus is on the button "Make a new token"
    And the dialog "Copy the pairing token" says "The token is canceled"
    And the dialog "Copy the pairing token" doesn't hold the pairing token it showed
    And the hub has canceled the token the dialog showed
    When I press Enter
    Then the dialog "Copy the pairing token" is closed
    And focus is on the button "Make a pairing token"

  Scenario: Once Cancel this token ends the token, the dialog no longer says that closing keeps it
    Given a hub with sign-in off
    When I make a pairing token on the Machines tab
    Then the dialog "Copy the pairing token" says "Closing this dialog keeps the token until it lapses"
    When I press Tab until focus is on the button "Cancel this token"
    And I press Enter
    Then the dialog "Copy the pairing token" says "The token is canceled"
    And the dialog "Copy the pairing token" doesn't say "Closing this dialog"

  Scenario: Escape while Cancel this token is on its way sends no second cancel, and the page says the first one's answer
    Given a hub with sign-in off
    And the hub holds its answer to the page's first cancel of a pairing token
    When I make a pairing token on the Machines tab
    And I press Tab until focus is on the button "Cancel this token"
    And I press Enter
    And I press Escape
    Then the dialog "Copy the pairing token" is closed
    When the hub answers the cancel it held
    Then the page says "The unused pairing token was canceled."
    And the page sent the hub one cancel of the token the dialog showed, which it agreed to
    And nothing on the page holds the pairing token the dialog showed

  Scenario: A cancel answered after a later token's is said of an earlier token
    Given a hub with sign-in off
    And the hub holds the page's first cancel of a pairing token, then fails it
    When I make a pairing token on the Machines tab
    And I press Tab until focus is on the button "Cancel this token"
    And I press Enter
    And I press Escape
    And I make another pairing token
    And I press Tab until focus is on the button "Cancel this token"
    And I press Enter
    Then focus is on the button "Make a new token"
    When I press Escape
    And the hub answers the cancel it held
    Then the page says "The hub couldn't cancel an earlier unused pairing token, so it still works until it lapses."
    And the polite region comes to contain "The hub couldn't cancel an earlier unused pairing token, so it still works until it lapses."

  Scenario: A cancel answered once Settings is left is said on no other page
    Given a hub with sign-in off
    And the hub holds the page's first cancel of a pairing token, then fails it
    When I make a pairing token on the Machines tab
    And I press Tab until focus is on the button "Cancel this token"
    And I press Enter
    And I press Escape
    And I leave Settings by the link "Repositories"
    And the hub answers the cancel it held
    Then the polite region never says "still works until it lapses"

  Scenario: A token the hub makes once Settings is left is canceled, unseen
    Given a hub with sign-in off
    And the hub holds its answer to the page's first making of a pairing token
    When I ask for a pairing token on the Machines tab
    And I leave Settings by the link "Repositories"
    And the hub answers the making it held
    Then the hub has canceled the token it made

  Scenario: What the dialog said of one token's copy isn't said of the next
    Given a hub with sign-in off
    And the page may use the clipboard
    When I make a pairing token on the Machines tab
    And I press Enter
    Then the dialog "Copy the pairing token" politely says "Copied."
    When I press Escape
    And I make another pairing token
    Then the dialog "Copy the pairing token" doesn't say "Copied."

  Scenario: A token that lapses while the dialog is open is replaced by a status, and focus goes to Make a new token
    Given a hub with sign-in off
    And the page's clock can be moved on
    When I make a pairing token on the Machines tab
    And the page is left unused for "00:15:01"
    Then focus is on the button "Make a new token"
    And the dialog "Copy the pairing token" says "Lapsed at"
    And the dialog "Copy the pairing token" doesn't hold the pairing token it showed
    And the dialog "Copy the pairing token" doesn't say "Closing this dialog"

  Scenario: A token that lapses while its field has focus hands focus to Make a new token
    Given a hub with sign-in off
    And the page's clock can be moved on
    When I make a pairing token on the Machines tab
    And I press Shift+Tab until focus is on the textbox "The pairing token"
    And the page is left unused for "00:15:01"
    Then focus is on the button "Make a new token"

  Scenario: A browser whose clock is a day ahead still counts the token's life from the hub's answer
    Given a hub with sign-in off
    And the browser's clock is a day ahead
    When I make a pairing token on the Machines tab
    Then the dialog "Copy the pairing token" says "in 15 minutes"
    And focus is on the button "Copy the token"

  Scenario: An address another machine can't use is warned of in its field's description, and the warning goes once it is one
    Given a hub with sign-in off
    When I open the address "/settings#machines"
    Then the textbox "Address machines will use" warns "This address is loopback"
    When I set the address machines will use to "http://hub.example:8080"
    Then the textbox "Address machines will use" warns "This address is plain"
    When I set the address machines will use to "https://127.1:9443"
    Then the textbox "Address machines will use" warns "This address is loopback"
    When I set the address machines will use to "https://hub.example:9443"
    Then the textbox "Address machines will use" warns of nothing

  Scenario: A printout of the dialog holds none of the token
    Given a hub with sign-in off
    When I make a pairing token on the Machines tab
    And the page is printed
    Then the dialog "Copy the pairing token" shows no pairing token

  Scenario: A daemon that isn't a hub has no Machines tab
    Given a daemon with sign-in off
    When I open the address "/settings"
    Then Settings has no tab "Machines"

  Scenario: A hub whose key doesn't come still shows its pages, and Settings without the Machines tab
    Given a hub with sign-in off
    And the hub doesn't answer the page's read of its key
    When I open the address "/settings"
    Then Settings has no tab "Machines"

  Scenario: Signed in, the page reads the hub's key once, so a later refusal can't take the Machines tab away
    Given a hub with sign-in on and the admin password "demo-admin-pass"
    And the admin is signed in with "demo-admin-pass"
    And the hub refuses each read of its key after the first
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the textbox "Admin password"
    And I type "demo-admin-pass"
    And I press Tab until focus is on the button "Make a pairing token"
    And I press Enter
    Then the dialog "Copy the pairing token" shows the hub key's fingerprint in full

  Scenario: The person chooses the hub's own certificate, and the dialog says the token pins it
    Given a hub with sign-in off
    When I open the address "/settings#machines"
    And I skip to the content
    And I set the address machines will use to the hub's https address
    And I press Tab until focus is on the radio "A certificate authority's certificate"
    And I press the up arrow until focus is on the radio "The hub's own certificate"
    And I press Tab until focus is on the textbox "Hub key fingerprint"
    And I type the hub key's fingerprint
    And I press Tab until focus is on the button "Make a pairing token"
    And I press Enter
    Then the dialog "Copy the pairing token" says "pinned to the hub's own certificate"
    And the page has no accessibility violations

  Scenario: A plain http address is offered no certificate, and the dialog names none
    Given a hub with sign-in off
    When I open the address "/settings#machines"
    Then the textbox "Address machines will use" warns "This address is loopback"
    And the page offers no radio group "Certificate the token trusts"
    When I make a pairing token on the Machines tab
    Then the dialog "Copy the pairing token" shows the hub key's fingerprint in full
    And the dialog "Copy the pairing token" doesn't say "Certificate"
    And the dialog "Copy the pairing token" doesn't say "certificate"
    And the page has no accessibility violations

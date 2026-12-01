@ui
Feature: Adding a machine from the hub's page
  "Add a machine" is where pairing starts on a hub: the first action of
  Settings' Machines tab, and a link on the Dashboard while no machine is
  approved (§16, decision 193, answer 4). It leads to the form that makes a
  pairing token, whose step-up and dialog are those of
  `features/ui/pairing_dialog.feature`. The form guesses the address
  machines will use from the page's own. On an https page another machine
  can use, it names that address and the certificate the token will trust,
  with Change to edit them, and asks for neither. The hub's own certificate
  is guessed only at the hub's own address, a name its certificate carries
  at the port it listens on; through a proxy's name or port, it is a
  certificate authority's, which the proxy's address shows (§16, decision
  195). A loopback or plain http page is one another machine can't use, so
  there the form asks for the address at once, with its warning (§16,
  decision 121, "The hub's dialog").

  Scenario: A hub with no approved machine offers Add a machine on its Dashboard, which leads to the Machines tab
    Given a hub with sign-in off
    When I open the web UI
    And I skip to the content
    And I press Tab until focus is on the link "Add a machine"
    And I press Enter
    Then the tab "Machines" is selected and the one Tab stop of its list

  Scenario: Add a machine is the first action of the Machines tab
    Given a hub with sign-in off
    When I open the address "/settings#machines"
    Then the first button of the tab panel "Machines" is "Add a machine"

  Scenario: At the hub's own address, Add a machine names it with the hub's own certificate, and asks for neither
    Given a hub with sign-in off that allows the host "hub.example"
    And the browser reaches the hub at its own port under the name "hub.example"
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Add a machine"
    And I press Enter
    Then focus is on the button "Change the address and certificate"
    And the page offers no textbox "Address machines will use"
    And the page offers no radio group "Certificate the token trusts"
    And the page has no accessibility violations
    When I press Enter
    Then focus is on the textbox "Address machines will use"
    And the textbox "Address machines will use" warns of nothing
    And the radio "The hub's own certificate" of the group "Certificate the token trusts" is checked

  Scenario: Through a proxy's name, Add a machine names the proxy's address with a certificate authority's certificate
    Given a hub with sign-in off that allows the host "ladder.example"
    And the browser reaches the hub at "https://ladder.example"
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Add a machine"
    And I press Enter
    Then focus is on the button "Change the address and certificate" described by "The token names this page's address, https://ladder.example, and trusts a certificate authority's certificate for it."
    And the page offers no textbox "Address machines will use"
    When I press Enter
    Then focus is on the textbox "Address machines will use"
    And the textbox "Address machines will use" still holds "https://ladder.example"
    And the textbox "Address machines will use" warns of nothing
    And the radio "A certificate authority's certificate" of the group "Certificate the token trusts" is checked

  Scenario Outline: On a <kind> page, Add a machine asks for the machines' address at once
    Given a hub with sign-in off that allows the host "hub.example"
    And the browser reaches the hub at "<page>"
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "Add a machine"
    And I press Enter
    Then focus is on the textbox "Address machines will use"
    And the textbox "Address machines will use" warns "<warning>"
    And the page offers no button "Change the address and certificate"

    Examples:
      | kind     | page                    | warning                  |
      | loopback | https://localhost:9443  | This address is loopback |
      | plain    | http://hub.example:9898 | This address is plain    |

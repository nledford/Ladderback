Feature: Pairing a machine from its own page
  A machine that isn't a hub pairs from its own web page as it does from
  its terminal: the person pastes a pairing token in Settings, the page
  shows the hub the token names, its address and the fingerprint of its
  key, before anything is sent to the hub, and the machine pairs only once
  the person confirmed them. Pairing is a high-impact action: with sign-in
  off, confirming the review sends the hub key fingerprint it showed, and
  only on loopback; with sign-in on, the admin password (§16, decisions
  121 and 193). The page pairs through the same use case as
  `ladderback pair`, and says each failure in the same words.

  Scenario: A pasted token shows its hub before anything is sent
    Given a hub with a pairing token
    When the person pastes the token on the machine's page
    Then the page shows the hub's address and the fingerprint of its key
    And the machine's page sent nothing to the hub

  Scenario: A pasted token's review says what pairing changes on this machine
    Given a hub with a pairing token
    And the machine's config asks to maintain "photos" itself and leaves "spare" out
    When the person pastes the token on the machine's page
    Then the page says the machine maintains "photos" only while the hub grants it, "spare" is left out, and the hub's commands are taken
    And the machine's page sent nothing to the hub

  Scenario: The page offers the configured default and writes the person's answer to the pin
    Given a hub with a pairing token
    When the person pastes the token on the machine's page
    Then the page offers consent to the hub's commands by default
    When the person pastes the token on the machine's page and answers "no" to whether the hub may run commands
    Then the machine's hub-pin holds no consent to its hub's commands

  Scenario: A config that refuses hub commands offers no consent, and the person can still allow it
    Given a hub with a pairing token
    And the machine's config offers no consent to hub commands by default
    When the person pastes the token on the machine's page
    Then the page offers no consent to the hub's commands by default
    When the person pastes the token on the machine's page and answers "yes" to whether the hub may run commands
    Then the machine's hub-pin holds consent to its hub's commands

  Scenario: An unreadable configuration offers no consent, and the person's answer still holds
    Given a hub with a pairing token
    And the machine's config can't be read
    When the person pastes the token on the machine's page
    Then the page offers no consent to the hub's commands by default
    When the person pastes the token on the machine's page and answers "yes" to whether the hub may run commands
    Then the machine's hub-pin holds consent to its hub's commands

  Scenario: Pairing again with a token from the same hub updates the consent
    Given a hub with a pairing token
    When the person pastes the token on the machine's page and answers "yes" to whether the hub may run commands
    Then the machine's hub-pin holds consent to its hub's commands
    When the person pastes another token from the same hub on the machine's page and answers "no" to whether the hub may run commands
    Then the machine's hub-pin holds no consent to its hub's commands

  Scenario: Confirming the hub pairs the machine, which waits for approval
    Given a hub with a pairing token
    When the person pastes the token on the machine's page and confirms the hub's key fingerprint
    Then the page says the machine waits for approval, with the machine's key fingerprint
    And the hub lists the machine of the page as waiting for approval

  Scenario: A confirmation that isn't the hub's key fingerprint pairs nothing
    Given a hub with a pairing token
    When the person pastes the token on the machine's page and confirms another fingerprint
    Then the page refuses because the step-up failed
    And the machine's page sent nothing to the hub

  Scenario: Beyond loopback with sign-in off, nothing pairs
    Given a hub with a pairing token
    When the person pastes the token on the machine's page from another computer and confirms the hub's key fingerprint
    Then the page refuses because pairing from beyond loopback needs sign-in
    And the machine's page sent nothing to the hub

  Scenario: A machine paired with another hub is told of both hubs
    Given a hub with a pairing token
    And the machine of the page paired with the hub
    When the person pastes another hub's token on the machine's page
    Then the page refuses the token, naming the key of the hub it is paired with and the key of the token's hub

  @e2e
  Scenario: A machine's daemon reads a token and pairs through its page's routes
    Given the hub is serving on loopback
    And the hub's page made a pairing token for the address the hub serves on
    And the machine's daemon starts
    When the machine's page reads the token
    Then the machine's page shows the hub's address and the hub's key
    When the machine's page pairs with the token, confirming the hub's key
    Then the machine's page says it waits for approval, with the key the hub holds for it
    And the hub's log holds nothing of the token
    And the machine's log holds nothing of the token

  @e2e
  Scenario: A hub's daemon pairs with no hub from its page
    Given the hub is serving on loopback
    And the hub's page made a pairing token for the address the hub serves on
    When the hub's page asks to read the token as a machine's page does
    Then the hub answers 404 "route-unknown"

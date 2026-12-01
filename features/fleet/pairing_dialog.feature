Feature: Making a pairing token on the hub's page
  A pairing token authorizes a machine, so making one on the hub's web page
  is a high-impact action: it needs a fresh step-up every time, and beyond
  loopback it needs sign-in to be on. Closing the dialog keeps the token
  until it lapses, and the page lists the unused tokens, each with Revoke.
  Listing changes nothing and revoking only takes authority away: neither
  needs a step-up, and like removing a machine, revoking needs sign-in to
  be on beyond loopback. A machine that starts waiting is told to the page
  with the token it paired with, so a token's dialog shows only its own
  machine (§16, decisions 120, 121, 154 and 193).

  Scenario: A token can't be made without a recent confirmation
    Given a hub with sign-in on
    When the person asks for a new pairing token and confirms with a wrong password
    Then the hub refuses it as a step-up that failed
    And the hub lists no unused token

  Scenario: A token is made with the admin password entered again
    Given a hub with sign-in on
    When the person asks for a new pairing token and confirms with the admin password
    Then the hub shows a token for its own key and the address asked for
    And the hub lists 1 unused token

  Scenario: A token pins the hub's own certificate when the person chooses it
    Given a hub with sign-in on
    When the person asks for a new pairing token for the hub's own certificate and confirms with the admin password
    Then the token pins the certificate of the hub's built-in TLS

  Scenario: A remote page can't pair when sign-in is off
    Given a hub with sign-in off
    When the person asks for a new pairing token from another computer, confirming with the hub key's fingerprint
    Then the hub refuses it and says to set an admin password
    And the hub lists no unused token

  Scenario: A step-up without a password asks for the hub key's fingerprint, the one every screen shows
    Given a hub with sign-in off
    When the person asks for a new pairing token on this machine and types a fingerprint that doesn't match
    Then the hub refuses it as a step-up that failed
    When the person asks for a new pairing token on this machine and types the key ID it asked for before
    Then the hub refuses it as a step-up that failed
    When the person asks for a new pairing token on this machine and types the hub key's fingerprint
    Then the hub shows a token for its own key and the address asked for

  Scenario: The page lists the unused tokens, and neither a used nor a lapsed one
    Given a hub with sign-in off
    And the person has made a pairing token on this machine, which a machine used
    And the person has made a pairing token on this machine, which lapsed
    And the person has made a pairing token on this machine
    When the person lists the unused pairing tokens on the hub's page
    Then the page lists only the last token, with when it was made and when it lapses

  Scenario: A token revoked from the page's list is refused to a machine that uses it afterward
    Given a hub with sign-in off
    And the person has made a pairing token on this machine
    When the person revokes the listed token on the hub's page
    And an agent pairs with the token
    Then the pairing is refused as revoked
    And the hub's page lists no unused pairing token

  Scenario: A remote page can't revoke a token while sign-in is off, and the token still pairs a machine
    Given a hub with sign-in off
    And the person has made a pairing token on this machine
    When the person revokes the token from another computer
    Then the hub refuses the revoke and says to set an admin password
    When an agent pairs with the token
    Then the hub lists the agent under its hostname as waiting for approval

  Scenario: The life a token is shown with is counted from when the hub has kept it
    Given a hub with sign-in off
    And the hub's registry takes 2 seconds to keep a token
    When the person asks for a new pairing token on this machine and types the hub key's fingerprint
    Then the token is shown with 898 seconds of its life left

  Scenario: The hub tells its page which token each machine that starts waiting paired with, so a token's dialog follows only its own
    Given a hub with sign-in off
    And the person has made a pairing token on this machine
    When an agent pairs with the token
    And a second agent pairs with a token of its own
    Then the hub's browsers heard the agent start waiting, paired with the token the page made
    And the hub's browsers heard the second agent start waiting, paired with another token

Feature: Approving a machine in the sitting that made its token
  With sign-in on, the admin password entered to make a pairing token on
  the hub's page also approves the machine that pairs with that token: in
  the same session, before the token lapses, and once. The person still
  compares the machine's fingerprint and presses Approve; only the second
  password goes. Any other approval asks for the step-up as before: from
  another session, of a machine that paired with another token, a second
  time, after the token lapsed or once the session ended. With sign-in off
  on the hub's own computer, every approval asks for the hub key's
  fingerprint, as before (§16, decision 193, answer 1, amending decision
  120).

  Scenario: The password that made a token approves the machine that paired with it, without a second one
    Given a hub with sign-in on
    And the person signed in and made a pairing token with the admin password
    And an agent paired with that token under the hostname "laptop"
    When the person approves "laptop" in that session without a step-up
    Then the hub lists "laptop" as approved

  Scenario: Another session still needs the step-up
    Given a hub with sign-in on
    And the person signed in and made a pairing token with the admin password
    And an agent paired with that token under the hostname "laptop"
    And the person signed in again elsewhere
    When the person approves "laptop" in the new session without a step-up
    Then the hub refuses the approval as a step-up that failed
    And the hub lists "laptop" as waiting for approval

  Scenario: A machine that paired with another token still needs the step-up
    Given a hub with sign-in on
    And the person signed in and made a pairing token with the admin password
    And an agent paired with another token under the hostname "desktop"
    When the person approves "desktop" in that session without a step-up
    Then the hub refuses the approval as a step-up that failed
    And the hub lists "desktop" as waiting for approval

  Scenario: The sitting approves only the key that paired with its token
    Given a hub with sign-in on
    And the person signed in and made a pairing token with the admin password
    And an agent paired with that token under the hostname "laptop"
    When the person approves "laptop" in that session with another key, without a step-up
    Then the hub refuses the approval as a step-up that failed
    And the hub lists "laptop" as waiting for approval

  Scenario: The sitting approves once
    Given a hub with sign-in on
    And the person signed in and made a pairing token with the admin password
    And an agent paired with that token under the hostname "laptop"
    And the person approved "laptop" in that session without a step-up
    When the person approves "laptop" in that session without a step-up
    Then the hub refuses the approval as a step-up that failed

  Scenario: Once the token lapses, the approval needs the step-up
    Given a hub with sign-in on
    And the person signed in and made a pairing token with the admin password
    And an agent paired with that token under the hostname "laptop"
    And the token's life has passed
    When the person approves "laptop" in that session without a step-up
    Then the hub refuses the approval as a step-up that failed
    And the hub lists "laptop" as waiting for approval

  Scenario: Once the session ends, the approval needs the step-up
    Given a hub with sign-in on
    And the person signed in and made a pairing token with the admin password
    And an agent paired with that token under the hostname "laptop"
    And the person signed out of that session
    When the person approves "laptop" in that session without a step-up
    Then the hub refuses the approval as a step-up that failed
    And the hub lists "laptop" as waiting for approval

  Scenario: The step-up still approves after the sitting is gone
    Given a hub with sign-in on
    And the person signed in and made a pairing token with the admin password
    And an agent paired with that token under the hostname "laptop"
    And the token's life has passed
    When the person approves "laptop" in that session, confirming with the admin password
    Then the hub lists "laptop" as approved

  Scenario: With sign-in off, nothing typed approves nothing, even on this machine
    Given a hub with sign-in off
    And the person has made a pairing token on this machine
    And an agent paired with that token under the hostname "laptop"
    When the person approves "laptop" on this machine without a step-up
    Then the hub refuses the approval as a step-up that failed
    And the hub lists "laptop" as waiting for approval

Feature: The hub's Recovery Kit
  The recovery seed is the hub's root key: it can sign the hub over to a
  new key, and every machine follows it. The hub shows it as a Recovery
  Kit, the one secret a person keeps somewhere other than the hub. The
  kit's page needs sign-in to be on, on loopback too, and a fresh step-up;
  with built-in TLS, a session that negotiated the hybrid key exchange;
  and a seed made less than 7 days ago. Otherwise only the hub's
  recovery-kit command, on the hub's own machine, shows it (§16,
  decisions 120, "The recovery key", and 121, "The Recovery Kit").

  Scenario: The hub shows the recovery seed as a kit
    Given a hub with sign-in on that has just made its recovery seed
    When the person opens the recovery kit after confirming with their password
    Then the kit shows the seed in 13 groups of four
    And the kit shows the recovery key's fingerprint and the hub key's fingerprint
    And the kit shows when the seed was made and the recovery number 0

  Scenario: The kit isn't opened without the admin password
    Given a hub with sign-in on that has just made its recovery seed
    When the person opens the recovery kit after confirming with a wrong password
    Then the hub refuses the kit as a step-up that failed

  Scenario: The kit isn't offered on a hub with sign-in off
    Given a hub with sign-in off and an unconfirmed recovery seed
    When a request that looks like loopback asks for the recovery kit with the hub key's fingerprint as the step-up
    Then the hub refuses the kit as available by the hub's own command only

  Scenario: The kit isn't sent on a session without the hybrid key exchange
    Given a hub with sign-in on that has just made its recovery seed
    When a signed-in browser that offers only X25519 asks for the recovery kit with the admin password
    Then the hub refuses the kit as available by the hub's own command only

  Scenario: The kit can be viewed in the browser until its seventh day ends
    Given a hub with sign-in on whose recovery seed has been unconfirmed for 6 days and 23 hours
    When the person opens the recovery kit after confirming with their password
    Then the kit shows the seed in 13 groups of four

  Scenario: The kit can't be viewed in the browser after seven days
    Given a hub with sign-in on whose recovery seed has been unconfirmed for 7 days
    When the person opens the recovery kit after confirming with their password
    Then the hub refuses the kit as available by the hub's own command only

  Scenario: A hub whose kit was confirmed has no seed to show
    Given a hub with sign-in on whose recovery kit was confirmed
    When the person opens the recovery kit after confirming with their password
    Then the hub says it no longer holds the seed and can't show it

  Scenario: Every view of the kit raises an event
    Given a hub with sign-in on that has just made its recovery seed
    And the hub has a rule that sends "hub.recovery_kit_viewed" to the webhook channel "ops"
    When the person opens the kit's page, downloads it and runs the hub's recovery-kit command
    And the hub watches its machines
    Then the hub raises hub.recovery_kit_viewed three times naming each way and holding no seed
    And Settings shows the command's view as the kit's last

  Scenario: A kit that wasn't shown raises no event
    Given a hub with sign-in on that has just made its recovery seed
    And the hub has a rule that sends "hub.recovery_kit_viewed" to the webhook channel "ops"
    When the person opens the recovery kit after confirming with a wrong password
    And the hub watches its machines
    Then the hub raises no hub.recovery_kit_viewed

  Scenario: The hub's command shows the kit after the seven days, with sign-in off
    Given a hub with sign-in off whose recovery seed has been unconfirmed for 8 days
    When the person runs the hub's recovery-kit command
    Then the kit shows the seed in 13 groups of four
    And Settings shows the command's view as the kit's last

  Scenario: The hub's command has no kit to show once it is confirmed
    Given a hub with sign-in on whose recovery kit was confirmed
    When the person runs the hub's recovery-kit command
    Then the hub says it no longer holds the seed and can't show it
    And Settings shows no view of the kit

  Scenario: The recovery-kit command on a machine that isn't a hub says so
    When the person runs the recovery-kit command on a machine that isn't a hub
    Then the command says this machine isn't a hub

  @e2e
  Scenario: The hub's recovery-kit command shows the Recovery Kit only where it was asked to, and the seed reaches nothing else
    Given a webhook listening on loopback that the rule "kit" sends "hub.recovery_kit_viewed" to
    And the hub's config sends its notifications by that rule
    And the hub is serving on loopback
    When the hub's terminal runs the recovery-kit command with its output in a pipe
    Then the command refuses, saying the kit is shown only on a terminal, and shows nothing
    When the hub's terminal runs the recovery-kit command with --out and a new file
    Then the file holds the hub's recovery seed in 13 groups of four, and only its owner can read it
    And the command refuses to replace the file
    And the webhook is told "hub.recovery_kit_viewed" once, naming the way "command"
    And the hub's recovery seed is in none of the hub's log, the webhook's requests, the commands' output, arguments or environment

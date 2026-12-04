Feature: The hub's Recovery Kit
  The recovery seed is the hub's root key: it can sign the hub over to a
  new key, and every machine follows it. The hub shows it as a Recovery
  Kit, the one secret a person keeps somewhere other than the hub. The
  kit's page needs sign-in to be on, on loopback too, and a fresh step-up;
  with built-in TLS, a session that negotiated the hybrid key exchange;
  and a seed made less than 7 days ago. Otherwise only the hub's
  recovery-kit command, on the hub's own machine, shows it (§16,
  decisions 120, "The recovery key", and 121, "The Recovery Kit").

  The person confirms the kit by typing back one group of the seed, which
  the hub picks at random and names only by its number. The confirmation
  takes the admin password again, works after the seven days too, and
  then deletes the hub's copy of the seed.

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

  Scenario: The password that opened the kit covers its download for ten minutes
    Given a hub with sign-in on that has just made its recovery seed
    When the person opens the recovery kit after confirming with their password
    And the person downloads the kit 9 minutes and 59 seconds later
    Then the hub records the download as a view of the kit
    When the person downloads the kit 10 minutes after opening it
    Then the hub refuses the download until the kit is opened again with the password

  Scenario: The kit's download isn't given to a session that didn't open the kit
    Given a hub with sign-in on that has just made its recovery seed
    When the person opens the recovery kit after confirming with their password
    And another session of the admin downloads the kit
    Then the hub refuses the download until the kit is opened again with the password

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

  Scenario: The confirmation asks for one group of the seed by its number alone
    Given a hub with sign-in on that has just made its recovery seed
    When the person goes to the kit's confirmation
    Then the hub asks for one of the 13 groups by its number and sends none of the seed

  Scenario: The kit is confirmed with its group typed loosely, and the seed is then deleted
    Given a hub with sign-in on that has just made its recovery seed
    And the hub has a rule that sends "hub.recovery_kit_confirmed" to the webhook channel "ops"
    When the person goes to the kit's confirmation
    And the person confirms with their password and the group asked for, in small letters with Crockford's aliases and a hyphen
    And the hub watches its machines
    Then the hub deletes the seed file
    And the hub raises hub.recovery_kit_confirmed once, naming the page and holding no seed
    When the person opens the recovery kit after confirming with their password
    Then the hub says it no longer holds the seed and can't show it

  Scenario: A group that isn't the one asked for doesn't confirm the kit
    Given a hub with sign-in on that has just made its recovery seed
    When the person goes to the kit's confirmation
    And the person confirms with their password and a group that isn't the one asked for
    Then the hub refuses the group and the seed file stays
    And the next confirmation from that address waits, as after a wrong password

  Scenario: The kit's confirmation asks for the password again
    Given a hub with sign-in on that has just made its recovery seed
    When the person opens the recovery kit after confirming with their password
    And the person goes to the kit's confirmation
    And the person confirms with a wrong password and the group asked for
    Then the hub refuses the confirmation as a step-up that failed
    And the seed file stays

  Scenario: The kit is confirmed in a browser after the seven days
    Given a hub with sign-in on whose recovery seed has been unconfirmed for 8 days
    When the person goes to the kit's confirmation
    And the person confirms with their password and the group asked for
    Then the hub deletes the seed file

  Scenario: The kit isn't confirmed in a browser with sign-in off
    Given a hub with sign-in off and an unconfirmed recovery seed
    When the person goes to the kit's confirmation
    Then the hub refuses the kit as available by the hub's own command only

  Scenario: The hub's command confirms the kit with a group it picks
    Given a hub with sign-in off whose recovery seed has been unconfirmed for 8 days
    And the hub has a rule that sends "hub.recovery_kit_confirmed" to the webhook channel "ops"
    When the person runs the hub's recovery-kit command to confirm and types a group that isn't the one asked for
    Then the hub refuses the group and the seed file stays
    When the person runs the hub's recovery-kit command to confirm and types the group asked for
    And the hub watches its machines
    Then the hub deletes the seed file
    And the hub raises hub.recovery_kit_confirmed once, naming the command and holding no seed
    When the person runs the hub's recovery-kit command
    Then the hub says it no longer holds the seed and can't show it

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

  @e2e
  Scenario: The hub's recovery-kit command confirms the Recovery Kit with a random group, and the seed reaches nothing else
    Given a webhook listening on loopback that the rule "kit" sends "hub.recovery_kit_confirmed" to
    And the hub's config sends its notifications by that rule
    And the hub is serving on loopback
    When the hub's terminal runs the recovery-kit command with --confirm and its input in a pipe
    Then the command refuses, saying it reads the group only on a terminal, and the seed file stays
    When the hub's terminal runs the recovery-kit command with --confirm and types a group that isn't the one asked for
    Then the command refuses the group and the seed file stays
    When the hub's terminal runs the recovery-kit command with --confirm and types the group asked for
    Then the command says the kit is confirmed and the seed file is gone
    And the webhook is told "hub.recovery_kit_confirmed" once, naming the way "command"
    And the hub's recovery seed is in none of the hub's log, the webhook's requests, the commands' output, arguments or environment
    When the hub's terminal runs the recovery-kit command with --out and a new file
    Then the command says the kit was confirmed and the hub no longer holds the seed

Feature: A machine waiting for approval hears of it at once
  A machine its hub holds pending asks the hub again every 5 seconds for 15
  minutes after a token paired it, so a person who approves it on the hub
  sees it come online at once. After those 15 minutes the wait doubles each
  time, up to every 5 minutes: from 10 seconds in a daemon that was asking
  every 5 seconds, from 1 second in one that starts later. A hub it can't
  reach is tried again as after any failure, waiting twice as long each
  time, even in those 15 minutes. The 15 minutes count from the pairing,
  which the machine keeps with its pin of the hub, so a daemon that starts
  or restarts later doesn't start them again (technical design §7.2; #1665).

  Scenario: A machine paired a minute ago hears of its approval within 10 seconds
    Given an agent paired with a hub
    And the agent keeps syncing with its hub while it runs
    And the agent waited for approval until a minute after it paired
    When a person approves the agent on the hub
    Then within 10 seconds the agent holds its connection to the hub as approved

  Scenario: The asks every 5 seconds end 15 minutes after the pairing
    Given an agent paired with a hub
    And the agent keeps syncing with its hub while it runs
    When the agent waits for approval until 16 minutes after it paired
    Then the agent asked its hub every 5 seconds until 15 minutes after it paired
    And the agent asked its hub 15 minutes after it paired, and next 10 seconds later

  Scenario: A machine waiting an hour for approval asks every 5 minutes, as before
    Given an agent paired with a hub
    And the agent keeps syncing with its hub while it runs
    When the agent waits for approval until an hour after it paired
    Then the agent asked its hub every 5 seconds until 15 minutes after it paired
    And the agent's last 6 asks of its hub came 5 minutes apart

  Scenario: A daemon that starts after the pairing asks every 5 seconds only until 15 minutes after it
    Given an agent paired with a hub
    When the agent's daemon starts 10 minutes after it paired
    And the agent waits for approval until 16 minutes after it paired
    Then the agent asked its hub every 5 seconds until 15 minutes after it paired
    And the agent asked its hub 15 minutes after it paired, and next 10 seconds later

  Scenario: A hub that can't be reached in the first 15 minutes is tried as after any failure
    Given an agent paired with a hub
    And the agent keeps syncing with its hub while it runs
    And the agent waited for approval until a minute after it paired
    When the hub can't be reached
    And the agent waits for approval until 4 minutes after it paired
    Then the agent asked its hub 65 seconds after it paired, then 10, 20, 40 and 80 seconds apart
    When the hub can be reached again
    And the agent waits for approval until 12 minutes after it paired
    Then the agent's last 3 asks of its hub came 5 seconds apart

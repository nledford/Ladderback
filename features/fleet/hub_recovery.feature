Feature: Recovering the hub with its recovery seed
  The recovery seed is the hub's root key. When the hub key leaks or is
  lost, the person runs the hub's hub-recover command on the hub's own
  machine with the seed from the Recovery Kit. The command reads the seed
  only at a prompt that doesn't show it, or on standard input, never as an
  argument, and compares the key it makes with the recovery key the hub
  keeps before it changes anything. The old recovery key then signs a
  recovery handover to a new hub key and a recovery rotation to a new
  recovery key, under a recovery number one above the last; the hub keeps
  both, and shows the new seed as a new Recovery Kit. The old seed is
  forgotten (§16, decisions 120, "Rotation, recovery and the handover
  chain", and 137, "Recovery is the move when the old hub is gone").

  Scenario: A hub is recovered with its recovery seed
    Given a hub whose recovery seed the person kept from its kit
    When the person recovers the hub with the recovery seed
    Then the hub has a new hub key and a new recovery key
    And the hub keeps recovery 1: a recovery handover to its new hub key and a recovery rotation to its new recovery key, both signed by the old recovery key
    And the hub shows the new recovery seed as a kit with the recovery number 1
    And the hub's recovery-kit command shows the same kit
    And the new kit's view is recorded as the command's

  Scenario: A recovery seed typed from paper is read
    Given a hub whose recovery seed the person kept from its kit
    When the person recovers the hub with the recovery seed typed in small letters, with spaces, line breaks and Crockford's aliases
    Then the hub has a new hub key and a new recovery key

  Scenario: A recovery seed that isn't the hub's changes nothing
    Given a hub whose recovery seed the person kept from its kit
    When the person recovers the hub with a recovery seed that isn't the hub's
    Then the hub refuses the seed, naming its fingerprint and the fingerprint of the hub's recovery key
    And the hub's keys, recovery seed and recoveries are as they were

  Scenario: A second recovery follows from the first
    Given a hub that was recovered once
    When the person recovers the hub with the recovery seed of its new kit
    Then the hub keeps recovery 2, signed by the recovery key recovery 1 handed over to
    And the hub shows the new recovery seed as a kit with the recovery number 2

  Scenario: The recovery seed a recovery replaced no longer recovers the hub
    Given a hub that was recovered once
    When the person recovers the hub with the recovery seed it had before
    Then the hub refuses the seed, naming its fingerprint and the fingerprint of the hub's recovery key
    And the hub's keys, recovery seed and recoveries are as they were

  Scenario: A recovery cut short once it was kept is finished at the hub's next start
    Given a hub whose recovery seed the person kept from its kit
    And the hub's key files can't be put in place
    When the person recovers the hub with the recovery seed
    Then the hub says it was recovered and its next start finishes the recovery, and it keeps recovery 1
    When the hub starts again with its key files working
    Then the hub's keys are the ones recovery 1 handed over to

  Scenario: A recovery cut short once it was kept is finished before its kit is shown
    Given a hub whose recovery seed the person kept from its kit
    And the hub's key files can't be put in place
    When the person recovers the hub with the recovery seed
    And the hub's key files work again, while the hub is stopped
    Then the hub's recovery-kit command shows the kit of recovery 1
    And the hub's recovery-kit command refuses a group of the kit the person kept before

  # On an empty data folder, as after a disk lost with no backup, there is
  # no recovery key to compare the seed with. The person checks the seed's
  # fingerprint and the recovery number against the Recovery Kit, the
  # recovery takes the kit's number plus one, and the hub grants nothing
  # for 7 days and an hour, a hold written before the recovery is kept
  # (§16, decision 185; I1).

  Scenario: A hub is recovered onto an empty data folder from its Recovery Kit
    Given an empty data folder and a Recovery Kit that shows recovery number 2
    When the person says the old hub is gone and recovers from the kit, its fingerprint and the number 2 confirmed
    Then the data folder keeps recovery 3, signed by the kit's recovery key, with a new hub key and a new recovery key
    And the data folder holds a recovery hold of 7 days and an hour that hasn't run, from the time of the recovery
    And the data folder records this computer as the hub's own
    And the person is shown a new kit with the recovery number 3

  Scenario: A recovery from the kit waits for the person to say the old hub is stopped or gone
    Given an empty data folder and a Recovery Kit that shows recovery number 2
    When the person recovers from the kit, its fingerprint and the number 2 confirmed, without saying the old hub is gone
    Then the recovery is refused until the old hub is said gone
    And the data folder holds no key, no recovery and no hold

  Scenario: A fingerprint that isn't the seed's recovery key's changes nothing
    Given an empty data folder and a Recovery Kit that shows recovery number 2
    When the person says the old hub is gone and recovers from the kit with another kit's fingerprint
    Then the recovery is refused, naming the fingerprint of the seed's recovery key
    And the data folder holds no key, no recovery and no hold

  Scenario: A recovery number that leaves too little room for later recoveries is refused
    Given an empty data folder and a Recovery Kit that shows recovery number 2
    When the person says the old hub is gone and recovers from the kit, its fingerprint and the number 4294966295 confirmed
    Then the recovery is refused, naming 4294966294 as the highest number it takes
    And the data folder holds no key, no recovery and no hold

  Scenario: A hub started on the new disk but never used is recovered from the kit
    Given a hub that started on an empty disk and has no machine, no spent token and no recovery
    And a Recovery Kit that shows recovery number 2
    When the person says the old hub is gone and recovers from the kit, its fingerprint and the number 2 confirmed
    Then the hub's data folder reads as holding unused keys, which the recovery replaces
    And the data folder keeps recovery 3, signed by the kit's recovery key, with a new hub key and a new recovery key

  Scenario: A used hub's data folder doesn't take the kit's path
    Given a hub with an approved machine
    And a Recovery Kit that shows recovery number 2
    When the person says the old hub is gone and recovers from the kit, its fingerprint and the number 2 confirmed
    Then the recovery is refused, as the data folder has been used
    And the hub's keys, recovery seed and recoveries are as they were

  Scenario: The recovery hold is written before the recovery is kept
    Given an empty data folder and a Recovery Kit that shows recovery number 2
    And the data folder's recovery hold can't be written
    When the person says the old hub is gone and recovers from the kit, its fingerprint and the number 2 confirmed
    Then the recovery fails, and the data folder keeps no recovery and records no computer

  # A hub that has paired a machine has been used, so hub-recover checks the
  # seed against the recovery key it keeps; a hub never used takes the
  # Recovery Kit's path (decision 185, "What counts as empty").
  @e2e
  Scenario: The hub's hub-recover command reads the seed on standard input, and the seed reaches nothing else
    Given a webhook listening on loopback that the rule "kit" sends "hub.recovery_kit_viewed" to
    And the hub's config sends its notifications by that rule
    And a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And the hub's recovery seed is kept from its kit
    And a machine named "e2e-laptop" paired with the token from its terminal
    When the hub stops
    And the hub's terminal runs the hub-recover command with --out and a new file, the seed on standard input in groups
    Then the command shows the fingerprint of the seed's recovery key
    And the file holds the hub's new recovery seed in 13 groups of four, with the recovery number 1
    And the hub's data folder keeps recovery 1
    When the hub serves again on the same address
    Then the webhook is told "hub.recovery_kit_viewed" once, naming the way "command"
    And neither recovery seed nor the new hub key's seed, as hex or as the kit's text, is in the hub's logs, the webhook's requests, the command's output, arguments or environment, or any file the hub or the command wrote but the new kit's and each new seed's own, and no staged key file is left

  @e2e
  Scenario: The hub's hub-recover command is refused while the hub runs
    Given the hub is serving on loopback
    And the hub's recovery seed is kept from its kit
    When the hub's terminal runs the hub-recover command with --out and a new file, the seed on standard input in groups
    Then the command refuses, saying the hub must be stopped first
    And the hub's keys are as they were, and its data folder keeps no recovery

  @e2e
  Scenario: The hub's hub-recover command refuses a seed that isn't the hub's, and changes nothing
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And the hub's recovery seed is kept from its kit
    And a machine named "e2e-laptop" paired with the token from its terminal
    When the hub stops
    And the hub's terminal runs the hub-recover command with a recovery seed that isn't the hub's in small letters on standard input
    Then the command refuses, naming the seed's fingerprint and the hub's recovery key's
    And the hub's keys are as they were, and its data folder keeps no recovery
    And the seed given is in none of the command's output, arguments or environment, nor any file the hub or the command wrote

  @e2e
  Scenario: The hub's hub-recover command stopped while it waits for the seed leaves no file
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And the hub's recovery seed is kept from its kit
    And a machine named "e2e-laptop" paired with the token from its terminal
    When the hub stops
    And the hub's terminal runs the hub-recover command with --out and a new file, and Ctrl-C stops it while it waits for the seed
    Then the command made no file
    And the hub's keys are as they were, and its data folder keeps no recovery
    When the hub's terminal runs the hub-recover command with --out and a new file, and standard input empty
    Then the command made no file
    And the hub's keys are as they were, and its data folder keeps no recovery

  @e2e
  Scenario: The hub's hub-recover command refuses a seed given on the command line without showing it
    Given the hub is serving on loopback
    And the hub's recovery seed is kept from its kit
    When the hub stops
    And the hub's terminal runs the hub-recover command with the seed as an argument
    Then the command refuses, saying how to give the seed, and shows no part of it
    And the hub's keys are as they were, and its data folder keeps no recovery

  @e2e
  Scenario: A paired machine keeps syncing with its hub after hub-recover and a restart
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And the hub's recovery seed is kept from its kit
    And a machine named "e2e-laptop" paired with the token from its terminal
    And the hub has stopped
    And the person approved "e2e-laptop" at the hub's terminal
    When the hub serves again on the same address
    And the machine's daemon starts
    Then the hub soon shows "e2e-laptop" online
    When the hub stops
    And the hub's terminal runs the hub-recover command with --out and a new file, the seed on standard input in groups
    And the hub serves again on the same address
    Then the hub soon shows "e2e-laptop" online
    And the machine's hub-pin names the hub's new key and recovery key, under recovery 1
    When the hub restarts on the same address
    Then the hub soon shows "e2e-laptop" online

  # A second hub recovered from the kit the hub was recovered from is a
  # forked recovery: the machine shown its address keeps the second
  # recovery, runs nothing but checks, and keeps its hub (§16, decision 212).
  @e2e
  Scenario: A machine shown a second hub recovered from the same kit stops maintaining
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And the hub's recovery seed is kept from its kit
    And a machine named "e2e-laptop" paired with the token from its terminal
    And the machine has the plan "documents" over a real repository
    And the repository's ID is known
    And the machine maintains the repository
    And the hub has stopped
    And the person approved "e2e-laptop" at the hub's terminal
    When the hub serves again on the same address
    And the machine's daemon starts
    Then the hub soon shows "e2e-laptop" online
    When the hub stops
    And the hub's terminal runs the hub-recover command with --out and a new file, the seed on standard input in groups
    And the hub serves again on the same address
    Then the hub soon shows "e2e-laptop" online
    And the machine's hub-pin names the hub's new key and recovery key, under recovery 1
    When a second hub is recovered onto an empty data folder from the same kit with --number 0, and serves on loopback
    And the person gives the machine the second hub's loopback address from its terminal
    Then the machine says two hubs were recovered from one Recovery Kit, naming both hubs' keys
    And the machine's hub-pin keeps the second hub's recovery, and still names the first hub's key
    And the machine soon lists "demo" as paused because two hubs were recovered from one Recovery Kit
    When the machine checks its link to the hub from its terminal
    Then it says it is connected, and that two hubs were recovered from one Recovery Kit, naming both fingerprints and both recovery numbers
    When the hub stops
    And the machine checks its link to the hub from its terminal
    Then it says it didn't reach the hub, and that two hubs were recovered from one Recovery Kit

  # A hub whose data folder was last used on another computer is in
  # recovery mode, and hub-recover ends it only once the person says the
  # old hub is stopped or gone: asked at its terminal, or said ahead with
  # --yes (decision 137, "How it ends depends on the machine").

  @e2e
  Scenario: The hub's hub-recover command, told the old hub is gone, ends recovery mode on another computer
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And the hub's recovery seed is kept from its kit
    And a machine named "e2e-laptop" paired with the token from its terminal
    And the hub has stopped
    And the hub's data folder records another computer's machine identifier, as a copy's does
    When the hub serves again on the same address
    Then the hub's page says the hub is in recovery mode
    When the hub stops
    And the hub's terminal runs the hub-recover command with --yes, --out and a new file, the seed on standard input in groups
    Then the command says this computer is now recorded as the hub's own
    And the file holds the hub's new recovery seed in 13 groups of four, with the recovery number 1
    And the hub's data folder records this computer's machine identifier
    And the hub's data folder keeps recovery 1
    And neither recovery seed nor the new hub key's seed, as hex or as the kit's text, is in the hub's logs, the webhook's requests, the command's output, arguments or environment, or any file the hub or the command wrote but the new kit's and each new seed's own, and no staged key file is left
    When the hub serves again on the same address
    Then the hub's page says the hub isn't in recovery mode
    When the hub restarts on the same address
    Then the hub's page says the hub isn't in recovery mode

  # Answering "n" at the terminal needs a pseudo-terminal; with no terminal
  # and no --yes the command refuses the same way, before it reads a seed,
  # and stands for the person declining here.
  @e2e
  Scenario: The hub's hub-recover command on another computer, not told the old hub is gone, changes nothing
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And the hub's recovery seed is kept from its kit
    And a machine named "e2e-laptop" paired with the token from its terminal
    And the hub has stopped
    And the hub's data folder records another computer's machine identifier, as a copy's does
    When the hub's terminal runs the hub-recover command with --out and a new file, the seed on standard input in groups
    Then the command refuses, saying there is no terminal to ask whether the old hub is stopped or gone
    And the command made no file
    And the hub's keys are as they were, and its data folder keeps no recovery
    And the hub's data folder still records the other computer's machine identifier
    When the hub serves again on the same address
    Then the hub's page says the hub is in recovery mode

  # A hub that can't read the machine identifier its data folder records
  # couldn't tell a copy of itself on another computer, so the real binary
  # refuses its start before it serves, naming the fix for a container
  # (decision 137, `hub-machine-identifier-unreadable`).
  @e2e
  Scenario: A hub whose recorded machine identifier can't be read doesn't start
    Given the hub is serving on loopback
    And the hub has stopped
    And the hub's data folder records a machine identifier that can't be read, as a damaged file does
    When the hub starts
    Then the hub doesn't start, and says to mount the computer's machine identifier read-only

  # After a recovery onto an empty disk the hub grants nothing for 7 days
  # and an hour of its own running time. It keeps that count in
  # hub-recovery-hold and writes it back when it stops, so a restart takes
  # up where it stopped (§7.3, I1; §16, decision 185).
  @e2e
  Scenario: The hub counts its recovery hold's time into its file when it stops
    Given the hub's data folder holds a recovery hold that hasn't run yet
    And the hub is serving on loopback
    Then the hub's page says the recovery hold has 7 days and an hour left, less the time it served
    When the hub serves a while and is told to stop
    Then the hub's recovery hold file says it ran at least the time the hub served, at most the time since it was written, and only its owner may read it

  # On an empty data folder the command always asks whether the old hub is
  # stopped or gone, which --yes answers, and the person matches the seed's
  # fingerprint and the number with the kit, which --fingerprint and
  # --number give ahead; --yes never confirms the fingerprint (§16,
  # decision 185).
  @e2e
  Scenario: The hub's hub-recover command recovers a hub onto an empty data folder from its kit, and the seed reaches nothing else
    Given an empty data folder for the hub, and a Recovery Kit that shows recovery number 2
    When the hub's terminal runs the hub-recover command with --yes, --number 2, the kit's --fingerprint, --out and a new file, the seed on standard input in groups
    Then the command says one kit recovers once, names the hub's data folder, and says each machine that follows the recovery waits for approval, with no token
    And the file holds the hub's new recovery seed in 13 groups of four, with the recovery number 3
    And the hub's data folder keeps recovery 3, signed by the kit's recovery key, and a recovery hold that hasn't run
    And the hub's data folder records this computer's machine identifier
    And neither recovery seed nor the new hub key's seed, as hex or as the kit's text, is in the hub's logs, the webhook's requests, the command's output, arguments or environment, or any file the hub or the command wrote but the new kit's and each new seed's own, and no staged key file is left
    When the hub serves on loopback
    Then the hub's page says the recovery hold has 7 days and an hour left, less the time it served

  @e2e
  Scenario: The hub's hub-recover command on an empty data folder doesn't take --yes as the fingerprint's confirmation
    Given an empty data folder for the hub, and a Recovery Kit that shows recovery number 2
    When the hub's terminal runs the hub-recover command with --yes, --number 2, --out and a new file, the seed on standard input in groups
    Then the command refuses, saying --yes doesn't confirm the fingerprint and to give --fingerprint
    And the command made no file
    And the hub's data folder holds no key file, no recovery and no hold

  # The command makes a data folder that doesn't exist, so one run as the
  # wrong user, or without the hub's LADDERBACK_DATA_DIR, would recover
  # into another folder than the hub's: it names the folder before it
  # reads the seed, and says to run it as the user the hub runs as.
  @e2e
  Scenario: The hub's hub-recover command on an empty data folder names the folder before it reads the seed
    Given an empty data folder for the hub, and a Recovery Kit that shows recovery number 2
    When the hub's terminal runs the hub-recover command with --number 2, the kit's --fingerprint, --out and a new file, the seed on standard input in groups
    Then the command refuses for want of a terminal, naming the hub's data folder and the user the hub runs as
    And the command made no file
    And the hub's data folder holds no key file, no recovery and no hold

  # A hub rebuilt on an empty data folder from its kit knows none of its
  # machines. Each one that follows the recovery waits for approval under
  # its own machine ID and key, with no pairing token, and syncs once a
  # person approves it on the hub's page (§16, decision 185). It waits under
  # the name it paired under, which its hub pin keeps, not its computer's
  # own (#2179).
  @e2e
  Scenario: A machine follows a hub rebuilt on an empty data folder, waits under the name it paired under, and is approved on the hub's page
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And the hub's recovery seed is kept from its kit
    And a machine named "e2e-laptop" paired with the token from its terminal
    And the hub has stopped
    And the person approved "e2e-laptop" at the hub's terminal
    And the hub serves again on the same address
    And the machine's daemon starts
    And the hub soon shows "e2e-laptop" online
    When the hub stops, its data folder is replaced with an empty one, and the hub's terminal runs the hub-recover command with --yes, --number 0, the kit's --fingerprint, --out and a new file, the seed on standard input in groups
    And the hub serves again on the same address
    Then the hub soon lists the machine waiting after the recovery as "e2e-laptop", under its own machine ID and the key it showed
    And the machine's page says it waits for approval, with the fingerprint the hub's page shows
    When the person approves the waiting machine on the hub's page, confirming with the hub key's fingerprint
    Then the hub soon shows the machine it approved online
    And the hub's page lists the machine approved, no longer waiting after the recovery

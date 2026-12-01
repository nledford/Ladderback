Feature: The hub hears a machine's failure in the machine's own words, and its warnings
  A paired machine's report of an operation's end carries its failure as
  the machine's own error: its code, the code's arguments as the machine
  typed them, and the engine's words, masked on the machine and cut to at
  most 1 KiB at a character boundary. It carries the operation's warnings
  as codes with their counts: the 16 most frequent, ties by code, and how
  many warnings of the other codes there were. A report always fits its
  frame: the engine's words are cut shorter, then left out, then the
  warnings past what fits are counted with the rest, and at last the
  arguments are left out, keeping the code. The hub reads a code as text,
  so a code it doesn't know refuses nothing, and a report from a release
  before this one carries the code alone (§7.2; §16, decision 187).

  Background:
    Given an agent paired with a hub
    And a person approved the agent on the hub

  Scenario: A failed backup's report carries the machine's own words for its failure
    Given the agent ran a backup whose plan's hook 2 exited with status 3, the engine saying "hook said no"
    When the agent syncs with its hub
    Then the hub holds the backup's failure as "hook-failed", with the position "2" and the exit status "3"
    And the hub holds the engine's words "hook said no" beside it

  Scenario: A backup's warnings reach the hub as codes with their counts
    Given the agent ran a backup with 3 warnings "source-unreadable" and 1 warning "hook-warning"
    When the agent syncs with its hub
    Then the hub holds the backup's warnings as 3 "source-unreadable" and 1 "hook-warning", and none more

  Scenario: The engine's words past 1 KiB reach the hub cut at a character boundary
    Given the agent ran a backup that failed with 2000 bytes of the engine's words, each character 3 bytes
    When the agent syncs with its hub
    Then the hub holds the first 1023 bytes of the engine's words, 341 whole characters

  Scenario: A backup with more than 16 codes of warning names its 16 most frequent and counts the rest
    Given the agent ran a backup with warnings of 18 codes, the code numbered n having n warnings
    When the agent syncs with its hub
    Then the hub holds the warnings of the codes numbered 18 down to 3
    And the hub counts 3 warnings of other codes

  Scenario: A failure that says too much for one frame still reaches the hub, its code kept
    Given the agent ran a backup that failed with arguments too long for any frame, and 16 codes of warning
    When the agent syncs with its hub
    Then the hub holds the backup's failure as "hook-failed", with no words beside it
    And the hub counts every warning of the backup with the rest

  Scenario: A machine of a release before this one reports a failure's code alone
    Given the agent runs a release that reports a failure's code alone, and ran a backup that failed with "hook-failed"
    When the agent syncs with its hub
    Then the hub holds the backup's failure as "hook-failed", with no words beside it

  Scenario: A failure's code the hub doesn't know is kept as the machine sent it
    Given the agent runs a newer release, and ran a backup that failed with its code "disk-on-fire"
    When the agent syncs with its hub
    Then the hub holds the backup's failure as "disk-on-fire", with no words beside it

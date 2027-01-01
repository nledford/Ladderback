Feature: The hub reads a machine's run log a page at a time
  A machine keeps each run's log, and a person on the hub reads it while
  the machine is connected: the hub sends a signed read the machine
  answers with as many of the newest lines as fit one 4 KiB frame, and
  older pages when asked. A read changes nothing on the machine (I9), and
  the hub passes each page on without keeping, logging or announcing it
  (I4). The hub reads only a machine that named the read in its `accepts`,
  one read at a time, and waits 15 seconds for its answer. A machine that
  withdrew its consent to its hub's commands names no read and refuses one
  that still arrives, and one holding as many unanswered reads as it takes refuses
  the next at once (technical design §7.2; §16, decision 204).

  Background:
    Given an agent paired with a hub
    And a person approved the agent on the hub
    And the machine ran a backup that failed, which logged 3 lines

  Scenario: The hub reads a paired machine's run log a page at a time
    Given the machine is connected to its hub
    Then the machine told its hub it takes its commands and sends its runs' logs
    When a person on the hub opens that backup's log
    Then the hub showed the person that backup's 3 lines, newest first
    And the machine's operations and run logs are as they were before the read

  Scenario: The hub keeps none of the lines it read
    Given the machine is connected to its hub
    And a person on the hub opened that backup's log
    And the machine's connection to its hub ended
    When a person on the hub opens that backup's log
    Then the hub told the person "run-log-on-machine"

  Scenario: A long log is read a frame at a time, older pages when asked
    Given the machine ran a backup that failed, which logged 200 lines of 100 characters
    And the machine is connected to its hub
    When a person on the hub opens that backup's log
    Then the hub showed the person the newest of that backup's lines that fit one frame
    When the person reads older lines of that backup's log
    Then the hub showed the person the lines just before those

  Scenario: A line too long for a frame is cut and marked cut
    Given the machine ran a backup that failed, which logged 1 line of 10000 characters
    And the machine is connected to its hub
    When a person on the hub opens that backup's log
    Then the hub showed the person that line, cut at a character boundary and marked cut

  Scenario: A machine that isn't connected keeps its log
    Given the machine isn't connected to its hub
    When a person on the hub opens that backup's log
    Then the hub told the person "run-log-on-machine"

  Scenario: A machine that withdrew its consent sends no log
    Given the machine withdrew its consent to its hub's commands
    And the machine is connected to its hub
    Then the machine told its hub it takes no commands
    When a person on the hub opens that backup's log
    Then the hub told the person "run-log-not-sent"
    And the machine heard no read

  Scenario: A machine whose release sends no logs is sent no read
    Given the machine runs a release that sends no logs and is connected to its hub
    When a person on the hub opens that backup's log
    Then the hub told the person "run-log-unsupported"
    And the machine heard no read

  Scenario: A machine refuses a read of a kind it didn't name
    Given the machine runs a release that sends no logs and is connected to its hub
    When the hub sends the machine a read of that backup's log
    Then the machine refused the read with "read-kind-not-accepted"

  Scenario: A machine that withdrew its consent refuses a read that still arrives
    Given the machine withdrew its consent to its hub's commands
    And the machine is connected to its hub
    When the hub sends the machine a read of that backup's log
    Then the machine refused the read with "run-log-not-sent"

  Scenario: A hub the machine left reads nothing on the connection it still holds
    Given the machine is connected to its hub
    And the machine has moved to another hub and consents to that one's commands
    When the hub sends the machine a read of that backup's log
    Then the machine refused the read with "run-log-not-sent"

  Scenario: A read of an operation the machine never ran is refused
    Given the machine is connected to its hub
    When a person on the hub opens the log of an operation the machine never ran
    Then the hub told the person "operation-unknown"

  Scenario: A machine that doesn't answer within 15 seconds
    Given the machine is connected to its hub
    When a person on the hub opens that backup's log, which the machine hears and doesn't answer for 20 seconds
    Then the hub told the person "run-log-no-answer"

  Scenario: The hub has one read in flight to a machine
    Given the machine is connected to its hub
    When two people on the hub open that backup's log at once
    Then the machine heard the second read only once it answered the first
    And the hub showed both people that backup's 3 lines

  Scenario: A machine holding as many reads as it takes refuses the next at once
    Given the machine is connected to its hub
    When the hub sends the machine 9 reads of that backup's log while it waits for the hub's answer
    Then the machine answered 8 reads with that backup's lines
    And the machine refused the 9th read with "read-busy"

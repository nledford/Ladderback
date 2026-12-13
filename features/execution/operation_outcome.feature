Feature: Operation outcome
  An operation's outcome reflects what the engine reported, so a run with
  unreadable files is never mistaken for a clean one or a failed one.

  Scenario: An operation without warnings succeeds
    Given the engine will complete the operation in 3 steps of 1 minute each
    When the agent runs the operation
    Then the operation ends as succeeded
    And the operation took 3 minutes
    And the history shows the operation as it ended

  Scenario: Unreadable files don't fail an operation
    Given the engine will report 2 unreadable files
    When the agent runs the operation
    Then the operation ends as succeeded with warnings
    And the operation lists 2 warnings
    And the history shows the operation as it ended

  Scenario: A failure reported by the engine fails the operation
    Given the engine will report the failure "repository not found"
    When the agent runs the operation
    Then the operation ends as failed because the engine reported "repository not found"
    And the history shows the operation as it ended

  Scenario: An engine that stops without a result fails the operation
    Given the engine will stop after 1 step with exit code 3
    When the agent runs the operation
    Then the operation ends as failed because the engine exited with code 3
    And the history shows the operation as it ended

  Scenario: An engine that can't start fails the queued operation
    Given the engine can't be started
    When the agent runs the operation
    Then the operation ends as failed because the engine could not start
    And the operation never started
    And the history shows the operation as it ended

  Scenario: Warnings past the cap are counted but not kept
    Given the engine will report 10005 unreadable files
    When the agent runs the operation
    Then the operation ends as succeeded with warnings
    And the history lists 10000 warnings for the operation
    And the history counts 10005 warnings for the operation

  # I11 (decision 223): a backup that met data missing from the index is
  # never shown as healthy, however many warnings of another kind came first.
  Scenario: A warning of a kind not yet kept is kept past the cap, one of each kind
    Given the engine will report 10000 unreadable files, then that the backup read 3 unchanged files again for data missing from the index, then another unreadable file and another such backup warning
    When the agent runs the operation
    Then the operation ends as succeeded with warnings
    And the history shows the operation as it ended
    And the history lists 10001 warnings for the operation
    And the history counts 10003 warnings for the operation
    And the history page names the operation's warnings "source-unreadable" and "parent-data-reread", in the order they came
    And the operation's last warning is "parent-data-reread", counting 3 files read again

  Scenario: The history page names each kind of warning an operation recorded, once
    Given the engine will report an unreadable file, a check warning and another unreadable file
    When the agent runs the operation
    Then the operation ends as succeeded with warnings
    And the history page names the operation's warnings "source-unreadable" and "check-warning", in the order they came

  Scenario Outline: A warning's text past the cap is cut and marked
    Given the engine will report an unreadable file whose <field> is 100000 characters long
    When the agent runs the operation
    Then the operation ends as succeeded with warnings
    And the history keeps the warning's <field> cut to 4096 bytes, ending in "…"
    And the history keeps any of the warning's text of 4096 bytes or less whole

    Examples:
      | field  |
      | item   |
      | during |
      | detail |

@e2e @needs-node
Feature: The scheduled release waits for a safe main
  A scheduled release proceeds only after main's push CI passes and leaves
  an existing release pull request untouched.

  Scenario: The scheduled release waits for main's running CI to pass
    Given main's push CI is running and will pass
    When the scheduled release checks main
    Then the scheduled release may proceed for the checked head
    And the release waited for main's push CI

  Scenario: A same-repository release pull request is kept
    Given main's push CI has passed
    And a same-repository release pull request into main is open
    When the scheduled release checks main
    Then the release is skipped with a reason
    And the reason identifies the existing release pull request

  Scenario: A fork's release-named pull request does not block a release
    Given main's push CI has passed
    And a fork's release-named pull request into main is open
    When the scheduled release checks main
    Then the scheduled release may proceed for the checked head

  Scenario: A failed push CI prevents a scheduled release
    Given main's push CI has failed
    When the scheduled release checks main
    Then the release is skipped with a reason

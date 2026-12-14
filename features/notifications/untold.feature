Feature: Plans whose failed backups no rule would tell
  A failed backup that nobody hears of is the failure Ladderback exists to
  prevent (PRODUCT.md, Purpose). The status summary says which scheduled
  plans no notification rule would tell anyone of a failed backup, judged
  from the configuration alone (technical design §11; #1730). A plan's
  failure is told when a rule sends "backup.failed" for it, or when a
  healthchecks check hears that plan's successes and nothing else, so a
  failure leaves the check silent and the check reports the missing ping. A
  plan without a schedule runs only when someone starts it, who sees how it
  ends, so it isn't counted.

  Scenario Outline: Whether a scheduled plan's failed backup would be told
    Given the plans "home" and "docs" run every day
    And <rules>
    When the status summary is read
    Then a failed backup of "home" is <home>
    And a failed backup of "docs" is <docs>

    Examples:
      | rules                                                                                                                     | home   | docs   |
      | no notification rule                                                                                                      | untold | untold |
      | the rule "failures" sends "backup.failed" to a webhook for every plan                                                     | told   | told   |
      | the rule "failures" sends "backup.failed" to a webhook for "docs"                                                         | untold | told   |
      | the rule "endings" sends "backup.succeeded" to a webhook for every plan                                                   | untold | untold |
      | the rule "endings" sends "backup.succeeded" to a webhook for "home"                                                       | untold | untold |
      | the rule "pings" sends "backup.succeeded" to the check "home-check" for "home"                                            | told   | untold |
      | the rule "pings" sends "backup.succeeded" to the check "shared" for every plan                                            | untold | untold |
      | the rule "a" sends "backup.succeeded" to the check "shared" for "home", and "b" the same for "docs"                       | untold | untold |
      | the rule "pings" sends "backup.succeeded" to the check "home-check" for "home", and "online" sends "machine.online" to it | untold | untold |
      | the rule "pings" sends "backup.started" to the check "home-check" for "home"                                              | untold | untold |

  Scenario: A check fed by a rule naming no plans counts when its plan is the configuration's only plan
    Given the plan "home" runs every day
    And the rule "pings" sends "backup.succeeded" to the check "home-check" for every plan
    When the status summary is read
    Then a failed backup of "home" is told

  Scenario: A webhook fed the only plan's successes tells of no failure
    Given the plan "home" runs every day
    And the rule "endings" sends "backup.succeeded" to a webhook for every plan
    When the status summary is read
    Then a failed backup of "home" is untold

  Scenario: A plan with no schedule isn't counted
    Given the plan "home" runs every day
    And the plan "docs" runs only when someone starts it
    And no notification rule
    When the status summary is read
    Then the status summary names only "home" as a plan whose failed backup no rule would tell

  Scenario: With no scheduled plan, nothing is said
    Given the plan "docs" runs only when someone starts it
    And no notification rule
    When the status summary is read
    Then the status summary says nothing of failed backups no rule would tell

  # A service may run while its person is logged out: a systemd user service
  # of a person who lingers starts at boot, and the keyring opens only with
  # their desktop session. A failure told only through a channel whose secret
  # is in the keyring then goes untold through the night, so the summary says
  # so, judged from the configuration and the platform alone (decision 225,
  # point 11).
  Scenario: A plan told only through a channel whose URL is in the keyring is told only while you're logged in
    Given the plan "home" runs every day
    And the daemon runs where the keyring can't be read while you're logged out
    And the rule "failures" sends "backup.failed" to the channel "desk", whose URL is in the keyring
    When the status summary is read
    Then a failed backup of "home" is told only while you're logged in

  # A launchd agent runs only while its person is logged in, when the
  # keychain can be read.
  Scenario: On macOS, a channel whose URL is in the keyring tells of a failed backup
    Given the plan "home" runs every day
    And the daemon runs on macOS, where the keyring can be read whenever the daemon runs
    And the rule "failures" sends "backup.failed" to the channel "desk", whose URL is in the keyring
    When the status summary is read
    Then a failed backup of "home" is told

  Scenario: A second channel whose URL is in a file tells of a failed backup while you're logged out
    Given the plan "home" runs every day
    And the daemon runs where the keyring can't be read while you're logged out
    And the rule "failures" sends "backup.failed" to the channel "desk", whose URL is in the keyring
    And the rule "phone" sends "backup.failed" to the channel "phone", whose URL is in a file
    When the status summary is read
    Then a failed backup of "home" is told

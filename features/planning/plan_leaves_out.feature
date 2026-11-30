Feature: A plan over the data folder says what its backups leave out
  Every backup that walks Ladderback's data folder leaves out the secret key
  files, so a repository another machine can read never hands it the keys,
  and the live database with the files SQLite writes beside it, in place of
  which it holds a fresh copy of the database, or the last daily copy when
  a fresh one can't be taken, unless the plan's own settings leave that
  copy out too (decisions 120 and 192). A plan whose sources hold the data
  folder says so when the person opens it, by the same rule the backup
  follows, so nobody expects to find those files in its snapshots. A plan
  over other folders says nothing of them.

  Scenario: A plan over a folder that holds the data folder names what its backups leave out
    Given Ladderback's data folder is "/Users/demo/Library/Application Support/Ladderback"
    And the plan "home" has the sources "/Users/demo"
    When the person opens the plan "home"
    Then the plan says its backups leave out the key files and the live database

  Scenario: A plan over other folders says nothing of what its backups leave out
    Given Ladderback's data folder is "/Users/demo/Library/Application Support/Ladderback"
    And the plan "home" has the sources "/Users/demo/Pictures" and "/Users/demo/Documents"
    When the person opens the plan "home"
    Then the plan says nothing of the key files or the live database

  @ui
  Scenario: The form of a plan over the data folder names the files its backups leave out
    Given a demo plan "demo-home" with a scratch repository, and a plan "demo-data" over the folder that holds Ladderback's data folder
    When I open the address "/plans"
    And I skip to the content
    And I press Tab until focus is on the button "Change demo-home"
    And I press Enter
    Then focus is on the heading "Change the plan demo-home"
    And the page shows no information alert containing "leaves out"
    And the form's group "What to back up" has no description
    When I press Tab until focus is on the button "Close without saving"
    And I press Enter
    Then focus is on the button "Change demo-home"
    When I press Tab until focus is on the button "Change demo-data"
    And I press Enter
    Then focus is on the heading "Change the plan demo-data"
    And the page shows an information alert containing "Every backup of this plan leaves out the key files hub-key, hub-tls-key, hub-recovery-seed, machine-key and agent-key, and each file whose name starts with one of theirs."
    And the page shows an information alert containing "It leaves out the live database too, ladderback.db, ladderback.db-wal, ladderback.db-shm and ladderback.db-journal, and each file whose name starts with ladderback.db.daily-new, where the copy is written."
    And the form's group "What to back up" is described as saying "In their place it holds a fresh copy of the database, ladderback.db.daily, or the last daily copy when a fresh one can't be taken, unless the plan's own settings leave that file out."
    And the page has no accessibility violations

  @ui
  Scenario: The form of a plan changed since the page opened says what its backups leave out now
    Given a demo plan "demo-home" with a scratch repository
    When I open the address "/plans"
    And I skip to the content
    Then the table "Plans" has a row "demo-home" that shows "demo"
    When the configuration file is changed so the plan "demo-home" backs up the folder that holds Ladderback's data folder
    And I press Tab until focus is on the button "Change demo-home"
    And I press Enter
    Then focus is on the heading "Change the plan demo-home"
    And the page shows an information alert containing "Every backup of this plan leaves out the key files"

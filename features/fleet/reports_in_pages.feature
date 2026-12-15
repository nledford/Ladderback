Feature: A machine reports every repository to its hub, in pages
  A machine's report of its repositories goes to a hub that reads pages
  as up to 8 pages, each filled while its frame fits, the repositories it
  maintains itself first, each by ID; the hub answers with its grants in
  pages too. Neither side acts on a report or an answer until every page
  is in, so a connection that ends between pages grants and withdraws no
  lease (I1). A hub before pages lists none in its `Welcome`, and is sent
  one page of at most 9 repositories, as before. A repository past the
  last page is left out of the report, and its standing says so
  (technical design §7.2, §7.3; #2213).

  Background:
    Given a machine paired with a hub that approved it

  Scenario: Nine repositories a machine maintains fit one page
    Given the machine asks to maintain 9 repositories
    When the machine's sync reports its repositories
    Then its report went in 1 page
    And the machine holds a lease on each of the first 9 repositories it asks to maintain, by ID

  Scenario: Ten repositories a machine maintains are granted across two pages
    Given the machine asks to maintain 10 repositories
    When the machine's sync reports its repositories
    Then its report went in 2 pages
    And the machine holds a lease on each of the first 10 repositories it asks to maintain, by ID

  Scenario: At the most 8 pages name, every repository is granted, and one more is left out and named
    Given the machine asks to maintain 73 repositories
    When the machine's sync reports its repositories
    Then its report went in 8 pages
    And the machine holds a lease on each of the first 72 repositories it asks to maintain, by ID
    And the maintenance standing of the 73rd repository it asks to maintain, by ID, is left out of its report

  Scenario: A repository given to the hub past the last page says it is left out
    Given the machine asks to maintain 72 repositories and gives 1 other, of a lower ID, to the hub
    When the machine's sync reports its repositories
    Then the machine holds a lease on each of the first 72 repositories it asks to maintain, by ID
    And the maintenance standing of the repository the machine gives the hub is not its own, and left out of its report

  Scenario: A report whose connection ends before its last page changes no lease
    Given the machine asks to maintain 10 repositories
    And the machine's connection ends once the hub has the first page of its report
    When the machine's sync reports its repositories
    Then the hub had 1 page of its report
    And the hub holds no lease on any repository the machine asks to maintain
    And the machine holds no lease

  Scenario: A page of the hub's grants lost changes no lease on the machine
    Given the machine asks to maintain 30 repositories
    And the hub's second page of grants is lost with the connection
    When the machine's sync reports its repositories
    Then the machine got 1 page of the hub's grants
    And the machine holds no lease
    And the hub holds a lease on each repository the machine asks to maintain, which the machine never took

  Scenario: A hub before pages is sent one page, and its answer is taken
    Given the machine asks to maintain 10 repositories
    And the hub runs a build before pages
    When the machine's sync reports its repositories
    Then its report went in 1 page, naming no page
    And the machine holds a lease on each of the first 9 repositories it asks to maintain, by ID
    And the maintenance standing of the 10th repository it asks to maintain, by ID, is left out of its report

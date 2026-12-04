@ui
Feature: An operation's page and its run's log
  Each row of the Operations table names its operation with a link to the
  operation's own page, `/operations/{id}` (§16, decision 204, point 3). The
  page's heading is the operation's name, and it takes focus as the page
  arrives; its title names the operation; a link leads back to Operations.
  Its Log section lists the lines the run wrote to the daemon's log, newest
  first, masked as the log masks them, a page at a time, and says when the
  run's oldest lines were let go and when all of them are gone. An address
  that names no operation the history knows is a page not found.

  Background:
    Given the daemon reports a finished backup of "demo-home" whose run wrote:
      | at                       | level | source             | message                          |
      | 2026-11-09T10:00:01.000Z | info  | ladderback         | operation demo-home started      |
      | 2026-11-09T10:02:00.000Z | warn  | ladderback::worker | demo-home: a file changed        |
      | 2026-11-09T10:05:00.000Z | info  | ladderback         | operation demo-home ended: done  |

  Scenario: The operation's name in its row is a link that Tab reaches, and Enter opens its page with focus on its heading
    When I open the address "/operations"
    And I skip to the content
    And I press Tab until focus is on the link "demo-home"
    And I press Enter
    Then focus is on the main heading "demo-home"
    And the page is titled after the operation: "demo-home – Ladderback"
    And the table "Log" lists, from the top, the messages:
      | operation demo-home ended: done |
      | demo-home: a file changed       |
      | operation demo-home started     |
    And the page has no accessibility violations

  Scenario: Older lines come a page at a time, and focus goes to the Log heading when the last page takes the button away
    Given the daemon answers a run's log 2 lines a page
    When I open the address "/operations"
    And I skip to the content
    And I press Tab until focus is on the link "demo-home"
    And I press Enter
    Then the table "Log" lists, from the top, the messages:
      | operation demo-home ended: done |
      | demo-home: a file changed       |
    When I press Tab until focus is on the button "Show older lines"
    And I press Enter
    Then the table "Log" lists, from the top, the messages:
      | operation demo-home ended: done |
      | demo-home: a file changed       |
      | operation demo-home started     |
    And focus is on the heading "Log"
    And the page offers no button "Show older lines"
    And the page has no accessibility violations

  Scenario: While older pages remain, Show older lines keeps focus and says how many lines it added
    Given the daemon answers a run's log 1 lines a page
    When I open the address "/operations"
    And I skip to the content
    And I press Tab until focus is on the link "demo-home"
    And I press Enter
    Then the table "Log" lists, from the top, the messages:
      | operation demo-home ended: done |
    When I press Tab until focus is on the button "Show older lines"
    And I press Enter
    Then the table "Log" lists, from the top, the messages:
      | operation demo-home ended: done |
      | demo-home: a file changed       |
    And focus is on the button "Show older lines"
    And the polite region reads "One older line shown."
    And the page has no accessibility violations

  Scenario: Show older lines asked again after a refusal adds the lines, and the refusal goes
    Given the daemon answers a run's log 1 lines a page
    When I open the address "/operations"
    And I skip to the content
    And I press Tab until focus is on the link "demo-home"
    And I press Enter
    Then the table "Log" lists, from the top, the messages:
      | operation demo-home ended: done |
    When the daemon can't read the run's log for its next read of it
    And I press Tab until focus is on the button "Show older lines"
    And I press Enter
    Then the page says "An unexpected error occurred."
    And focus is on the button "Show older lines"
    When I press Enter
    Then the table "Log" lists, from the top, the messages:
      | operation demo-home ended: done |
      | demo-home: a file changed       |
    And the page no longer says "An unexpected error occurred."

  # Focus goes to the Log heading only from the button the last page takes
  # away: a reader who moved on while it came keeps their place.
  Scenario: Focus the reader moved while the last older lines came stays where they moved it
    Given the daemon answers a run's log 2 lines a page
    When I open the address "/operations"
    And I skip to the content
    And I press Tab until focus is on the link "demo-home"
    And I press Enter
    Then the table "Log" lists, from the top, the messages:
      | operation demo-home ended: done |
      | demo-home: a file changed       |
    When the daemon holds back its answer to the page's next read of the run's log
    And I press Tab until focus is on the button "Show older lines"
    And I press Enter
    And I press Tab until focus is on the link "Back to the operations"
    And the daemon answers the read of the run's log it held back
    Then the table "Log" lists, from the top, the messages:
      | operation demo-home ended: done |
      | demo-home: a file changed       |
      | operation demo-home started     |
    And the page offers no button "Show older lines"
    And focus stays on the link "Back to the operations"

  Scenario: The page says how many of the run's oldest lines were let go
    Given the run of "demo-home" let go of its 12 oldest lines
    When I open the address "/operations"
    And I skip to the content
    And I press Tab until focus is on the link "demo-home"
    And I press Enter
    Then the page says "The run's 12 oldest lines were let go, to keep within the limit of 5,000 lines a run."
    And the page has no accessibility violations

  Scenario: The page says how many lines the run lost while the log was busy, apart from those let go
    Given the run of "demo-home" let go of its 12 oldest lines
    And the run of "demo-home" lost 3 more lines while the log was busy
    When I open the address "/operations"
    And I skip to the content
    And I press Tab until focus is on the link "demo-home"
    And I press Enter
    Then the page says "The run's 12 oldest lines were let go, to keep within the limit of 5,000 lines a run."
    And the page says "3 more lines the run wrote were lost while the log was too busy to keep them."
    And the page has no accessibility violations

  Scenario: A log the daemon can't read says so, and says nothing of the run's lines
    Given the daemon can't read the runs' logs
    When I open the address "/operations"
    And I skip to the content
    And I press Tab until focus is on the link "demo-home"
    And I press Enter
    Then the page says "An unexpected error occurred."
    And the page no longer says "This run wrote no line to the log."
    And the page offers no button "Show older lines"
    And the page has no accessibility violations

  # The events stream is held closed until the page has said it can't reach
  # the daemon: its opening would have the page read again at once.
  Scenario: A first read of the run's log that reached no daemon is read again when the daemon answers
    Given the daemon gives no answer to the page's first read of the run's log
    And the daemon holds back the opening of the page's events stream
    When I open the address "/operations/018f0000-0000-7000-8000-000000000001"
    Then the page says "The daemon that serves this page is not answering. It comes back on its own."
    And the page no longer says "This run wrote no line to the log."
    When the daemon opens the events stream it held back
    Then the table "Log" lists, from the top, the messages:
      | operation demo-home ended: done |
      | demo-home: a file changed       |
      | operation demo-home started     |
    And the page no longer says "The daemon that serves this page is not answering. It comes back on its own."

  Scenario: A first read of the operation that reached no daemon is read again when the daemon answers
    Given the daemon gives no answer to the page's first read of the operation
    And the daemon holds back the opening of the page's events stream
    When I open the address "/operations/018f0000-0000-7000-8000-000000000001"
    Then the page shows the heading "Cannot reach Ladderback"
    When the daemon opens the events stream it held back
    Then the page shows the heading "demo-home"
    And the table "Log" lists, from the top, the messages:
      | operation demo-home ended: done |
      | demo-home: a file changed       |
      | operation demo-home started     |

  # The stream's opening came while the read was still out, so it found
  # nothing to read again: the read's failure asks once more itself.
  Scenario: A first read of the operation that fails after the events stream opened is read again
    Given the daemon holds back its answer to the page's next read of the operation
    And the daemon holds back the opening of the page's events stream
    When I open the address "/operations/018f0000-0000-7000-8000-000000000001"
    And the page waits for its read of the operation the daemon holds back
    And the daemon opens the events stream it held back
    And the page has seen its events stream open
    And the daemon gives no answer to the read of the operation it held back
    Then the page shows the heading "demo-home"
    And the table "Log" lists, from the top, the messages:
      | operation demo-home ended: done |
      | demo-home: a file changed       |
      | operation demo-home started     |

  Scenario: A first read of the run's log that fails after the events stream opened is read again
    Given the daemon holds back its answer to the page's next read of the run's log
    And the daemon holds back the opening of the page's events stream
    When I open the address "/operations/018f0000-0000-7000-8000-000000000001"
    And the page waits for its read of the run's log the daemon holds back
    And the daemon opens the events stream it held back
    And the page has seen its events stream open
    And the daemon gives no answer to the read of the run's log it held back
    Then the table "Log" lists, from the top, the messages:
      | operation demo-home ended: done |
      | demo-home: a file changed       |
      | operation demo-home started     |
    And the page no longer says "The daemon that serves this page is not answering. It comes back on its own."

  Scenario: An operation's address with a trailing slash is the operation's page, titled after it
    When I open the address "/operations/018f0000-0000-7000-8000-000000000001/"
    Then the page shows the heading "demo-home"
    And the page is titled after the operation: "demo-home – Ladderback"

  Scenario: The page says when every line of the run is gone
    Given every line of the run of "demo-home" is gone
    When I open the address "/operations"
    And I skip to the content
    And I press Tab until focus is on the link "demo-home"
    And I press Enter
    Then the page says "This run's lines are gone: a run's lines are kept for 30 days after it ends, and the oldest runs' lines go first when the logs of all runs pass 50 MB."
    And the page has no accessibility violations

  Scenario Outline: In a pseudolocale, every text of the page but the run's own lines is transformed
    When I open the address "/operations/018f0000-0000-7000-8000-000000000001?locale=<locale>"
    Then the page's one table has 3 rows
    And every visible text but the data of the tables and lists is transformed
    And the page title is transformed

    Examples:
      | locale |
      | en-XA  |
      | ar-XB  |

  Scenario: The link back to Operations moves focus to that page's heading
    When I open the address "/operations"
    And I skip to the content
    And I press Tab until focus is on the link "demo-home"
    And I press Enter
    And I press Tab until focus is on the link "Back to the operations"
    And I press Enter
    Then focus is on the main heading "Operations"

  Scenario: An address that names no operation the history knows is a page not found
    When I open the address "/operations/018f0000-0000-7000-8000-00000000ffff"
    Then the page says "There is nothing at this address."
    And the page is titled "Page not found – Ladderback"
    And the page has no accessibility violations

@ui
Feature: The time text
  An instant as a person asks of it "is this recent?": its age against the
  clock its page keeps, in whole minutes, hours or days, never seconds ("2
  days ago", "in 40 minutes"), the instant itself kept in a time element a
  machine can read. An instant that can't be read stands as it came, with no
  time element, never a blank. Nothing in it is a stop for Tab (#1882). The
  hub's dashboard moves its clock on and pauses it
  (features/ui/hub_dashboard.feature).

  Scenario: Each time reads as its age against the clock it is given, its instant in its time element
    When I open the "Time text" demo
    Then the "Time text" demo shows these times, in order:
      | reads                 | instant              |
      | 2 days ago            | 2026-11-19T08:00:00Z |
      | 3 hours ago           | 2026-11-21T05:00:00Z |
      | just now              | 2026-11-21T07:59:50Z |
      | in 40 minutes         | 2026-11-21T08:40:00Z |
      | in less than a minute | 2026-11-21T08:00:20Z |
      | 1 day ago             | 2026-11-20T08:00:00Z |
      | 2026-11-31T08:00:00Z  |                      |

  Scenario: Tab never stops in a time
    When I open the "Time text" demo
    And I press Tab
    Then focus has passed the "Time text" demo without stopping in it

  Scenario: On a small screen with larger text, the times wrap inside the page
    Given a viewport of 320 by 256 pixels
    And the reader sets the text size to 200 percent
    When I open the "Time text" demo
    Then the page doesn't scroll sideways

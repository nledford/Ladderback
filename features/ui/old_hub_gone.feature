@ui
Feature: A machine whose person said its old hub is gone says so on the next hub's page
  A machine that left its hub holds off maintenance until every lease that
  hub could have granted has run out. Its person can end that hold at the
  machine's terminal, saying that hub is gone for good and that no other
  machine still maintains under its leases (#2078). The machine tells the
  next hub it pairs with, and on that hub Settings → Machines says so in a
  note under the machine's row for up to 7 days and an hour: who said it,
  when, the old hub's fingerprint and when the hold would have run out, as
  far as the machine could say them, each time by the machine's clock. It
  is the person's word, not proof, and the note says whose it is.

  While the hold still runs, the machine tells the next hub how long, and
  that hub maintains nothing the machine has used until it ends. Its
  Settings → Machines says so in the same place, under the machine's row,
  with when the hold ends by the hub's own clock.

  Scenario Outline: A <standing> machine whose person said its old hub is gone says so on its row, reached by keyboard alone
    Given a hub with sign-in off
    And the browser is in the time zone "UTC"
    And a machine named "demo-laptop" <is listed> on the hub
    And the person at "demo-laptop" said on "2026-11-01T12:00:00Z" that its previous hub "K7QX-2M4P-9RTV-HC3W-8NJD" is gone, ending a hold until "2026-11-08T13:00:00Z"
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "<button> demo-laptop"
    Then the row of "demo-laptop" in the table "<table>" reads "demo-laptop says its person said on Nov 1, 2026, 12:00 PM that its previous hub, K7QX-2M4P-9RTV-HC3W-8NJD, is gone for good and that no other machine still maintains under that hub's leases, which ended a hold that would have run until Nov 8, 2026, 1:00 PM. Both times are by demo-laptop's clock."
    And the page has no accessibility violations

    Examples:
      | standing | is listed          | button  | table                |
      | waiting  | waits for approval | Approve | Waiting for approval |
      | approved | is approved        | Remove  | Approved machines    |

  Scenario: A machine that could name neither its old hub nor its hold's end says what it could
    Given a hub with sign-in off
    And the browser is in the time zone "UTC"
    And a machine named "demo-laptop" is approved on the hub
    And a machine named "demo-desktop" is approved on the hub
    And the person at "demo-laptop" said on "2026-11-01T12:00:00Z" that a hold that couldn't be read is gone
    When I open the address "/settings#machines"
    Then the row of "demo-laptop" in the table "Approved machines" reads "demo-laptop says its person said on Nov 1, 2026, 12:00 PM that its previous hub is gone for good and that no other machine still maintains under that hub's leases, which ended a hold after leaving that couldn't be read. The time is by demo-laptop's clock."
    And the row of "demo-desktop" in the table "Approved machines" says nothing of an old hub

  Scenario: An open Machines page learns that a machine's person said its old hub is gone, and says so politely
    Given a hub with sign-in off
    And the browser is in the time zone "UTC"
    And a machine named "demo-laptop" is approved on the hub
    And the hub can hear what each machine's person says of its old hub
    When I open the address "/settings#machines"
    Then the row of "demo-laptop" in the table "Approved machines" says nothing of an old hub
    When the hub hears that the person at "demo-laptop" said on "2026-11-01T12:00:00Z" that a hold that couldn't be read is gone
    Then the row of "demo-laptop" in the table "Approved machines" reads "demo-laptop says its person said on Nov 1, 2026, 12:00 PM that its previous hub is gone for good"
    And the polite region comes to contain "demo-laptop says its person said on Nov 1, 2026, 12:00 PM that its previous hub is gone for good"

  Scenario: An open Machines page stops showing the note when the hub stops showing it
    Given a hub with sign-in off
    And the browser is in the time zone "UTC"
    And the page's clock can be moved on
    And a machine named "demo-laptop" is approved on the hub
    And the person at "demo-laptop" said on "2026-11-01T12:00:00Z" that a hold that couldn't be read is gone, which the hub shows for 600 seconds more
    When I open the address "/settings#machines"
    Then the row of "demo-laptop" in the table "Approved machines" reads "demo-laptop says its person said on Nov 1, 2026, 12:00 PM that its previous hub is gone for good"
    When the page's clock stands still until a step moves it on
    And the hub no longer shows what the person at "demo-laptop" said
    And the page's clock moves on 590 seconds
    Then the row of "demo-laptop" in the table "Approved machines" reads "demo-laptop says its person said on Nov 1, 2026, 12:00 PM that its previous hub is gone for good"
    When the page's clock moves on 20 seconds
    Then the row of "demo-laptop" in the table "Approved machines" says nothing of an old hub

  Scenario Outline: A <standing> machine held after leaving its previous hub says until when on its row, reached by keyboard alone
    Given a hub with sign-in off
    And the browser is in the time zone "UTC"
    And a machine named "demo-laptop" <is listed> on the hub
    And the hub holds "demo-laptop" after leaving its previous hub until "2026-11-08T13:00:00Z"
    When I open the address "/settings#machines"
    And I skip to the content
    And I press Tab until focus is on the button "<button> demo-laptop"
    Then the row of "demo-laptop" in the table "<table>" reads "demo-laptop left its previous hub and is held after leaving until Nov 8, 2026, 1:00 PM, as that hub's other machines may still maintain under its leases. Until then, this hub doesn't maintain a repository that demo-laptop's reports to it have named, nor any while demo-laptop is approved and hasn't reported to it yet. The time is by this hub's clock."
    And the page has no accessibility violations

    Examples:
      | standing | is listed          | button  | table                |
      | waiting  | waits for approval | Approve | Waiting for approval |
      | approved | is approved        | Remove  | Approved machines    |

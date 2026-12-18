Feature: A paired machine says why it doesn't maintain a repository it asks to
  A paired machine maintains a repository only while it holds a live lease
  on it from its hub (technical design §7.3, I1). Its maintenance standing
  on each repository it keeps says whether it maintains it now, and, when
  it asks to and may not, why: the hub holds the machine pending, hasn't
  granted a lease yet, refused the claim because another machine maintains
  or uses the repository, put off its answer, or the machine's lease ran
  out, its entry records no repository ID, listing the repository fails,
  or its report to the hub left it out: a report to a hub before pages
  names at most 9 repositories, those the machine maintains itself
  first, each by ID (a hub that reads pages takes more, `fleet/reports_in_pages.feature`).
  When the hub refuses a claim the machine tells its notification rules,
  once, with `repo.claim_rejected`, naming the machine that holds the
  lease (§16, decision 210). The hub tells its own rules of each
  refused claim once too, naming the machine that made it, and its
  dashboard lists each machine's refused claims, naming the machine that
  holds the lease; a repository goes by the hub's own alias for it, else
  its short ID. The hub keeps the lease of a machine it removed until it
  runs out, as that machine may still be maintaining the repository.

  Background:
    Given a hub that approved the machines "laptop" and "nas"

  Scenario: A machine that holds a live lease maintains the repository
    Given "laptop" asks to maintain "photos"
    When "laptop" claims the repository "photos" and hears the hub's grants
    Then the maintenance standing of "photos" on "laptop" is maintaining

  Scenario: A repository the machine doesn't ask to maintain isn't its own
    Given "laptop" keeps "photos" without maintaining it
    Then the maintenance standing of "photos" on "laptop" is not its own

  Scenario: A claim another machine's lease holds is refused, naming that machine
    Given "nas" claims the repository "photos" and hears the hub's grants
    And "laptop" asks to maintain "photos"
    When "laptop" claims the repository "photos" and hears the hub's grants
    Then the maintenance standing of "photos" on "laptop" is refused because "nas" maintains it

  Scenario: A claim of a repository another machine uses is refused naming no machine
    Given "laptop" asks to maintain "photos"
    When "laptop" claims the repository "photos", which holds another machine's snapshots, and hears the hub's answer
    Then the maintenance standing of "photos" on "laptop" is refused because another machine uses it

  Scenario: A machine that heard no grant yet waits for one
    Given "laptop" asks to maintain "photos"
    And "laptop" is paired with the hub and has heard no grant from it
    Then the maintenance standing of "photos" on "laptop" is awaiting a grant

  Scenario: A machine the hub holds pending waits for its approval
    Given "laptop" asks to maintain "photos"
    And "laptop" heard that the hub holds it pending
    Then the maintenance standing of "photos" on "laptop" is awaiting approval

  Scenario: A lease that ran out says so
    Given "laptop" asks to maintain "photos"
    And "laptop" claims the repository "photos" and hears the hub's grants
    And "laptop" can't reach the hub any more
    When 9 days pass on the hub
    Then the maintenance standing of "photos" on "laptop" is a lease that ran out

  Scenario: A failing listing is named before the refusal it causes
    Given "nas" claims the repository "photos" and hears the hub's grants
    And "laptop" asks to maintain "photos"
    And listing "photos" on "laptop" has failed since now
    When "laptop" claims the repository "photos" and hears the hub's grants
    Then the maintenance standing of "photos" on "laptop" is a listing failing since now

  Scenario: A report to a hub before pages names the repositories a machine maintains itself first
    Given "laptop" asks to maintain 9 repositories and gives 3 others, of lower IDs, to the hub
    When "laptop" reports its repositories to a hub before pages and hears its grants
    Then "laptop" maintains the first 9 repositories it asks to maintain, by ID

  Scenario: A repository past the most a report to a hub before pages names is left out, and its standing says so
    Given "laptop" asks to maintain 10 repositories and gives 3 others, of lower IDs, to the hub
    When "laptop" reports its repositories to a hub before pages and hears its grants
    Then "laptop" maintains the first 9 repositories it asks to maintain, by ID
    And the maintenance standing of the repository "laptop" asks to maintain 10th by ID is left out of its report

  # Claims come first, so a repository given to the hub is the one left
  # out; the hub doesn't know the machine uses it, and the standing says so
  # (#2211, decision 156).
  Scenario: A repository given to the hub past the most a report to a hub before pages names is left out, and its standing says so
    Given "laptop" asks to maintain 9 repositories and gives 3 others, of lower IDs, to the hub
    When "laptop" reports its repositories to a hub before pages and hears its grants
    Then "laptop" maintains the first 9 repositories it asks to maintain, by ID
    And the maintenance standing of the first repository by ID that "laptop" gives the hub is not its own, and left out of its report

  Scenario: A refusal is told once, naming the machine that holds the lease
    Given "nas" claims the repository "photos" and hears the hub's grants
    And "laptop" asks to maintain "photos", with a rule that sends "repo.claim_rejected" to the webhook channel "ops"
    When "laptop" claims the repository "photos" and hears the hub's grants
    Then "ops" was sent "repo.claim_rejected" for the repository "photos", held by "nas"
    When "laptop" claims the repository "photos" and hears the hub's grants
    And "laptop" restarts
    And "laptop" claims the repository "photos" and hears the hub's grants
    Then "ops" was sent "repo.claim_rejected" only once

  Scenario: A claim refused again after a grant is told again
    Given "nas" claims the repository "photos" and hears the hub's grants
    And "laptop" asks to maintain "photos", with a rule that sends "repo.claim_rejected" to the webhook channel "ops"
    And "laptop" claims the repository "photos" and hears the hub's grants
    When "nas" stops using "photos" and the hub acknowledges its release
    And "laptop" claims the repository "photos" and hears the hub's grants
    And "laptop" stops using "photos" and the hub acknowledges its release
    And "nas" claims the repository "photos" and hears the hub's grants
    And "laptop" claims the repository "photos" and hears the hub's grants
    Then "ops" was sent "repo.claim_rejected" 2 times

  Scenario: The hub tells a refused claim once, naming the machine that made it
    Given "nas" claims the repository "photos" and hears the hub's grants
    And the hub keeps "photos" and has a rule that sends "repo.claim_rejected" to the webhook channel "desk"
    And "laptop" asks to maintain "photos"
    When "laptop" claims the repository "photos" and hears the hub's grants
    And the hub watches its machines for refused claims
    And "laptop" claims the repository "photos" and hears the hub's grants
    And the hub starts again and watches its machines for refused claims
    Then the hub's channel "desk" was sent "repo.claim_rejected" once, for "laptop" on "photos", held by "nas"

  Scenario: The hub tells a claim refused again after a grant again
    Given "nas" claims the repository "photos" and hears the hub's grants
    And the hub keeps "photos" and has a rule that sends "repo.claim_rejected" to the webhook channel "desk"
    And "laptop" asks to maintain "photos"
    And "laptop" claims the repository "photos" and hears the hub's grants
    And the hub watches its machines for refused claims
    When "nas" stops using "photos" and the hub acknowledges its release
    And "laptop" claims the repository "photos" and hears the hub's grants
    And "laptop" stops using "photos" and the hub acknowledges its release
    And "nas" claims the repository "photos" and hears the hub's grants
    And "laptop" claims the repository "photos" and hears the hub's grants
    And the hub watches its machines for refused claims
    Then the hub's channel "desk" was sent "repo.claim_rejected" 2 times

  Scenario: A claim of a repository another machine uses isn't told again when the hub starts again
    Given "laptop" asks to maintain "photos"
    And "nas" reported the repository "photos" without claiming it
    And the hub keeps "photos" and has a rule that sends "repo.claim_rejected" to the webhook channel "desk"
    When "laptop" claims the repository "photos", which holds another machine's snapshots, and hears the hub's answer
    And the hub watches its machines for refused claims
    And the hub restarts
    And "laptop" claims the repository "photos", which holds another machine's snapshots, and hears the hub's answer
    And "nas" reports the repository "photos" without claiming it
    And "laptop" claims the repository "photos", which holds another machine's snapshots, and hears the hub's answer
    And the hub watches its machines for refused claims
    Then the hub's channel "desk" was sent "repo.claim_rejected" once

  Scenario: The hub's dashboard lists a machine's claim it refused, naming the machine that holds it
    Given "nas" claims the repository "photos" and hears the hub's grants
    And the hub keeps "photos"
    And "laptop" asks to maintain "photos"
    When "laptop" claims the repository "photos" and hears the hub's grants
    Then the hub's dashboard lists the claim of "laptop" on "photos" refused, held by "nas"
    And the hub's dashboard lists no refused claim of "nas"

  Scenario: The hub's dashboard names a repository it keeps no entry for by its short ID, and says when another machine uses it
    Given "laptop" asks to maintain "photos"
    And "nas" reported the repository "photos" without claiming it
    When "laptop" claims the repository "photos", which holds another machine's snapshots, and hears the hub's answer
    Then the hub's dashboard lists the claim of "laptop" on the short ID of "photos" refused, as another machine uses it

  Scenario: A claim the hub grants later leaves the hub's dashboard
    Given "nas" claims the repository "photos" and hears the hub's grants
    And the hub keeps "photos"
    And "laptop" asks to maintain "photos"
    When "laptop" claims the repository "photos" and hears the hub's grants
    Then the hub's dashboard lists the claim of "laptop" on "photos" refused, held by "nas"
    When "nas" stops using "photos" and the hub acknowledges its release
    And "laptop" claims the repository "photos" and hears the hub's grants
    Then the hub's dashboard lists no refused claim of "laptop"

  Scenario: A claim refused by a machine removed since says that machine holds the lease until it runs out
    Given "nas" claims the repository "photos" and hears the hub's grants
    And "laptop" asks to maintain "photos"
    And "laptop" claims the repository "photos" and hears the hub's grants
    When "nas" is removed from the hub
    And "laptop" claims the repository "photos" and hears the hub's grants
    Then the hub's dashboard lists the claim of "laptop" on the short ID of "photos" refused, held by a removed machine until the end of the lease of "nas"
    When the lease "nas" held on "photos" runs out
    And "laptop" claims the repository "photos" and hears the hub's grants
    Then the hub's dashboard lists no refused claim of "laptop"

Feature: The hub gives each repository at most one maintenance owner
  Among the machines paired to a hub, each repository, known by its rustic
  repository ID, has at most one maintenance owner (I1, technical design
  §7.3). A machine claims a repository by reporting it with the request
  `local`. The hub grants the first claim a lease of 7 days, numbered by an
  epoch that only rises, and renews it each time its holder reports the
  repository again and proves, with the hub-signed record of its grant, that
  it still holds that lease. Another machine's claim is refused while the lease
  holds. A lease nobody renews runs out, and an hour later the hub may grant
  the repository to another machine, so a holder whose clock drifted a
  little has stopped first. A lease moves sooner only when its holder
  releases it. A machine maintains only a repository no other machine uses:
  once a second machine reports it, the holder's lease isn't renewed, and
  nobody maintains it until a person makes the hub its owner. Every time is
  the hub's. A machine waiting for approval is granted nothing and keeps no
  other machine from a lease (§16, decision 120, "What pending means").

  A paired machine maintains a repository (a forget, a prune, a check or an
  adoption) only while it holds the hub's lease on it, and judges when the
  lease runs out on the hub's time, which each grant carries, never on its
  own clock. A paired machine that holds no lease, because the hub hasn't
  granted one yet or can't be reached, maintains nothing and says why; its
  backups and previews run all the same. A machine that isn't paired
  maintains what it asks for, as before. A machine that lost its hub and
  pairs with a new one forgets the leases and the highest grants the old
  hub gave it, whose epochs the new hub's don't follow; one that pairs
  again with the hub it pins keeps them.

  After any start, a restart or a restore of its database from a backup,
  the hub moves no repository to a new owner until every machine that used
  it has reported since the start, or 7 days and an hour have passed since
  the start, counted on a clock that a change of the hub's own time doesn't
  move (§16, decisions 137 and 157). Nor does it grant any repository to a
  first owner while a machine it had approved before the start hasn't
  reported since: that machine may hold a lease the hub granted after its
  last backup, or just before a power cut took the grant back (decision
  178). A holder that proves its lease is renewed all the while.

  A hub restored from a backup can't see a lease it granted after the
  backup until its holder reports it. Each machine reports, with each
  repository, the highest epoch it was granted there, with the hub key's
  signature of that grant as its proof. A proved epoch above the hub's own
  count puts the hub in recovery mode: it grants and renews no lease, so
  the machine that holds one keeps maintaining until it runs out, until a
  person confirms on the hub that the old hub is stopped or gone. The hub
  then counts from the highest epoch proved, and gives each lease still
  held back to its holder. An epoch without the signature of a key of the
  hub's own chain doesn't count.

  A hub recovered with its recovery seed signs with a new key, and still
  takes a grant its key before the recovery signed as proof, for 7 days
  and an hour after the recovery, so each holder keeps renewing its lease
  (decision 194); after that, such a grant proves nothing, as a leaked
  key's shouldn't. Its recovery outranks such a grant, a leaked key's
  included: one reported above its count puts it in no recovery mode. A
  grant any other key signed proves nothing, as before. A hub whose key
  was lost at its first recovery doesn't know the key it replaced, so its
  holders prove nothing and wait out their leases.

  A hub that starts on another computer than the one its data folder
  records, as a copy of it does, is in recovery mode whatever its machines
  report, and a person's confirmation doesn't end it there: only the
  recovery with the seed does, which records this computer's identifier,
  so the hub's next start on it grants again (decision 137).

  A hub recovered onto an empty data folder can't see a lease the old hub
  granted, so for 7 days and an hour after the recovery, counted on its
  monotonic time while it runs, it grants no lease and maintains nothing of
  its own: every lease the old hub granted has run out by then. Neither its
  start window, nor every machine reporting, nor a person's confirmation
  ends this recovery hold early, and a hold file it can't read holds every
  grant until a person mends the file and restarts the hub (decision 185).
  Once the hold has run, the hub's own maintenance is no longer held, but
  the hub doesn't yet compare it with the leases it granted (#2027).

  A machine also tells the hub, with each repository it reports, whether
  the repository holds a snapshot another machine's agent made in the last
  30 days, as the machine's last listing of it showed, judged on the
  machine's clock at each report: the hub then grants the machine nothing,
  even when no other paired machine reports the repository. Before each
  sync with the hub, the machine lists each repository it asks to
  maintain that it hasn't listed in the last day, once; a listing older
  than a day, or none, may miss one, so until a listing succeeds the
  machine says it holds one. After a listing fails, the machine waits 5
  minutes before it lists the repository again, then twice as long after
  each failure, but never more than 6 hours, until a listing succeeds
  (#2217). The history of the machine's earlier
  installation counts as another machine's until it is adopted into a plan
  of this one (§16, decisions 62 and 156).

  Background:
    Given a hub that approved the machines "laptop" and "nas"

  Scenario: The first claim for a repository is granted a lease of 7 days
    When "laptop" claims the repository "photos"
    Then "laptop" holds the lease on "photos" at epoch 1, for 7 days from now

  Scenario: Two machines claim one repository at once, and only one is granted it
    When "laptop" and "nas" claim the repository "photos" at the same moment
    Then exactly one of them holds the lease on "photos"
    And the other's claim was refused because that one holds the lease

  Scenario: The holder's report renews its lease
    Given "laptop" holds the lease on "photos"
    When 3 days pass on the hub
    And "laptop" claims the repository "photos"
    Then "laptop" holds the lease on "photos" at epoch 1, for 7 days from now

  Scenario: An owner that disappears loses the lease an hour after it runs out
    Given "laptop" holds the lease on "photos"
    And "laptop" can't reach the hub any more
    When 7 days pass on the hub
    And "nas" claims the repository "photos"
    Then the claim of "nas" was refused because "laptop" holds the lease
    When 1 hour passes on the hub
    And "nas" claims the repository "photos"
    Then "nas" holds the lease on "photos" at epoch 2, for 7 days from now

  Scenario: A hub clock set back never shortens a lease
    Given "laptop" holds the lease on "photos"
    When the hub's clock is set back 2 days
    And "laptop" claims the repository "photos"
    Then the lease of "laptop" on "photos" still runs out 7 days after it was granted

  Scenario: A machine that maintained a repository on its own joins a hub where another holds it
    Given "laptop" holds the lease on "photos"
    And the hub approved the machine "desktop"
    When "desktop" claims the repository "photos"
    Then the claim of "desktop" was refused because "laptop" holds the lease
    When "laptop" claims the repository "photos"
    Then the lease of "laptop" on "photos" wasn't renewed, because another machine uses the repository
    When 7 days and 1 hour pass while "laptop" and "desktop" keep claiming "photos"
    Then nobody holds the lease on "photos"
    And the claim of "desktop" was refused because another machine uses the repository

  Scenario: A repository that holds another machine's snapshots is granted to nobody
    When "laptop" claims the repository "photos", which holds another machine's snapshots
    Then the claim of "laptop" was refused because another machine uses the repository
    And nobody holds the lease on "photos"

  Scenario Outline: A machine tells the hub of another machine's recent snapshots, and is refused the repository
    Given "laptop" asks to maintain the repository "photos"
    And "laptop" listed "photos", which holds <snapshots>
    When "laptop" reports the repositories it uses
    Then "laptop" told the hub that "photos" holds another machine's snapshots
    And the claim of "laptop" was refused because another machine uses the repository
    And nobody holds the lease on "photos"

    Examples:
      | snapshots                                                     |
      | a snapshot another machine made 30 days ago                   |
      | the history its earlier installation made 3 days ago          |

  Scenario Outline: A machine whose repository holds no other machine's recent snapshots is granted it
    Given "laptop" asks to maintain the repository "photos"
    And "laptop" listed "photos", which holds <snapshots>
    When "laptop" reports the repositories it uses
    Then "laptop" told the hub that "photos" holds no other machine's snapshots
    And "laptop" holds the lease on "photos" at epoch 1, for 7 days from now

    Examples:
      | snapshots                                                              |
      | a snapshot another machine made 31 days ago                            |
      | only its own snapshots                                                 |
      | the history its earlier installation made 3 days ago, adopted since    |

  Scenario: Another machine's snapshot stops counting 30 days after it was made, without another listing
    Given "laptop" asks to maintain the repository "photos"
    And "laptop" listed "photos", which holds a snapshot another machine made 30 days ago
    When "laptop" reports the repositories it uses
    Then the claim of "laptop" was refused because another machine uses the repository
    When 1 hour passes on the hub
    And "laptop" reports the repositories it uses
    Then "laptop" holds the lease on "photos" at epoch 1, for 7 days from now

  Scenario: A machine that hasn't listed a repository since it started says it may hold another machine's snapshots
    Given "laptop" asks to maintain the repository "photos"
    When "laptop" reports the repositories it uses
    Then "laptop" told the hub that "photos" holds another machine's snapshots
    And the claim of "laptop" was refused because another machine uses the repository

  Scenario: A listing more than a day old no longer counts
    Given "laptop" asks to maintain the repository "photos"
    And "laptop" listed "photos", which holds only its own snapshots
    When 2 days pass on the hub
    And "laptop" reports the repositories it uses
    Then "laptop" told the hub that "photos" holds another machine's snapshots
    And the claim of "laptop" was refused because another machine uses the repository

  Scenario: A machine lists each repository it maintains before it syncs, and is granted one no other machine uses
    Given "laptop" asks to maintain the repository "photos"
    And "photos" holds only snapshots "laptop" made
    When "laptop" syncs with the hub
    Then "laptop" listed "photos" 1 time
    And "laptop" told the hub that "photos" holds no other machine's snapshots
    And "laptop" holds the lease on "photos" at epoch 1, for 7 days from now

  Scenario: A machine lists a repository again before a sync once its listing is more than a day old
    Given "laptop" asks to maintain the repository "photos"
    And "photos" holds only snapshots "laptop" made
    And "laptop" synced with the hub
    When another machine backs up to "photos"
    And "laptop" syncs with the hub
    Then "laptop" listed "photos" 1 time
    And "laptop" told the hub that "photos" holds no other machine's snapshots
    When 2 days pass on the hub
    And "laptop" syncs with the hub
    Then "laptop" listed "photos" 2 times
    And "laptop" told the hub that "photos" holds another machine's snapshots
    And the lease of "laptop" on "photos" wasn't renewed, because another machine uses the repository

  Scenario: A machine whose listing failed waits 5 minutes before it lists the repository again, then twice as long
    Given "laptop" asks to maintain the repository "photos"
    And listing "photos" on "laptop" fails
    And "laptop" synced with the hub
    When 4 minutes pass on the hub
    And "laptop" syncs with the hub
    Then "laptop" listed "photos" 1 time
    And "laptop" told the hub that "photos" holds another machine's snapshots
    And the claim of "laptop" was refused because another machine uses the repository
    When 5 minutes pass on the hub
    And "laptop" syncs with the hub
    Then "laptop" listed "photos" 2 times
    When 9 minutes pass on the hub
    And "laptop" syncs with the hub
    Then "laptop" listed "photos" 2 times
    When 2 minutes pass on the hub
    And "laptop" syncs with the hub
    Then "laptop" listed "photos" 3 times

  # The streak has reached its 6-hour wait when the person mends the
  # configuration; the next sync lists the repository at once, and the
  # claim stays refused until a listing succeeds (I1). Writing the same
  # password again changes nothing, so the machine waits on.
  Scenario: A machine lists a repository again at its next sync once the person changes its entry in the configuration
    Given "laptop" asks to maintain the repository "photos"
    And listing "photos" on "laptop" fails
    And "laptop" synced with the hub every 15 minutes for 1 day
    When 15 minutes pass on the hub
    And "laptop" syncs with the hub
    Then "laptop" listed "photos" 10 times
    When the person writes another password for "photos" into the configuration of "laptop"
    And "laptop" syncs with the hub
    Then "laptop" listed "photos" 11 times
    And "laptop" told the hub that "photos" holds another machine's snapshots
    And the claim of "laptop" was refused because another machine uses the repository
    When the person writes another password for "photos" into the configuration of "laptop"
    And listing "photos" on "laptop" succeeds again
    And "laptop" syncs with the hub
    Then "laptop" listed "photos" 11 times
    When 6 hours pass on the hub
    And "laptop" syncs with the hub
    Then "laptop" listed "photos" 12 times
    And "laptop" told the hub that "photos" holds no other machine's snapshots

  # Synced every 15 minutes, the failing listing runs at minutes 0, 15, 30,
  # 60, 105, 195, 360 and 690, then every 6 hours: at 1050, 1410, 1770,
  # 2130, 2490 and 2850, of the 2 days' 2880.
  Scenario: A machine whose listings keep failing still lists the repository every 6 hours
    Given "laptop" asks to maintain the repository "photos"
    And listing "photos" on "laptop" fails
    When "laptop" syncs with the hub every 15 minutes for 2 days
    Then "laptop" listed "photos" 14 times
    And "laptop" told the hub that "photos" holds another machine's snapshots

  Scenario: A lease moves sooner only when its holder releases it
    Given "laptop" holds the lease on "photos"
    When "laptop" stops using "photos"
    And "nas" claims the repository "photos"
    Then the claim of "nas" was refused because "laptop" holds the lease
    When "laptop" releases its lease on "photos" at epoch 1
    And "nas" claims the repository "photos"
    Then "nas" holds the lease on "photos" at epoch 2, for 7 days from now

  Scenario Outline: A release of a lease the machine doesn't hold changes nothing
    Given "laptop" holds the lease on "photos"
    When "<machine>" releases its lease on "photos" at epoch <epoch>
    Then the release was refused
    And "laptop" holds the lease on "photos" at epoch 1

    Examples:
      | machine | epoch |
      | nas     | 1     |
      | laptop  | 2     |

  Scenario: A machine waiting for approval is granted nothing and keeps nobody from a lease
    Given the machine "desktop" is waiting for the hub's approval
    When "desktop" claims the repository "photos"
    Then the hub decided nothing of the report of "desktop"
    When "laptop" claims the repository "photos"
    Then "laptop" holds the lease on "photos" at epoch 1, for 7 days from now

  Scenario: A machine the hub doesn't know is granted nothing
    Given the machine "desktop" isn't known to the hub
    When "desktop" claims the repository "photos"
    Then the hub decided nothing of the report of "desktop"
    And nobody holds the lease on "photos"

  Scenario: A paired machine the hub hasn't granted a lease maintains nothing
    Given "laptop" is paired with the hub and has heard no grant from it
    Then "laptop" may not maintain "photos", because it holds no lease on it

  Scenario: A machine that isn't paired maintains what it asks for
    Given "laptop" isn't paired with a hub
    Then "laptop" may maintain "photos"

  Scenario: A machine maintains a repository while the hub's lease holds
    When "laptop" claims the repository "photos" and hears the hub's grants
    Then "laptop" may maintain "photos"

  Scenario: A lease runs out on the hub's time, whatever the machine's clock says
    Given the clock of "laptop" runs 3 days behind the hub's
    And "laptop" claims the repository "photos" and hears the hub's grants
    And "laptop" can't reach the hub any more
    When 7 days pass on the hub
    Then "laptop" may not maintain "photos", because its lease ran out

  Scenario: Two paired machines never both maintain one repository, across a lost connection and skewed clocks
    Given the clock of "laptop" runs 3 days behind the hub's
    And the clock of "nas" runs 2 days ahead of the hub's
    And "laptop" claims the repository "photos" and hears the hub's grants
    And "laptop" can't reach the hub any more
    When "nas" claims the repository "photos" and hears the hub's grants every hour for 8 days
    Then "laptop" and "nas" never both may maintain "photos"
    And "nas" may maintain "photos"

  # The hub's own maintenance claims the repository in the registry it
  # decides machines' claims in, so one owner holds it (I1, #2027).
  Scenario: The hub doesn't maintain a repository a machine holds the lease on
    Given "laptop" holds the lease on "photos"
    And the hub asks to maintain "photos" itself
    When the hub starts a check of "photos"
    Then the hub's check of "photos" was refused because "laptop" holds the lease

  Scenario: The hub maintains a repository once the machine releases its lease
    Given "laptop" claims the repository "photos" and hears the hub's grants
    And the hub asks to maintain "photos" itself
    When "laptop" stops using "photos" and the hub acknowledges its release
    And the hub starts a check of "photos"
    Then the hub's check of "photos" started

  Scenario: The hub maintains a repository once the machine's lease has run out
    Given "laptop" holds the lease on "photos"
    And the hub asks to maintain "photos" itself
    When 7 days and 1 hour less 1 second pass on the hub
    And the hub starts a check of "photos"
    Then the hub's check of "photos" was refused because "laptop" holds the lease
    When 1 second passes on the hub
    And the hub starts a check of "photos"
    Then the hub's check of "photos" started

  Scenario: A machine can't claim a repository the hub maintains
    Given the hub asks to maintain "photos" itself
    And the hub starts a check of "photos"
    When "laptop" claims the repository "photos"
    Then the claim of "laptop" was refused because the hub holds the lease

  # After the hub starts, its own maintenance waits only for the machines
  # whose reports named the repository (decision 207).
  Scenario: The hub maintains a repository no machine reported, right after it restarts
    Given "laptop" reported the repository "photos" without claiming it
    And the hub asks to maintain "music" itself
    When the hub restarts
    And the hub starts a check of "music"
    Then the hub's check of "music" started

  Scenario: The hub waits after it restarts for a machine that reported the repository
    Given "laptop" reported the repository "photos" without claiming it
    And the hub asks to maintain "photos" itself
    When the hub restarts
    And the hub starts a check of "photos"
    Then the hub's check of "photos" was refused because the hub waits for "laptop" to connect
    When "laptop" reports the repository "photos" without claiming it
    And the hub starts a check of "photos"
    Then the hub's check of "photos" started

  # A removed machine may still hold a lease the hub lost, so the window,
  # not the removal, ends the wait (decisions 178 and 207).
  Scenario: The hub waits for a machine removed while it was offline until the start window passes
    Given "laptop" reported the repository "photos" without claiming it
    And the hub asks to maintain "photos" itself
    When the hub restarts
    And "laptop" is removed from the hub
    And the hub starts a check of "photos"
    Then the hub's check of "photos" was refused because the hub waits for "laptop" to connect
    When 7 days and 1 hour less 1 second pass on the hub
    And the hub starts a check of "photos"
    Then the hub's check of "photos" was refused because the hub waits for "laptop" to connect
    When 1 second passes on the hub
    And the hub starts a check of "photos"
    Then the hub's check of "photos" started

  # A removal while the hub decides the machine's own report stores
  # nothing, its floor included, so the start window still waits for the
  # machine, which may hold a lease the hub lost (decision 178, #1710).
  Scenario: A restored hub still waits for a machine removed while it decides that machine's claim
    Given "laptop" reported the repository "photos" without claiming it
    And 8 days passed on the hub
    And the hub's database is backed up
    And "laptop" claims the repository "photos" and hears the hub's grants
    When the hub is restored from that backup and starts
    And "laptop" is removed from the hub while the hub decides its claim of "photos"
    And "nas" claims the repository "photos"
    Then the hub decided nothing of the report of "laptop"
    And the claim of "nas" was refused because the hub has just started
    And nobody holds the lease on "photos"

  Scenario: A machine refuses a grant below the highest it has seen
    Given "laptop" heard a grant of "photos" at epoch 3
    When the hub grants "laptop" the repository "photos" at epoch 2
    Then "laptop" refused the grant of "photos" as below the highest it has seen
    And "laptop" may not maintain "photos", because it holds no lease on it

  Scenario: A machine paired with a new hub forgets what its old hub granted
    Given "laptop" heard a grant of "photos" at epoch 3
    And "laptop" lost its hub and holds no pin
    When "laptop" pairs with a new hub
    Then "laptop" may not maintain "photos", because it holds no lease on it
    When the new hub grants "laptop" the repository "photos" at epoch 1
    Then "laptop" may maintain "photos"

  Scenario: A machine that pairs again with the hub it pins keeps the highest grant it has seen
    Given "laptop" paired with a hub from its token
    And "laptop" heard a grant of "photos" at epoch 3
    When "laptop" pairs again with that hub from a new token
    And the hub grants "laptop" the repository "photos" at epoch 2
    Then "laptop" refused the grant of "photos" as below the highest it has seen

  Scenario: A machine that stops using a repository releases its lease, and another is granted it
    Given "laptop" claims the repository "photos" and hears the hub's grants
    When "laptop" stops using "photos" and the hub acknowledges its release
    And "nas" claims the repository "photos" and hears the hub's grants
    Then "nas" may maintain "photos"
    And "laptop" may not maintain "photos", because it holds no lease on it

  Scenario: A hub restored from a backup grants no second owner while the machine that used the repository hasn't reported
    Given "laptop" reported the repository "photos" without claiming it
    And 8 days passed on the hub
    And the hub's database is backed up
    And "laptop" claims the repository "photos" and hears the hub's grants
    When the hub is restored from that backup and starts
    And "nas" claims the repository "photos"
    Then the claim of "nas" was refused because the hub has just started
    And nobody holds the lease on "photos"
    And "laptop" may maintain "photos"

  Scenario: A hub restored from a backup that holds a lease renews it to its holder, not in recovery mode
    Given "laptop" claims the repository "photos" and hears the hub's grants
    And the hub's database is backed up
    When the hub is restored from that backup and starts
    And "laptop" claims the repository "photos"
    Then the hub isn't in recovery mode
    And "laptop" holds the lease on "photos" at epoch 1, for 7 days from now

  Scenario: A restored hub that hears of a lease it granted after the backup grants nothing until a person confirms
    Given "laptop" reported the repository "photos" without claiming it
    And the hub's database is backed up
    And "laptop" claims the repository "photos" and hears the hub's grants
    When the hub is restored from that backup and starts
    And "laptop" claims the repository "photos"
    Then the hub is in recovery mode
    And "laptop" may maintain "photos"
    When "nas" claims the repository "photos"
    Then the claim of "nas" was refused because the hub is in recovery mode
    And nobody holds the lease on "photos"
    When a person confirms on the hub that the old hub is stopped or gone
    Then the hub isn't in recovery mode
    And "laptop" holds the lease on "photos" at epoch 1
    When "laptop" claims the repository "photos" and hears the hub's grants
    Then "laptop" may maintain "photos"

  Scenario: Once a person confirms, the restored hub grants above the epoch a machine proved
    Given "laptop" reported the repository "photos" without claiming it
    And the hub's database is backed up
    And "laptop" claims the repository "photos" and hears the hub's grants
    When the hub is restored from that backup and starts
    And "laptop" claims the repository "photos"
    And a person confirms on the hub that the old hub is stopped or gone
    And "laptop" stops using "photos" and the hub acknowledges its release
    And "nas" claims the repository "photos"
    Then "nas" holds the lease on "photos" at epoch 2, for 7 days from now

  Scenario: A hub restored from before a grant waits for every machine it approved, and the holder's report puts it in recovery mode
    Given the hub's database is backed up
    And "nas" claims the repository "photos" and hears the hub's grants
    When the hub is restored from that backup and starts
    And "laptop" claims the repository "photos"
    Then the claim of "laptop" was refused because the hub has just started
    And nobody holds the lease on "photos"
    When "nas" claims the repository "photos"
    Then the hub is in recovery mode
    And "nas" may maintain "photos"
    When "laptop" claims the repository "photos"
    Then the claim of "laptop" was refused because the hub is in recovery mode

  Scenario: An epoch without the hub key's signature doesn't put the hub in recovery mode
    Given "laptop" heard a grant of "photos" at epoch 3 signed by another hub's key
    When "laptop" claims the repository "photos"
    Then the hub isn't in recovery mode
    And "laptop" holds the lease on "photos" at epoch 1, for 7 days from now

  Scenario: A restored hub grants a repository nobody had reported to nobody until every machine that had reported one has reported again
    Given "laptop" reported the repository "music" without claiming it
    And "nas" reported the repository "music" without claiming it
    And the hub's database is backed up
    And "laptop" claims the repository "photos" and hears the hub's grants
    When the hub is restored from that backup and starts
    And "nas" claims the repository "photos"
    Then the claim of "nas" was refused because the hub has just started
    When "laptop" stops using "photos"
    And "nas" claims the repository "photos"
    Then "nas" holds the lease on "photos" at epoch 1, for 7 days from now

  Scenario: The start window ends for a repository once every machine that used it has reported
    Given "laptop" reported the repository "photos" without claiming it
    And 8 days passed on the hub
    When the hub restarts
    And "nas" claims the repository "photos"
    Then the claim of "nas" was refused because the hub has just started
    When "laptop" stops using "photos"
    And "nas" claims the repository "photos"
    Then "nas" holds the lease on "photos" at epoch 1, for 7 days from now

  Scenario: The holder's lease is renewed while the hub waits for another machine
    Given "nas" reported the repository "photos" without claiming it
    When 7 days pass on the hub
    And "laptop" claims the repository "photos"
    And the hub restarts
    And 3 days pass on the hub
    And "laptop" claims the repository "photos"
    Then "laptop" holds the lease on "photos" at epoch 1, for 7 days from now

  Scenario: A restored hub doesn't renew a lease its holder released after the backup
    Given "laptop" claims the repository "photos" and hears the hub's grants
    And the hub's database is backed up
    When "laptop" stops using "photos" and the hub acknowledges its release
    And "nas" claims the repository "photos" and hears the hub's grants
    And the hub is restored from that backup and starts
    And "laptop" claims the repository "photos"
    Then the claim of "laptop" was refused because it didn't prove it holds the lease
    And "laptop" may not maintain "photos", because it holds no lease on it
    And "nas" may maintain "photos"

  Scenario: A holder that still holds its lease is renewed through a hub restart, and keeps maintaining
    Given "nas" reported the repository "photos" without claiming it
    And 8 days passed on the hub
    And "laptop" claims the repository "photos" and hears the hub's grants
    When the hub restarts
    And 3 days pass on the hub
    And "laptop" claims the repository "photos" and hears the hub's grants
    And 5 days pass on the hub
    Then "laptop" may maintain "photos"

  Scenario: A lease recovery mode gives back is renewed, and its holder keeps maintaining
    Given "laptop" reported the repository "photos" without claiming it
    And the hub's database is backed up
    And "laptop" claims the repository "photos" and hears the hub's grants
    When the hub is restored from that backup and starts
    And "laptop" claims the repository "photos" and hears the hub's grants
    And a person confirms on the hub that the old hub is stopped or gone
    And 3 days pass on the hub
    And "laptop" claims the repository "photos" and hears the hub's grants
    And 5 days pass on the hub
    Then "laptop" may maintain "photos"

  Scenario: A holder whose reports carry no floor isn't renewed, and is granted the next epoch once its lease runs out
    Given "laptop" holds the lease on "photos"
    And "laptop" sends no floor with its reports
    When "laptop" claims the repository "photos"
    Then the claim of "laptop" was refused because it didn't prove it holds the lease
    When 7 days pass on the hub
    And 1 hour passes on the hub
    And "laptop" claims the repository "photos"
    Then "laptop" holds the lease on "photos" at epoch 2, for 7 days from now

  Scenario: A machine that never reports keeps a repository from moving for 7 days and an hour, whatever the hub's clock says
    Given 8 days passed on the hub
    And "laptop" holds the lease on "photos"
    And "laptop" can't reach the hub any more
    When the hub restarts
    And the hub's clock is set forward 8 days
    And "nas" claims the repository "photos"
    Then the claim of "nas" was refused because the hub has just started
    When 7 days pass on the hub
    And "nas" claims the repository "photos"
    Then the claim of "nas" was refused because the hub has just started
    When 1 hour passes on the hub
    And "nas" claims the repository "photos"
    Then "nas" holds the lease on "photos" at epoch 2, for 7 days from now

  Scenario: A holder's lease renews after the hub is recovered
    Given "laptop" claims the repository "photos" and hears the hub's grants
    When the person recovers the hub with its recovery seed
    And 3 days pass on the hub
    And "laptop" claims the repository "photos" and hears the hub's grants
    And 5 days pass on the hub
    Then the hub isn't in recovery mode
    And "laptop" holds the lease on "photos" at epoch 1
    And "laptop" may maintain "photos"

  Scenario: After a recovery, a grant signed by a key outside the hub's chain proves nothing
    Given "laptop" claims the repository "photos" and hears the hub's grants
    When the person recovers the hub with its recovery seed
    And 3 days pass on the hub
    And "laptop" claims the repository "photos" and hears the hub's grants
    And 5 days pass on the hub
    Then "laptop" holds the lease on "photos" at epoch 1
    When "laptop" hears a grant of "photos" at epoch 1 signed by another hub's key
    And "laptop" claims the repository "photos"
    Then the hub isn't in recovery mode
    And the claim of "laptop" was refused because it didn't prove it holds the lease

  Scenario: A recovery outranks a grant that the leaked key made above the hub's count
    Given "laptop" claims the repository "photos" and hears the hub's grants
    When the person recovers the hub with its recovery seed
    And 3 days pass on the hub
    And "laptop" claims the repository "photos" and hears the hub's grants
    Then "laptop" holds the lease on "photos" at epoch 1
    And "laptop" may maintain "photos"
    When "laptop" hears a grant of "photos" at epoch 9 signed by the key the recovery replaced
    And "laptop" claims the repository "photos"
    Then the hub isn't in recovery mode
    And the claim of "laptop" was refused because it didn't prove it holds the lease
    When "laptop" claims the repository "photos" and hears the hub's grants
    Then "laptop" may not maintain "photos", because it holds no lease on it
    When "nas" claims the repository "photos"
    Then the claim of "nas" was refused because "laptop" holds the lease
    When 7 days pass on the hub
    And 1 hour passes on the hub
    And "nas" claims the repository "photos"
    Then "nas" holds the lease on "photos" at epoch 2, for 7 days from now

  Scenario: Once a recovery is a lease's life and an hour old, a grant the key it replaced signed proves nothing
    Given "laptop" claims the repository "photos" and hears the hub's grants
    When the person recovers the hub with its recovery seed
    And 3 days pass on the hub
    And "laptop" claims the repository "photos" and hears the hub's grants
    And 5 days pass on the hub
    And "laptop" claims the repository "photos" and hears the hub's grants
    Then "laptop" holds the lease on "photos" at epoch 1
    When the hub's database is backed up
    And "laptop" stops using "photos" and the hub acknowledges its release
    And "nas" claims the repository "photos" and hears the hub's grants
    Then "nas" holds the lease on "photos" at epoch 2
    When "laptop" hears a grant of "photos" at epoch 1 signed by the key the recovery replaced
    And the hub is restored from that backup and starts
    And "laptop" claims the repository "photos"
    Then the claim of "laptop" was refused because it didn't prove it holds the lease
    When "laptop" claims the repository "photos" and hears the hub's grants
    Then "laptop" may not maintain "photos", because it holds no lease on it
    And "nas" may maintain "photos"

  Scenario: After a recovery of a lost hub key, the holder waits out its lease, then is granted the next epoch
    Given "laptop" claims the repository "photos" and hears the hub's grants
    When the person recovers the hub with its recovery seed, its hub key lost
    And "laptop" claims the repository "photos"
    Then the claim of "laptop" was refused because it didn't prove it holds the lease
    And the hub isn't in recovery mode
    When "laptop" claims the repository "photos" and hears the hub's grants
    Then "laptop" may not maintain "photos", because it holds no lease on it
    When "nas" claims the repository "photos"
    Then the claim of "nas" was refused because "laptop" holds the lease
    When 7 days pass on the hub
    And 1 hour passes on the hub
    And "laptop" claims the repository "photos" and hears the hub's grants
    Then "laptop" holds the lease on "photos" at epoch 2
    And "laptop" may maintain "photos"

  Scenario: A hub copied to another machine needs the recovery handover
    Given "laptop" claims the repository "photos" and hears the hub's grants
    And the hub's data folder is copied with its key files to a computer with another machine identifier
    When the hub starts
    Then the hub is in recovery mode
    And a person's confirmation on the hub that the old hub is stopped or gone doesn't end it
    When the person recovers the hub with its recovery seed
    Then the hub's data folder records this computer's machine identifier
    When the hub starts
    Then the hub isn't in recovery mode
    When the hub restarts
    Then the hub isn't in recovery mode

  Scenario: A hub on another machine grants and renews no lease until it is recovered
    Given "laptop" claims the repository "photos" and hears the hub's grants
    And the hub's data folder is copied with its key files to a computer with another machine identifier
    When the hub starts
    And 7 days pass on the hub
    And 1 hour passes on the hub
    And "nas" claims the repository "photos"
    Then the claim of "nas" was refused because the hub is in recovery mode
    And nobody holds the lease on "photos"

  Scenario: On another machine, a person's confirmation leaves recovery mode on
    Given the hub's data folder is copied with its key files to a computer with another machine identifier
    When the hub starts
    Then a person's confirmation on the hub that the old hub is stopped or gone doesn't end it
    When the hub restarts
    Then the hub is in recovery mode

  # A hub that can't read its machine identifier, or the one its data folder
  # records, couldn't tell a copy of itself on another computer, which would
  # grant under its key beside the original, so it doesn't start; a machine
  # that isn't a hub runs on as usual (decision 137).
  Scenario: A hub that can't read its machine identifier doesn't start
    Given the hub's computer gives no machine identifier, as a container without its own does
    When the hub starts
    Then the hub doesn't start, as its machine identifier can't be read

  Scenario: A hub that can't read the machine identifier its data folder records doesn't start
    Given the hub's data folder records a machine identifier that can't be read
    When the hub starts
    Then the hub doesn't start, as its machine identifier can't be read

  # The recovery hold (decision 185). Nothing in this release writes it: a
  # recovery onto an empty data folder will. The scenarios keep one in the
  # hub's data folder as that recovery will.
  Scenario: While the recovery hold runs, no claim is granted and the hub maintains nothing of its own
    Given the hub was recovered onto an empty data folder just now
    When "laptop" claims the repository "photos"
    Then the claim of "laptop" was refused because the hub's recovery hold runs
    And nobody holds the lease on "photos"
    And the hub's own maintenance of "photos" is refused because its recovery hold runs

  Scenario: The recovery hold ends 7 days and 1 hour after the recovery, counted on the hub's monotonic time
    Given the hub was recovered onto an empty data folder just now
    When the hub's clock is set forward 30 days
    And 7 days and 1 hour less 1 second pass on the hub
    And "laptop" claims the repository "photos"
    Then the claim of "laptop" was refused because the hub's recovery hold runs
    And the hub's own maintenance of "photos" is refused because its recovery hold runs
    When 1 second passes on the hub
    And "laptop" claims the repository "photos"
    Then "laptop" holds the lease on "photos" at epoch 1, for 7 days from now
    And the recovery hold no longer refuses the hub's own maintenance of "photos"

  Scenario: Every approved machine reporting doesn't end the recovery hold
    Given the hub was recovered onto an empty data folder just now
    When "laptop" claims the repository "photos"
    And "nas" claims the repository "music"
    And 1 hour passes on the hub
    And "laptop" claims the repository "photos"
    Then the claim of "laptop" was refused because the hub's recovery hold runs
    When "nas" reports the repository "music" without claiming it
    Then the report of "nas" claimed nothing

  Scenario: A person's confirmation ends recovery mode, not the recovery hold
    Given "laptop" reported the repository "photos" without claiming it
    And the hub's database is backed up
    And "laptop" claims the repository "photos" and hears the hub's grants
    When the hub is restored from that backup and starts
    And "laptop" claims the repository "photos"
    And the hub was recovered onto an empty data folder just now
    Then the hub is in recovery mode
    When a person confirms on the hub that the old hub is stopped or gone
    Then the hub isn't in recovery mode
    When "nas" claims the repository "photos"
    Then the claim of "nas" was refused because the hub's recovery hold runs
    And the hub's own maintenance of "photos" is refused because its recovery hold runs

  Scenario: A hold file the hub can't read holds every grant
    Given the hub's recovery hold file is there but can't be read
    When 30 days pass on the hub
    And "laptop" claims the repository "photos"
    Then the claim of "laptop" was refused because the hub's recovery hold runs
    And the hub's own maintenance of "photos" is refused until a person mends its recovery hold file and restarts the hub

  Scenario: A hub that stops without writing the time its hold ran loses at most an hour of it
    Given the hub was recovered onto an empty data folder just now
    When 48 hours pass on the hub, which writes the time its recovery hold ran every hour
    And 30 minutes pass on the hub
    And the hub stops without writing the time its recovery hold ran, and starts again
    Then the hub's recovery hold has 121 hours left

  Rule: The hub honors a machine's hold after leaving its previous hub
    A machine that left its previous hub with `ladderback unpair` is held
    after leaving for 7 days and an hour, while that hub's other machines
    may still maintain its repositories under that hub's leases. It tells
    the hub it pairs with next how long its hold still runs, and that hub
    maintains nothing the machine reports until then, by its own clock, or
    until the machine's person says the hub it left is gone. Nor does it
    grant another machine a repository the held machine ever reported,
    refusing the claim as one another machine uses, and a lease it granted
    there before it heard the hold is left out of its next answer, so its
    holder lets it go. Until the machine reports, the hub can't know which
    repositories it uses, so it maintains nothing of its own and grants no
    new lease (§7.3, I1; #2078).

    Scenario: The hub doesn't maintain a repository a machine held after leaving reports
      Given "laptop" reported the repository "photos" without claiming it
      And the hub asks to maintain "photos" itself
      When "laptop" tells the hub it is held after leaving its previous hub for 3 more days
      And "laptop" reports the repository "photos" without claiming it
      And the hub starts a check of "photos"
      Then the hub's check of "photos" was refused because "laptop" is held after leaving its previous hub, for 3 more days

    Scenario: Until a held machine reports, the hub maintains nothing of its own
      Given "laptop" reported the repository "music" without claiming it
      And the hub asks to maintain "photos" itself
      When "laptop" tells the hub it is held after leaving its previous hub for 3 more days
      And the hub starts a check of "photos"
      Then the hub's check of "photos" was refused because "laptop" is held after leaving its previous hub, for 3 more days
      When "laptop" reports the repository "music" without claiming it
      And the hub starts a check of "photos"
      Then the hub's check of "photos" started

    Scenario: The hub stops renewing its own lease once it hears the hold
      Given the hub asks to maintain "photos" itself
      And the hub starts a check of "photos"
      And "laptop" reported the repository "photos" without claiming it
      When "laptop" tells the hub it is held after leaving its previous hub for 3 more days
      And "laptop" reports the repository "photos" without claiming it
      And the hub starts a check of "photos"
      Then the hub's check of "photos" was refused because "laptop" is held after leaving its previous hub, for 3 more days

    Scenario: The hub maintains the repository once the hold has run, by its own clock
      Given "laptop" reported the repository "photos" without claiming it
      And the hub asks to maintain "photos" itself
      And "laptop" told the hub it is held after leaving its previous hub for 3 more days
      And "laptop" reported the repository "photos" without claiming it
      When 3 days less 1 second pass on the hub
      And the hub starts a check of "photos"
      Then the hub's check of "photos" was refused because "laptop" is held after leaving its previous hub, for 1 more second
      When 1 second passes on the hub
      And the hub starts a check of "photos"
      Then the hub's check of "photos" started

    Scenario: A hold heard again is never shortened
      Given "laptop" reported the repository "photos" without claiming it
      And the hub asks to maintain "photos" itself
      And "laptop" told the hub it is held after leaving its previous hub for 3 more days
      And "laptop" reported the repository "photos" without claiming it
      When "laptop" tells the hub it is held after leaving its previous hub for 1 more day
      And 2 days pass on the hub
      And the hub starts a check of "photos"
      Then the hub's check of "photos" was refused because "laptop" is held after leaving its previous hub, for 1 more day

    Scenario: No machine holds the hub longer than the old hub's leases could run
      Given "laptop" reported the repository "photos" without claiming it
      And the hub asks to maintain "photos" itself
      And "laptop" told the hub it is held after leaving its previous hub for 30 more days
      And "laptop" reported the repository "photos" without claiming it
      When 7 days and 1 hour pass on the hub
      And the hub starts a check of "photos"
      Then the hub's check of "photos" started

    Scenario: The hub maintains at once when the machine's person says its old hub is gone
      Given "laptop" reported the repository "photos" without claiming it
      And the hub asks to maintain "photos" itself
      And "laptop" told the hub it is held after leaving its previous hub for 3 more days
      And "laptop" reported the repository "photos" without claiming it
      When "laptop" tells the hub its person said its previous hub is gone
      And the hub starts a check of "photos"
      Then the hub's check of "photos" started

    Scenario: Removing the machine doesn't end its hold on what it reported
      Given "laptop" reported the repository "photos" without claiming it
      And the hub asks to maintain "photos" itself
      And "laptop" told the hub it is held after leaving its previous hub for 3 more days
      And "laptop" reported the repository "photos" without claiming it
      When "laptop" is removed from the hub
      And the hub starts a check of "photos"
      Then the hub's check of "photos" was refused because "laptop" is held after leaving its previous hub, for 3 more days

    Scenario: The hold outlives the hub's restart
      Given "laptop" reported the repository "photos" without claiming it
      And the hub asks to maintain "photos" itself
      And "laptop" told the hub it is held after leaving its previous hub for 3 more days
      When the hub restarts
      And "laptop" reports the repository "photos" without claiming it
      And the hub starts a check of "photos"
      Then the hub's check of "photos" was refused because "laptop" is held after leaving its previous hub, for 3 more days

    Scenario: A repository the machine stopped reporting stays held from other machines
      Given "laptop" reported the repository "photos" without claiming it
      And "laptop" told the hub it is held after leaving its previous hub for 3 more days
      When "laptop" reports no repository
      And "nas" claims the repository "photos"
      Then the claim of "nas" was refused because "laptop" is held after leaving its previous hub, for 3 more days

    Scenario: Until a held machine reports, another machine's claim is put off
      Given "laptop" reported the repository "music" without claiming it
      When "laptop" tells the hub it is held after leaving its previous hub for 3 more days
      And "nas" claims the repository "photos"
      Then the claim of "nas" was put off
      When "laptop" reports the repository "music" without claiming it
      And "nas" claims the repository "photos"
      Then "nas" holds the lease on "photos" at epoch 1, for 7 days from now

    Scenario: A machine granted the repository before the hub heard the hold lets its lease go
      Given "nas" claims the repository "photos" and hears the hub's grants
      And "laptop" reported the repository "photos" without claiming it
      When "laptop" tells the hub it is held after leaving its previous hub for 3 more days
      And "laptop" reports the repository "photos" without claiming it
      And "nas" claims the repository "photos" and hears the hub's grants
      Then "nas" may not maintain "photos", because it holds no lease on it
      And the hub still counts the lease of "nas" on "photos" at epoch 1

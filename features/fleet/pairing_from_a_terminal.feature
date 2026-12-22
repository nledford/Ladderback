Feature: Pairing a machine from a terminal
  On the hub, `ladderback pairing-token` makes a one-time pairing token
  while the daemon is stopped, lists the unused ones and revokes one. On
  the machine, `ladderback pair` reads the token as standard input and
  pairs with the hub, which holds the machine pending approval (technical
  design §7.1; §16, decision 121, "From a terminal"). A token for the hub's
  https address pins the certificate of its built-in TLS; a token for a
  plain http address trusts no certificate, so machines pair over it only
  on loopback.

  @e2e
  Scenario: A machine pairs with a token made at the hub's terminal
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    When a machine named "e2e-laptop" pairs with the token from its terminal
    Then the machine is paired and waits for approval
    And once the hub stops, it lists "e2e-laptop" as waiting for approval
    And the hub's terminal lists no unused token

  @e2e
  Scenario: The machine's terminal says what pairing changes on it before it asks, and pairs nothing once answered no
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And the machine's config.toml asks to maintain "photos" itself and leaves "spare" out
    When the person pastes the token at the machine's terminal and answers "n"
    Then before it asks, the machine's terminal says it maintains "photos" only while the hub grants it, "spare" is left out, and the person chooses next whether the hub may run its commands
    And the machine's terminal says nothing was sent
    And the machine pins no hub

  # A pairing that can't go ahead is refused at once: nobody is told what it
  # changes, or asked to confirm it (#2219).
  @e2e
  Scenario: A machine whose config.toml can't be used is refused before its terminal asks anything
    Given a hub with a pairing token made at its terminal
    And the machine's config.toml can't be used
    When the person gives the machine's terminal the token, with nobody there to answer
    Then the machine's terminal says to mend its config.toml, and that nothing was sent
    And the machine's terminal neither said what pairing changes nor asked

  @e2e
  Scenario: A machine that serves as a hub is refused before its terminal asks anything
    Given a hub with a pairing token made at its terminal
    And the machine's config.toml turns hub mode on
    When the person gives the machine's terminal the token, with nobody there to answer
    Then the machine's terminal says a hub can't be paired with another hub
    And the machine's terminal neither said what pairing changes nor asked

  @e2e
  Scenario: A machine paired with another hub is refused before its terminal asks anything
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And a machine named "e2e-laptop" paired with the token from its terminal
    And the hub is lost, and a new hub with a pairing token for the same address made at its terminal takes its place
    When the person gives the machine's terminal the token, with nobody there to answer
    Then the machine refuses the token, since it pins the lost hub, naming both hubs' keys and "ladderback unpair"
    And the machine's terminal neither said what pairing changes nor asked

  # A machine consents to one hub's commands as it pairs, and keeps the
  # answer in its hub-pin, bound to that hub's key (#2220; decision 259).
  # `pair` says the answer it will keep before it pairs, whatever
  # config.toml offers.
  @e2e
  Scenario: The person says at the machine's terminal that the hub may not run its commands
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    When the person pastes the token at the machine's terminal, answers "y", and answers "n" to whether the hub may run its commands
    Then the machine's hub-pin holds no consent to its hub's commands

  @e2e
  Scenario: The person takes the answer the machine's terminal offers on the hub's commands
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    When the person pastes the token at the machine's terminal, answers "y", and answers "" to whether the hub may run its commands
    Then the machine's hub-pin holds consent to its hub's commands, bound to its hub's key

  @e2e
  Scenario: A machine paired without letting the hub run its commands records no consent
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    When a machine named "e2e-laptop" pairs with the token from its terminal without letting the hub run its commands
    Then the machine's terminal says it refuses the hub's commands
    And the machine's hub-pin holds no consent to its hub's commands

  @e2e
  Scenario: A machine paired letting the hub run its commands records its consent to that hub
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And the machine's config.toml turns the hub's commands off
    When a machine named "e2e-laptop" pairs with the token from its terminal and lets the hub run its commands
    Then the machine's terminal says the hub can run its commands, and how to prevent it
    And the machine's hub-pin holds consent to its hub's commands, bound to its hub's key

  @e2e
  Scenario: A machine whose config refuses hub commands records no consent with --yes
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And the machine's config.toml turns the hub's commands off
    When a machine named "e2e-laptop" pairs with the token from its terminal
    Then the machine's terminal says it refuses the hub's commands
    And the machine's hub-pin holds no consent to its hub's commands

  @e2e
  Scenario: A machine whose hub-pin has no room for its consent says it wasn't kept
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And a machine named "e2e-laptop" paired with the token from its terminal without letting the hub run its commands
    And the machine's hub-pin has no room left
    And the hub's page made a pairing token for the address the hub serves on
    When the machine pairs again with the token from its terminal and lets the hub run its commands
    Then the machine's terminal says it paired but kept no consent to the hub's commands
    And the machine's hub-pin holds no consent to its hub's commands

  @e2e
  Scenario: The hub's terminal writes a new token's lapse time in the person's own time zone
    Given the hub's terminal runs in the time zone "Asia/Kolkata"
    When the person asks the hub's terminal for a pairing token
    Then the terminal says the token is usable until its lapse time in that zone, in words, with the offset "+05:30"

  @e2e
  Scenario: The hub's terminal lists an unused token's lapse time in the person's own time zone
    Given a hub with a pairing token made at its terminal
    And the hub's terminal runs in the time zone "Asia/Kolkata"
    When the person lists the unused tokens at the hub's terminal
    Then the terminal lists the token with its lapse time in that zone, in words, with the offset "+05:30"

  @e2e
  Scenario: The hub's log says that a machine paired, and what to match against the machine's screen
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And a machine named "e2e-laptop" paired with the token from its terminal
    Then the hub's log says in one line that "e2e-laptop" paired and waits for approval, naming its agent ID and the key the machine showed
    And the hub's log holds nothing of the token

  @e2e
  Scenario: A machine that pairs again under another hostname is told which one the hub holds
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And a machine named "first" paired with the token from its terminal
    And the machine lost the hub's reply, so it holds no pin
    When a machine named "other" pairs with the token from its terminal
    Then the machine says the hub holds it under the hostname "first", not "other"
    And the hub's log names the machine by the hostname "first" it holds and the hostname "other" it asked for
    And once the hub stops, it lists "first" as waiting for approval

  @e2e
  Scenario: An approved machine that pairs again under another hostname is told it is approved, under the hostname the hub holds
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And a machine named "first" paired with the token from its terminal
    And the person approved "first" on the hub's page
    And the machine lost the hub's reply, so it holds no pin
    And the hub has stopped
    And the person made another pairing token at the hub's terminal
    When the hub serves again on the same address
    And a machine named "other" pairs with the token from its terminal
    Then the machine says the hub approved it already, under the hostname "first", not "other"
    And the hub's log names the machine by the hostname "first" it holds and the hostname "other" it asked for

  @e2e
  Scenario: A token revoked at the hub's terminal can't pair a machine
    Given a hub with a pairing token made at its terminal
    And the person revoked the token at the hub's terminal
    And the hub is serving on loopback
    When a machine named "e2e-laptop" pairs with the token from its terminal
    Then the machine is refused because the token was revoked

  @e2e
  Scenario: The hub's terminal makes no token while the daemon runs
    Given the hub is serving on loopback
    When the person asks the hub's terminal for a pairing token
    Then the terminal refuses to make a token while the daemon runs, and points to the Machines tab
    And the terminal shows no token

  @e2e
  Scenario: The hub's terminal lists no unused token while the daemon runs
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    When the person lists the unused tokens at the hub's terminal
    Then the terminal refuses to list the unused tokens while the daemon runs, and points to the Machines tab

  @e2e
  Scenario: The hub's terminal revokes no token while the daemon runs, and says the token can still pair a machine
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    When the person revokes the token at the hub's terminal
    Then the terminal refuses to revoke the token while the daemon runs, says it can still pair a machine, and points to the Machines tab
    When a machine named "e2e-laptop" pairs with the token from its terminal
    Then the machine is paired and waits for approval

  @e2e
  Scenario: A machine refuses a plain http address on another machine
    Given a hub with a pairing token made at its terminal
    When a machine pairs with the token at the address "http://hub.invalid:9898" from its terminal
    Then the machine is refused because the address would show the token to the network

  @e2e
  Scenario: A machine reads a token pasted across two lines
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    When a machine named "e2e-laptop" pairs with the token pasted across two lines from its terminal
    Then the machine is paired and waits for approval

  @e2e
  Scenario: A machine reading a token for a plain http address says it isn't encrypted and names no certificate
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    When a machine named "e2e-laptop" pairs with the token from its terminal
    Then the machine read a token for an address that isn't encrypted, naming no certificate
    And the machine is paired and waits for approval

  @e2e
  Scenario: The hub's terminal makes no token for an address a machine would refuse
    When the person asks the hub's terminal for a pairing token for "https://hub.example/ladderback"
    Then the terminal refuses because the address isn't a hub address
    And the terminal shows no token

  @e2e
  Scenario: The hub's terminal refuses a token life past what it counts
    When the person asks the hub's terminal for a pairing token lasting 153722867280912931 minutes
    Then the terminal refuses because a token lives 5 to 1440 minutes
    And the terminal shows no token

  @e2e
  Scenario: A machine pairs over the hub's built-in TLS with a token pinned to its certificate
    Given a hub with a pairing token for its https address made at its terminal
    And the hub is serving on loopback
    When a machine named "e2e-laptop" pairs with the token at the hub's https address from its terminal
    Then the machine read a token pinned to the hub's own certificate
    And the machine is paired and waits for approval

  @e2e
  Scenario: A machine refuses a hub whose certificate isn't the one its token pins
    Given a hub with a pairing token for its https address made at its terminal
    And another hub is serving on loopback
    When a machine named "e2e-laptop" pairs with the token at the other hub's https address from its terminal
    Then the machine is refused because the hub's certificate isn't the one the token names

  @e2e
  Scenario: A restarted hub serves the same certificate, so a pinned machine still connects
    Given a hub with a pairing token for its https address made at its terminal
    And the hub is serving on loopback
    And a machine named "e2e-laptop" paired with the token at the hub's https address from its terminal
    When the hub restarts on the same address
    And the machine checks its link to the hub from its terminal
    Then the machine says the hub holds it waiting for approval

  @e2e
  Scenario: A hub whose TLS key is lost serves only its own machine and says how to restore the key
    Given a hub with a pairing token for its https address made at its terminal
    And the hub's TLS key file is lost
    And the hub is serving on loopback
    When a machine named "e2e-laptop" pairs with the token at the hub's https address from its terminal
    Then the machine is refused because the hub can't be reached
    And the hub refuses a machine's connection over plain http on loopback
    And the hub still serves its own machine on loopback
    And the hub's log says its TLS key is missing and to restore it from a backup

  @e2e
  Scenario: The hub's terminal makes no pinned token while its TLS key is lost, and says no machine pairs until the hub starts with it restored
    Given a hub with a pairing token for its https address made at its terminal
    And the hub's TLS key file is lost
    When the person asks the hub's terminal for a pairing token for "https://127.0.0.1:9"
    Then the terminal refuses because no machine pairs until the hub starts with its TLS key restored from a backup
    And the terminal shows no token

  # A daemon that stopped while a prune deleted leaves the prune's marker
  # behind. `pair` with the data folder's lock knows no prune runs, and
  # drops it; without the lock, the markers decide (#2214).
  @e2e
  Scenario: A machine whose daemon stopped mid-deletion pairs from its terminal
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And the machine's database holds the marker of a prune of "demo" that was deleting when its daemon stopped
    When a machine named "e2e-laptop" pairs with the token from its terminal
    Then the machine is paired and waits for approval
    And the machine's database holds no prune's marker

  # A worker can outlive its daemon (off Linux, until its next event): its
  # deletion hold, which the kernel lets go of only when it exits, keeps its
  # marker counting even for `pair` holding the data folder's lock.
  @e2e
  Scenario: A machine whose prune's worker outlived its daemon isn't paired from its terminal until the worker ends
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And the machine's database holds the marker of a prune of "demo" that was deleting when its daemon stopped
    And the prune's worker still holds its deletion hold
    When a machine named "e2e-laptop" pairs with the token from its terminal
    Then the machine isn't paired, as a prune of "demo" is deleting, naming its operation
    When the prune's worker ends
    And a machine named "e2e-laptop" pairs with the token from its terminal
    Then the machine is paired and waits for approval
    And the machine's database holds no prune's marker

  # A newer `pair` beside an older daemon leaves the database as the daemon
  # knows it, and pairs only once the daemon has the deletion guard.
  @e2e
  Scenario: A machine whose data folder a daemon from before the deletion guard holds isn't paired, and its database is left as it was
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And the machine's database is from before the deletion guard
    And another Ladderback holds the machine's data folder
    When a machine named "e2e-laptop" pairs with the token from its terminal
    Then the machine isn't paired, as it can't read whether a prune is deleting, and is told to restart its daemon
    And the machine's database is still from before the deletion guard

  # Only a lock another process holds says another Ladderback has the data
  # folder; a lock that can't be taken at all is said as itself.
  @e2e
  Scenario: A machine whose data folder's lock can't be taken isn't paired, and is told why
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And the machine's data folder's lock file can't be opened
    When a machine named "e2e-laptop" pairs with the token from its terminal
    Then the machine isn't paired, and is told the data folder can't be locked
    And the machine's data folder holds no database

  @e2e
  Scenario: A machine whose data folder another Ladderback holds isn't paired while a prune's marker is kept
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And the machine's database holds the marker of a prune of "demo" that was deleting when its daemon stopped
    And the prune's worker still holds its deletion hold
    And another Ladderback holds the machine's data folder
    When a machine named "e2e-laptop" pairs with the token from its terminal
    Then the machine isn't paired, as a prune of "demo" is deleting, naming its operation

  # One pairing at a time, from the page or the terminal, with the daemon
  # running or not: a pairing keeps its attempt in the machine's database
  # until it ends, and a prune deletes nothing meanwhile (I1, #2215).
  @e2e
  Scenario: A machine with a pairing under way isn't paired again from its terminal
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And the machine's database holds the attempt of a pairing renewed a moment ago
    When a machine named "e2e-laptop" pairs with the token from its terminal
    Then the machine isn't paired, as another pairing of it is under way
    And a prune of the machine that comes to its first delete deletes nothing

  # A pairing whose process died never ends its attempt: ten minutes after
  # its last renewal, it stops nothing.
  @e2e
  Scenario: A machine whose pairing stopped without ending pairs from its terminal ten minutes later, and keeps no attempt
    Given a hub with a pairing token made at its terminal
    And the hub is serving on loopback
    And the machine's database holds the attempt of a pairing renewed 11 minutes ago
    When a machine named "e2e-laptop" pairs with the token from its terminal
    Then the machine is paired and waits for approval
    And a prune of the machine that comes to its first delete may delete

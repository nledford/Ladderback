@e2e @maintenance
Feature: A prune's worker holds a file while it may delete, so a pairing waits for it even after its daemon is gone
  A pairing waits for every prune on the machine that is deleting (I1).
  The daemon marks each one in its database, but a prune's worker can
  outlive its daemon, so the mark counts while the worker holds its
  deletion hold: a file in the data folder it locks from before it asks to
  delete until it exits, which the operating system lets go of however the
  worker ends (#2214).

  Background:
    Given Ladderback is serving on loopback with the plan "home"

  # A prune deletes only after a backup's data is a day old (I2), so no
  # scenario's prune reaches a delete; the engine's own tests run a prune's
  # worker to its hold through the same spawn.
  Scenario: The daemon gives its prunes' workers an owner-only folder for their deletion holds, where pairing looks
    Then the daemon's data folder holds the folder of the prunes' deletion holds, owner-only
    And a mark of a prune whose hold isn't there keeps no pairing from starting and is dropped

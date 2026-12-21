@e2e @maintenance
Feature: A pack gone from storage refuses the prune and needs attention until a check finds it
  A prune keeps the packs its snapshots use and rewrites some of
  them. When one of those is gone from where the repository is stored, or
  isn't the size the index says, the data in it is lost, and a prune could
  lose more: the prune, and its preview, are refused before anything is
  written, with their own code, and the next step is a check (I11). From
  the check that finds a pack gone, or the prune refused for one, the
  repository needs attention until a later check that ran to its end finds
  every pack the index lists (§16, decisions 223 and 231).

  Background:
    Given Ladderback is serving on loopback with the plan "home"

  # I11: a prune that needs a pack gone from storage refuses, and I2: it
  # marks, rewrites and deletes nothing.
  Scenario: A prune of a repository whose pack file is gone from storage fails with its own code and deletes nothing
    Given a repository one of whose packs a snapshot uses was deleted from storage
    And the names of the files in the repository's index and data folders are noted
    When the owner prunes the repository and the prune ends
    Then the prune fails with the code "prune-refused-pack-missing"
    And the repository's index and data files are as they were noted

  # I11: the preview works the plan out as the prune does, and is refused
  # the same way, as a request no retry fixes.
  Scenario: The preview of a prune that needs a pack file gone from storage is refused the same way
    Given a repository one of whose packs a snapshot uses was deleted from storage
    And the names of the files in the repository's index and data folders are noted
    When the owner previews pruning
    Then the preview is refused with status 422 and the code "prune-refused-pack-missing"
    And the repository's index and data files are as they were noted

  # I11: a pack that isn't the size the index says has lost data too, and
  # refuses the prune the same way.
  Scenario: A prune of a repository whose pack file isn't the size its index says is refused the same way
    Given a repository one of whose packs a snapshot uses isn't the size its index says
    And the names of the files in the repository's index and data folders are noted
    When the owner prunes the repository and the prune ends
    Then the prune fails with the code "prune-refused-pack-missing"
    And the repository's index and data files are as they were noted

  # I11 refuses only a prune that needs the pack: one the index only marks
  # for deletion holds nothing a snapshot uses.
  Scenario: A missing pack file only marked for deletion doesn't refuse the prune
    Given a repository whose packs a prune only marked for deletion were deleted from storage
    When the owner previews pruning
    Then the preview answers with the prune's plan
    When the owner prunes the repository and the prune ends
    Then the prune succeeds

  # I11 (decisions 223 and 231): the repository needs attention until a
  # check finds every pack it needs. A check counts the packs gone
  # from storage, and the status summary says so beside the machine's
  # coverage until a later check that ran to its end counts none.
  Scenario: A check that finds a pack gone makes the repository need attention until a check finds them all
    Given a repository one of whose packs a snapshot uses was deleted from storage
    When the owner checks the repository and the check ends
    Then the status summary says the repository needs attention because packs are missing
    When the pack is put back as it was
    And the owner checks the repository and the check ends
    Then the status summary says the repository needs no attention

  # I11: a pack of another size than the index says holds data no
  # read can trust, and counts as missing, as the prune refuses it.
  Scenario: A check that finds a pack of another size makes the repository need attention
    Given a repository one of whose packs a snapshot uses isn't the size its index says
    When the owner checks the repository and the check ends
    Then the status summary says the repository needs attention because packs are missing

  # I11 counts only what a prune would need: a pack the index marks for
  # deletion that is gone from storage holds nothing a snapshot uses.
  Scenario: A pack only marked for deletion that is gone from storage needs no attention
    Given a repository whose packs a prune only marked for deletion were deleted from storage
    When the owner checks the repository and the check ends
    Then the status summary says the repository needs no attention

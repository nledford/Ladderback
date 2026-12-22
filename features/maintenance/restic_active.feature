Feature: A prune waits while restic still writes to the repository
  A repository Ladderback maintains may also be written by restic, run by
  hand or on a schedule of its own. A prune while restic writes could delete
  data a restic backup is about to point at (#2173), so a prune, its review
  and its run alike, is refused before anything is changed while restic
  still writes: while it holds a lock it refreshed in the last 30 minutes,
  or when it made a snapshot after Ladderback's own first one and in the
  last 7 days. Once restic stops, the refusal ends by itself. A snapshot
  restic made before Ladderback's first one is history, not activity. A
  repository in a local folder, or on SFTP, S3, Google Cloud Storage, Azure
  Blob Storage or WebDAV, shows its locks; for one whose locks can't be
  looked at, such as one on a REST server, FTP or B2, the prune goes ahead
  and says so. A lock restic holds refuses the prune even when the listing
  then fails. A scheduled prune refused so also makes the repository need
  attention (features/maintenance/restic_writing_attention.feature).

  Background:
    Given a plan "home" keeping the last 1 snapshot
    And the repository is maintained by this agent
    And the repository holds a snapshot Ladderback made 30 days ago

  Scenario: A prune of a repository restic wrote to this week is refused
    Given the repository holds a snapshot restic made 1 day ago
    When the owner prunes the repository
    Then the prune is refused because restic is still writing to the repository
    And the engine was never asked to prune the repository

  Scenario: The review of a prune of a repository restic wrote to this week is refused before it plans anything
    Given the repository holds a snapshot restic made 1 day ago
    When the owner previews pruning the repository
    Then the prune is refused because restic is still writing to the repository
    And the engine was never asked to plan a prune

  Scenario: The review of a prune on a machine without the repository's lease is refused while restic writes
    Given this agent is paired with a hub that grants it no lease
    And restic holds a lock on the repository
    When the owner previews pruning the repository
    Then the prune is refused because restic is still writing to the repository
    And the engine was never asked to plan a prune

  Scenario: A prune goes ahead once restic stopped more than 7 days ago
    Given the repository holds a snapshot restic made 8 days ago
    When the owner prunes the repository
    Then the engine was asked to prune the repository

  Scenario: A restic snapshot from before Ladderback's first one doesn't hold the prune
    Given the repository holds a snapshot restic made 40 days ago
    When the owner prunes the repository
    Then the engine was asked to prune the repository

  Scenario: A lock restic holds refuses the prune
    Given restic holds a lock on the repository
    When the owner prunes the repository
    Then the prune is refused because restic is still writing to the repository
    And the engine was never asked to prune the repository

  Scenario: A lock restic holds refuses the review of a prune though the repository's listing fails
    Given restic holds a lock on the repository
    And the repository's listing fails
    When the owner previews pruning the repository
    Then the prune is refused because restic is still writing to the repository

  Scenario: A prune whose repository's locks can't be looked at goes ahead and says so
    Given the repository's locks can't be looked at
    When the owner prunes the repository
    Then the engine was asked to prune the repository
    And the operation ends as succeeded with warnings
    And the operation warns that its prune couldn't look for restic's locks

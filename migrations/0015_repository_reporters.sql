-- The hub's record of which repositories each machine has ever reported or
-- held a lease on (§7.3, I1; decision 207): the hub's own claim on a
-- repository, after its start, waits only for the machines recorded here
-- that haven't reported since. Unlike ownership_reports, which holds each
-- machine's last report, a row stays when a later report leaves the
-- repository out. It stays when a person removes the machine, too: the
-- window, not the removal, ends the wait for a machine that may still hold
-- a lease the hub lost (decision 178), so machine_id references no machine.
CREATE TABLE repository_reporters (
  repo_id    TEXT NOT NULL,
  machine_id TEXT NOT NULL,
  PRIMARY KEY (repo_id, machine_id)
) STRICT;

-- What the hub already knows: each machine's last report, and each lease a
-- machine still on the hub holds or held last. A machine removed before
-- this migration is in no window the hub reads at its next start, so a
-- lease it still holds makes it no reporter.
INSERT INTO repository_reporters (repo_id, machine_id)
  SELECT repo_id, machine_id FROM ownership_reports;

INSERT OR IGNORE INTO repository_reporters (repo_id, machine_id)
  SELECT repo_id, holder FROM repository_owners
  WHERE holder IN (SELECT id FROM machines);

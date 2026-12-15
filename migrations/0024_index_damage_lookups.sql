-- The operations that noticed a repository's index incomplete (#2232;
-- §16, decision 223): a warning coded so, which a backup or a check
-- records, and a failure coded so, or a prune refused for it. The status
-- summary looks for the newest of them at every read, for every
-- repository, so each lookup reads only these rows, never the whole log or
-- its warnings.
CREATE INDEX op_warnings_index_incomplete ON op_warnings (op_id) WHERE code = 'repository-index-incomplete';

CREATE INDEX ops_index_damage ON operations (repo_uuid) WHERE error_code IN ('repository-index-incomplete', 'prune-refused-repository-damaged');

-- recovered_at, Unix milliseconds: when the start that ended an operation
-- with no finish time ran (decision 40 leaves finished_at NULL, as when it
-- ended is unknown). It is the latest the operation can have ended by, so
-- what it noticed is dated never before it noticed it. An operation a
-- start ended before this migration is dated by the migration's own time,
-- which is no earlier.
ALTER TABLE operations ADD COLUMN recovered_at INTEGER CHECK (recovered_at >= 0);

UPDATE operations SET recovered_at = unixepoch() * 1000
  WHERE status = 'failed' AND finished_at IS NULL;

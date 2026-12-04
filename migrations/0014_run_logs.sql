-- Each operation's own log on its machine (§9; decision 204, points 1 and
-- 2): the lines its run wrote to the daemon log, masked as the daemon log
-- masked them (I4), numbered within the run from 1 in the order written.
--
-- op_log_runs holds one row per run that wrote a line: written, the lines
-- it numbered (the newest line's number); let_go, how many of them are let
-- go, the oldest past 5,000, and all of them 30 days after the run ended or
-- when the oldest runs' lines go past 50 MB in all; lost, the lines lost
-- while the log was busy, never numbered; bytes, what its kept lines count
-- for against the 50 MB (each line's source and message, in bytes, and a
-- fixed cost for its row). A run keeps its lines numbered from let_go + 1
-- to written, and none when let_go = written.
CREATE TABLE op_log_runs (
  op_id   TEXT PRIMARY KEY NOT NULL REFERENCES operations (id) ON DELETE CASCADE,
  written INTEGER NOT NULL CHECK (written >= 0),
  let_go  INTEGER NOT NULL CHECK (let_go >= 0 AND let_go <= written),
  lost    INTEGER NOT NULL CHECK (lost >= 0),
  bytes   INTEGER NOT NULL CHECK (bytes >= 0)
) STRICT;

-- The runs that keep lines, oldest first: the ones retention looks at.
CREATE INDEX op_log_runs_held ON op_log_runs (op_id) WHERE let_go < written;

-- One kept line: its number in the run (seq), when it was written (ts,
-- Unix milliseconds), its level, the part that wrote it (source) and what
-- it said (line).
CREATE TABLE op_logs (
  op_id  TEXT NOT NULL REFERENCES op_log_runs (op_id) ON DELETE CASCADE,
  seq    INTEGER NOT NULL CHECK (seq >= 1),
  ts     INTEGER NOT NULL CHECK (ts >= 0),
  level  TEXT NOT NULL CHECK (level IN ('error', 'warn', 'info', 'debug', 'trace')),
  source TEXT NOT NULL,
  line   TEXT NOT NULL,
  PRIMARY KEY (op_id, seq)
) STRICT;

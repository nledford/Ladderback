-- A plan's told overdue episode (decision 252, point 7): each plan whose
-- backup.overdue was sent in its current episode, from the plan turning
-- overdue to its next successful backup, with the instant it turned
-- overdue and the plan's last successful backup when it was told, by its
-- operation ID (NULL when it had none): a success that is another
-- operation ends the episode, whatever the clock said. The row goes when
-- the episode ends, and a restart never sends it again. A new table, no
-- data changes.
CREATE TABLE overdue_told (
  plan_id    TEXT PRIMARY KEY NOT NULL,
  overdue_at INTEGER NOT NULL CHECK (overdue_at >= 0),
  against    TEXT
) STRICT;

-- A refusal's own time, from the hub's signed answer, so a machine can
-- date the refusal rather than the pause it first noticed.
ALTER TABLE machine_verdicts ADD COLUMN refused_at INTEGER;

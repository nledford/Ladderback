-- A paired machine's failure in its own words, and its warnings (decision
-- 187): beside an end's code, the code's arguments as the machine typed
-- them (a JSON object) and the engine's own words, masked on the machine
-- and at most 1 KiB; the operation's warnings as a JSON array of codes and
-- counts, at most 16, and how many warnings of other codes there were.
-- Each NULL, and 0, for a report of a release before it, and in the agent's
-- outbox as on the hub.
ALTER TABLE sync_outbox ADD COLUMN args TEXT;
ALTER TABLE sync_outbox ADD COLUMN detail TEXT;
ALTER TABLE sync_outbox ADD COLUMN warnings TEXT;
ALTER TABLE sync_outbox ADD COLUMN more_warnings INTEGER NOT NULL DEFAULT 0 CHECK (more_warnings >= 0);
ALTER TABLE sync_reports ADD COLUMN args TEXT;
ALTER TABLE sync_reports ADD COLUMN detail TEXT;
ALTER TABLE sync_reports ADD COLUMN warnings TEXT;
ALTER TABLE sync_reports ADD COLUMN more_warnings INTEGER NOT NULL DEFAULT 0 CHECK (more_warnings >= 0);

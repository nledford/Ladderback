-- What a machine's `Hello` says pairing changes on it (#2218): the first
-- repositories whose maintenance from it pauses, whether it takes its hub's
-- commands, and the first repositories its report to the hub leaves out,
-- with how many more of each. NULL from a machine before summaries, until
-- its first `Hello`, or when it sent none. A new column on each table, no
-- data changes.
ALTER TABLE machines ADD COLUMN summary_json TEXT
  CHECK (summary_json IS NULL OR json_valid(summary_json));
ALTER TABLE hub_intake ADD COLUMN summary_json TEXT
  CHECK (summary_json IS NULL OR json_valid(summary_json));

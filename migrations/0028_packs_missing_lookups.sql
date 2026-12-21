-- The operations that noticed packs a repository's index lists missing
-- from its storage (#2234, §16, decision 231): a check whose result
-- counts one or more, and a prune refused for one. The status summary
-- looks for the newest of them at every read, for every repository, so
-- each lookup reads only these rows, never the whole log. A summary that
-- isn't JSON is read as noticing nothing, so writing one never fails here
-- and the store still reports the row as corrupt when it reads it.
CREATE INDEX ops_packs_missing ON operations (repo_uuid) WHERE error_code = 'prune-refused-pack-missing' OR CASE WHEN json_valid(summary_json) THEN json_extract(summary_json, '$.packs_missing') END > 0;

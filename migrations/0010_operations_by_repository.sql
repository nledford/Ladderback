-- Each repository's operations of one kind, newest first, by the alias each
-- recorded: the status summary finds a repository's last check, and the
-- newest run of a kind its skipped scheduled runs ask for, through it,
-- rather than reading the whole log back (decision 184, point 7).
CREATE INDEX ops_by_repository ON operations (repo_alias, kind, id DESC);

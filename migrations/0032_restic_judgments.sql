-- What scheduled prunes found of restic (#2446, §16, decision 255, points
-- 10 and 11): the last look of each outcome at each repository under each
-- alias it had, with when the look began and ended, whatever became of the
-- prune after it. `id` gives the order recorded, which a clock set back
-- never changes: a look that replaces one takes the next. The status
-- summary says restic is writing to a repository from the last `active`
-- until a `quiet` recorded after it that began after it ended, which
-- deletes the repository's `active` rows. At most three rows a repository
-- and alias. A new table, no data changes.
CREATE TABLE restic_judgments (
  id         INTEGER PRIMARY KEY,
  repo_uuid  TEXT NOT NULL,
  repo_alias TEXT NOT NULL,
  activity   TEXT NOT NULL CHECK (activity IN ('active', 'quiet', 'locks-unchecked')),
  began_at   INTEGER NOT NULL CHECK (began_at >= 0),
  ended_at   INTEGER NOT NULL CHECK (ended_at >= 0),
  UNIQUE (repo_uuid, repo_alias, activity)
) STRICT;

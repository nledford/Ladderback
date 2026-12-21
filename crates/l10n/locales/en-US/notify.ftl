### The default text of a notification (technical design §11): one message per
### event, sent to a webhook as its `message`, and to an ntfy topic as the
### notification's body. A rule's own template replaces it. No message holds a
### secret, a location or the engine's own words: only the facts of the event.
### A plan's ID, a repository's alias and a code are typed by the user or are
### stable names: they go in as they are.

# A backup started.
# $plan (text): the plan's ID, such as home, or the operation's ID when the backup has no plan.
notify-backup-started = The backup of { $plan } started.

# A backup ended well, with no warning.
# $plan (text): the plan's ID, such as home, or the operation's ID when the backup has no plan.
notify-backup-succeeded = The backup of { $plan } succeeded.

# A backup ended well, but with warnings: files it couldn't read, a hook that warned.
# $plan (text): the plan's ID, such as home, or the operation's ID when the backup has no plan.
notify-backup-warning = The backup of { $plan } succeeded with warnings. Its history says what they were.

# A backup failed.
# $plan (text): the plan's ID, such as home, or the operation's ID when the backup has no plan.
# $code (text): the failure's code, such as operation-failed, or none when it is unknown.
notify-backup-failed = The backup of { $plan } failed ({ $code }).

# A backup failed, and the machine planned one of its retries.
# $plan (text): the plan's ID, such as home, or the operation's ID when the backup has no plan.
# $code (text): the failure's code, such as operation-failed, or none when it is unknown.
# $attempt (number): which retry this is, such as 1.
# $attempts (number): how many retries the plan makes at most, such as 3.
# $at (instant): when the retry runs, read in UTC; the zone's name follows it.
notify-backup-retrying = The backup of { $plan } failed ({ $code }). Retry { $attempt } of { $attempts } runs at { DATETIME($at) } { DATETIME($at, timeZoneName: "short") }.

# A backup the plan's schedule owed didn't run and won't be made up for: the machine was asleep or the agent off at its time on a plan that doesn't make up for missed backups, or a stop or a crash cut it off and it couldn't run again in time.
# $plan (text): the plan's ID, such as home.
# $at (instant): when the backup was to run, read in UTC; the zone's name follows it.
notify-backup-missed = The backup of { $plan } that was to run at { DATETIME($at) } { DATETIME($at, timeZoneName: "short") } was missed, and won't be made up for.

# A plan turned overdue: it missed a scheduled backup, and no backup made up for it within an hour. Sent once until a backup of the plan succeeds; a restart before it is noted that every channel took it sends it once more.
# $plan (text): the plan's ID, such as home.
# $at (instant): when the plan turned overdue, read in UTC; the zone's name follows it.
notify-backup-overdue = { $plan } has been overdue since { DATETIME($at) } { DATETIME($at, timeZoneName: "short") }: it missed a scheduled backup, and no backup has made up for it. You won't be told again until a backup of it succeeds, unless { -brand-name } restarts before it has noted that every channel took this.

# A forget of old snapshots failed.
# $repository (text): the repository's alias, such as nas, or the operation's ID when the machine has none for it.
# $code (text): the failure's code, such as operation-failed, or none when it is unknown.
notify-forget-failed = Forgetting old snapshots in { $repository } failed ({ $code }).

# A prune of a repository failed.
# $repository (text): the repository's alias, such as nas, or the operation's ID when the machine has none for it.
# $code (text): the failure's code, such as operation-failed, or none when it is unknown.
notify-prune-failed = The prune of { $repository } failed ({ $code }).

# A check of a repository failed.
# $repository (text): the repository's alias, such as nas, or the operation's ID when the machine has none for it.
# $code (text): the failure's code, such as operation-failed, or none when it is unknown.
notify-check-failed = The check of { $repository } failed ({ $code }).

# A restore of files from one of a repository's snapshots failed.
# $repository (text): the repository's alias, such as nas, or the operation's ID when the machine has none for it.
# $code (text): the failure's code, such as restore-target-unwritable, or none when it is unknown.
notify-restore-failed = Restoring files from { $repository } failed ({ $code }).

# A paired machine's maintenance of a repository has been paused for 14 days, because it holds no lease on the repository from its hub (technical design §7.3).
# $repository (text): the repository's alias, such as nas.
# $since (instant): since when maintenance is paused, read in UTC; the zone's name follows it.
notify-repo-maintenance-paused = Maintenance of { $repository } from this { -machine } has been paused since { DATETIME($since) } { DATETIME($since, timeZoneName: "short") }, because it holds no lease on the repository from its { -hub }.

# The hub refused this paired machine's claim to maintain a repository, because another machine, named, holds its lease (technical design §7.3, decision 210). Told once each time the claim is refused anew.
# $repository (text): the repository's alias, such as nas.
# $holder (text): the hostname of the machine that holds the repository's lease, such as nas.
notify-repo-claim-rejected = The { -hub } refused this { -machine }'s claim to maintain { $repository }: { $holder } maintains it. Turn maintenance of { $repository } off here, or leave it to the { -hub }.

# The hub refused this paired machine's claim to maintain a repository, because another machine maintains the repository or may still use it, so only the hub may maintain it (technical design §7.3, decision 210). Told once each time the claim is refused anew.
# $repository (text): the repository's alias, such as nas.
notify-repo-claim-rejected-shared = The { -hub } refused this { -machine }'s claim to maintain { $repository }: another { -machine } maintains or may still use it, so only the { -hub } may maintain it. Turn maintenance of { $repository } off here, or leave it to the { -hub }.

# On the hub: the hub refused a paired machine's claim to maintain a repository, because another machine, named, holds its lease (technical design §7.3, decision 210). Told once each time the claim is refused anew.
# $machine (text): the hostname the claiming machine paired under, such as laptop.
# $repository (text): the repository's alias on the hub, or the first 8 digits of its ID when the hub has no entry for it, such as nas.
# $holder (text): the hostname of the machine that holds the repository's lease, such as nas.
notify-machine-claim-rejected = The { -hub } refused a claim by the { -machine } { $machine } to maintain { $repository }: { $holder } maintains it.

# On the hub: the hub refused a paired machine's claim to maintain a repository, because another machine uses the repository, so only the hub may maintain it (technical design §7.3, decision 210). Told once each time the claim is refused anew.
# $machine (text): the hostname the claiming machine paired under, such as laptop.
# $repository (text): the repository's alias on the hub, or the first 8 digits of its ID when the hub has no entry for it, such as nas.
notify-machine-claim-rejected-shared = The { -hub } refused a claim by the { -machine } { $machine } to maintain { $repository }: another { -machine } uses it, so only the { -hub } may maintain it.

# A machine paired with this hub has been offline for 15 minutes: the hub hasn't heard from it since (technical design §7.2, §11).
# $machine (text): the hostname the machine paired under, such as laptop.
# $since (instant): since when the machine is offline, read in UTC; the zone's name follows it.
notify-machine-offline = The { -machine } { $machine } has been offline since { DATETIME($since) } { DATETIME($since, timeZoneName: "short") }.

# A machine paired with this hub, which the hub told was offline, is online again (technical design §7.2, §11).
# $machine (text): the hostname the machine paired under, such as laptop.
# $at (instant): when the machine came back, read in UTC; the zone's name follows it.
notify-machine-online = The { -machine } { $machine } came back online at { DATETIME($at) } { DATETIME($at, timeZoneName: "short") }.

# This machine, paired with a hub and approved, hasn't reached its hub for 15 minutes; the machine sends this itself, through its own rules, since its hub can't (technical design §7.2, §11).
# $machine (text): this machine's hostname, such as laptop.
# $since (instant): when the hub last answered the machine, read in UTC; the zone's name follows it.
notify-hub-unreachable = The { -machine } { $machine } hasn't reached its { -hub } since { DATETIME($since) } { DATETIME($since, timeZoneName: "short") }.

# This machine, which said it couldn't reach its hub, reached it again (technical design §7.2, §11).
# $machine (text): this machine's hostname, such as laptop.
# $at (instant): when the machine reached its hub again, read in UTC; the zone's name follows it.
notify-hub-reachable = The { -machine } { $machine } reached its { -hub } again at { DATETIME($at) } { DATETIME($at, timeZoneName: "short") }.

# This machine's hub refuses its build: one of the two can't read the other's frames; the machine sends this itself, through its own rules, once per streak of refused connections (technical design §7.2, §11; #2031).
# $machine (text): this machine's hostname, such as laptop.
# $since (instant): when the hub first refused the machine's build in this streak, read in UTC; the zone's name follows it.
notify-hub-refused = The { -hub } of the { -machine } { $machine } has refused this { -machine }'s build since { DATETIME($since) } { DATETIME($since, timeZoneName: "short") }: one of them needs upgrading, and the { -machine }'s page says which.

# This machine saw two hubs recovered from one Recovery Kit, a forked recovery; the machine sends this itself, through its own rules, once (technical design §7.2, §11; decision 212).
# $machine (text): this machine's hostname, such as laptop.
# $since (instant): when the machine first saw the two hubs, read in UTC; the zone's name follows it.
# $hub (text): the key fingerprint of the hub this machine follows, or of the one it reached first when it follows neither.
# $number (number): the number of the recovery that led to that hub's key.
# $other (text): the key fingerprint of the other hub.
# $other_number (number): the other hub's recovery number.
notify-hub-forked = The { -machine } { $machine } saw on { DATETIME($since) } { DATETIME($since, timeZoneName: "short") } that two { -hub(form: "other") } were recovered from one Recovery Kit: the { -hub } whose key is { $hub }, under recovery { $number }, and the { -hub } whose key is { $other }, under recovery { $other_number }. It runs nothing in its repositories but checks until a token from the { -hub } you keep pairs it again.

# The hub's Recovery Kit, which holds its recovery seed, was viewed (technical design §11; decision 120). The seed is never in the message.
# $way (text): how it was viewed: page, download or command.
# $user (text): who viewed it: admin, for the signed-in admin, or the name of the operating-system user who ran the command.
# $peer (text): the address it was viewed from; none for the command.
# $at (instant): when it was viewed, read in UTC; the zone's name follows it.
notify-hub-recovery-kit-viewed = { $way ->
        [page] The { -hub }'s Recovery Kit was shown on its page to { $user } from { $peer } at { DATETIME($at) } { DATETIME($at, timeZoneName: "short") }.
        [download] The { -hub }'s Recovery Kit was downloaded by { $user } from { $peer } at { DATETIME($at) } { DATETIME($at, timeZoneName: "short") }.
       *[command] The { -hub }'s Recovery Kit was shown by { "ladderback recovery-kit" } to the user { $user } at { DATETIME($at) } { DATETIME($at, timeZoneName: "short") }.
    }

# The hub's Recovery Kit was confirmed: the person typed back one group of its recovery seed, and the hub deleted its copy of the seed (technical design §11; decision 120). The seed is never in the message.
# $way (text): where it was confirmed: page or command.
# $user (text): who confirmed it: admin, for the signed-in admin, or the name of the operating-system user who ran the command.
# $peer (text): the address it was confirmed from; none for the command.
# $at (instant): when it was confirmed, read in UTC; the zone's name follows it.
notify-hub-recovery-kit-confirmed = { $way ->
        [page] The { -hub }'s Recovery Kit was confirmed on its page by { $user } from { $peer } at { DATETIME($at) } { DATETIME($at, timeZoneName: "short") }, and the { -hub } deleted its copy of the recovery seed.
       *[command] The { -hub }'s Recovery Kit was confirmed by { "ladderback recovery-kit --confirm" } as the user { $user } at { DATETIME($at) } { DATETIME($at, timeZoneName: "short") }, and the { -hub } deleted its copy of the recovery seed.
    }

### The title of a notification of each event (technical design §11): the
### line an ntfy topic shows above the message, on a phone's lock screen too.
### A short sentence that names what happened, with nothing of the event's
### facts in it: the message says which plan or repository it was.

# The title of a notification that a backup started.
notify-title-backup-started = Backup started

# The title of a notification that a backup ended well, with no warning.
notify-title-backup-succeeded = Backup succeeded

# The title of a notification that a backup ended well, but with one or more warnings.
notify-title-backup-warning = Backup finished with warnings

# The title of a notification that a backup failed.
notify-title-backup-failed = Backup failed

# The title of a notification that a backup failed and the machine will run it again.
notify-title-backup-retrying = Backup will be retried

# The title of a notification that a backup the schedule owed was missed.
notify-title-backup-missed = Backup missed

# The title of a notification that a plan is overdue: it missed a scheduled backup that no backup made up for.
notify-title-backup-overdue = Backup overdue

# The title of a notification that a forget of old snapshots failed.
notify-title-forget-failed = Forgetting old snapshots failed

# The title of a notification that a prune of a repository failed.
notify-title-prune-failed = Prune failed

# The title of a notification that a check of a repository failed.
notify-title-check-failed = Check failed

# The title of a notification that a restore of files from a snapshot failed.
notify-title-restore-failed = Restore failed

# The title of a notification that a paired machine's maintenance of a repository has been paused for 14 days for want of a lease from its hub.
notify-title-repo-maintenance-paused = Maintenance paused

# The title of a notification that a paired machine's hub refused its claim to maintain a repository, because another machine maintains or uses it.
notify-title-repo-claim-rejected = Maintenance claim refused

# The title of a notification that a machine paired with this hub has been offline for 15 minutes.
notify-title-machine-offline = Machine offline

# The title of a notification that a machine paired with this hub, told as offline, is online again.
notify-title-machine-online = Machine back online

# The title of a notification that this machine hasn't reached its hub for 15 minutes.
notify-title-hub-unreachable = Hub unreachable

# The title of a notification that this machine, which said it couldn't reach its hub, reached it again.
notify-title-hub-reachable = Hub reachable again

# The title of a notification that this machine saw two hubs recovered from one Recovery Kit.
notify-title-hub-forked = Two hubs recovered from one Recovery Kit

# The title of a notification that this machine's hub refuses its build.
notify-title-hub-refused = Hub refuses this machine's build

# The title of a notification that the hub's Recovery Kit was viewed.
notify-title-hub-recovery-kit-viewed = Recovery Kit viewed

# The title of a notification that the hub's Recovery Kit was confirmed.
notify-title-hub-recovery-kit-confirmed = Recovery Kit confirmed

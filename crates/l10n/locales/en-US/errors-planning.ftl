# The request names a plan the configuration does not have.
# $plan (text): the plan's ID, such as home.
error-plan-unknown = There is no plan { $plan }. Add it to the configuration, or choose a plan that exists.

# A backup of a plan was started by hand while a backup of the same plan was already waiting for its turn, so no other was queued. The waiting one backs up the files as they are when it starts.
# $plan (text): the plan's ID, such as home.
error-plan-run-waiting = A backup of plan { $plan } is already waiting for its turn, so no other was started. It will back up the files as they are when it starts.

# A plan sent from the Plans page is not one the configuration file would load, so nothing was saved.
# $field (text): the plan's setting at fault, as its key in the configuration file, such as schedule.cron, id, repository or sources.
# $problem (text): what is wrong with it, one of { "missing" }, { "unknown-key" }, { "wrong-type" }, { "invalid" }, { "taken" }, { "unknown-repository" } or { "no-sources" }.
error-plan-invalid = { $problem ->
    [missing] The plan needs its { $field }, so it was not saved. Fill it in, then save again.
    [unknown-key] A plan has no setting { $field }, so it was not saved. Remove it, then save again.
    [wrong-type] The plan's { $field } is not the kind of value that setting takes, so the plan was not saved. Correct it, then save again.
    [taken] Another plan already has this { $field }, so the plan was not saved. Choose another, then save again.
    [unknown-repository] The plan's { $field } is not a { -repository } { -brand-name } has, so the plan was not saved. Choose one that exists, then save again.
    [no-sources] The plan's { $field } are empty, so it would back up nothing and was not saved. Add a folder or a file to back up, then save again.
   *[invalid] The plan's { $field } is not a value that setting takes, so the plan was not saved. Correct it, then save again.
  }

# A plan was not deleted, because a notification rule names it: the configuration would no longer load.
# $plan (text): the plan's ID, such as home.
# $rule (text): the notification rule's name, such as failures.
error-plan-in-use = The notification rule { $rule } names the plan { $plan }, so the plan was not deleted. Remove the plan from that rule, then delete it again.

# A backup, or a plan dry run, was not started: the plan's sources hold the data folder, which holds a secret key file, and the folder's path is not valid UTF-8, so the key files can't be left out of it.
error-key-files-not-left-out = This was not started: the plan's backup would take the secret key files in the data folder, and { -brand-name } can't leave them out because the folder's path isn't valid UTF-8. Move the data folder to a path in UTF-8, or take the folder that holds it out of the plan's sources.

# A proposal of configuration changes holds no change, so nothing was kept.
error-proposal-empty = The proposal holds no change, so it was not kept. Propose at least one change.

# A change of a proposal is not one the configuration takes, so nothing was kept.
# $change (count): the change's place in the proposal, from 1.
# $field (text): the plan's setting at fault, as its key in the configuration file, such as id, repository or sources.
# $problem (text): what is wrong with it, one of { "missing" }, { "unknown-key" }, { "wrong-type" }, { "invalid" }, { "taken" }, { "unknown-repository" }, { "no-sources" }, { "unknown-plan" }, { "in-use" } or { "hooks" }.
error-proposal-invalid = { $problem ->
    [unknown-plan] Change { $change } of the proposal names a plan the configuration doesn't have, so the proposal was not kept. Correct it, then propose again.
    [in-use] Change { $change } of the proposal removes a plan a notification rule names, so the proposal was not kept. Correct it, then propose again.
    [hooks] Change { $change } of the proposal gives a plan hooks it doesn't have, so the proposal was not kept. A proposal can't add, change or remove hooks yet: propose the plan with the hooks it has, or none for a new plan.
   *[other] The { $field } of change { $change } of the proposal is not one the configuration takes, so the proposal was not kept. Correct it, then propose again.
  }

# A proposal is larger than a proposal may be, so nothing was kept.
# $what (text): what is over its limit, { "changes" } or { "rationale" }.
# $limit (count): how many changes, or characters of rationale, a proposal may hold.
error-proposal-too-large = { $what ->
    [rationale] The proposal's rationale is longer than { $limit } characters, so the proposal was not kept. Shorten it, then propose again.
   *[other] The proposal holds more than { $limit } changes, so it was not kept. Split it, then propose again.
  }

# The proposer has as many proposals pending as it may.
# $limit (count): how many proposals one proposer may have pending.
error-proposal-limit = { $limit } proposals are pending already, so this one was not kept. Withdraw one, or wait until one expires, then propose again.

# The request names a proposal the asker can't see, or that isn't kept.
# $proposal (text): the proposal's ID.
error-proposal-unknown = There is no proposal { $proposal }. Choose a proposal from the list of proposals.

# A proposal that is not pending was asked to be withdrawn, approved or rejected.
# $status (text): the proposal's status, one of { "applying" }, { "applied" }, { "failed" }, { "rejected" }, { "withdrawn" }, { "expired" } or { "stale" }.
error-proposal-not-pending = { $status ->
    [applying] The proposal is being applied, so nothing more was done to it.
    [applied] The proposal has been applied, so nothing more was done to it.
    [failed] The proposal failed to apply, so nothing more was done to it.
    [rejected] The proposal was rejected, so nothing more was done to it.
    [withdrawn] The proposal was withdrawn, so nothing more was done to it.
    [expired] The proposal has expired, so nothing more was done to it.
   *[other] The proposal has gone stale, as a change of it no longer applies, so nothing more was done to it.
  }

# The configuration file changed since the page showed the proposal, so nothing was applied.
error-proposal-changed = The configuration file changed since this proposal was shown, so nothing was applied. Review the proposal again, then approve it if it still looks right.

# The proposal holds a change that could delete snapshots, which is approved only with the forget preview the person saw, and the approval brought none.
error-proposal-needs-forget-preview = This proposal holds a change that could delete snapshots, so it was not approved. Show what it would forget first, then approve it from that preview if it still looks right.

# What the proposal would forget, read again as it was approved, isn't what the forget preview showed, or a repository it touches couldn't be read; nothing was applied.
error-proposal-forget-preview-changed = What this proposal would forget has changed since you previewed it, or a repository it touches couldn't be read again, so nothing was applied. Show what it would forget again, then approve it if it still looks right.

# The proposer made as many proposals in the last hour as it may.
# $seconds (count): how long until it may propose again.
error-proposal-rate = { $seconds ->
    [one] This proposer made as many proposals in the last hour as it may, so this one was not kept. Propose again in 1 second.
   *[other] This proposer made as many proposals in the last hour as it may, so this one was not kept. Propose again in { $seconds } seconds.
  }

# A person rejected one of the proposer's proposals a short while ago.
# $seconds (count): how long until it may propose again.
error-proposal-after-rejection = { $seconds ->
    [one] A person rejected one of this proposer's proposals a moment ago, so this one was not kept. Read the reasons given, then propose again in 1 second.
   *[other] A person rejected one of this proposer's proposals a moment ago, so this one was not kept. Read the reasons given, then propose again in { $seconds } seconds.
  }

# A rejection's reasons don't fit its proposal.
# $problem (text): { "count" } when the number of reasons isn't the number of changes, { "too-long" } when one reason is too long.
# $change (count): with { "count" }, how many changes the proposal has; with { "too-long" }, the change whose reason is too long, from 1.
error-proposal-reasons = { $problem ->
    [count] { $change ->
        [one] Give one reason for the proposal's one change, even an empty one, then reject it again.
       *[other] Give one reason for each of the proposal's { $change } changes, even an empty one, then reject it again.
      }
   *[other] The reason for change { $change } is longer than 1000 characters. Shorten it, then reject the proposal again.
  }

# The proposals could not be read or kept; the daemon's log says why.
error-proposals-unavailable = { -brand-name } could not read or keep the proposals. Its log says why; check the data folder and try again.

# Another plan dry run is running; dry runs run one at a time.
error-dry-run-busy = Another plan dry run is running, and they run one at a time. Try again when it has finished.

# A backup is running or waiting, so the plan dry run did not start.
error-dry-run-gives-way = A backup is running or waiting, and a plan dry run gives way to backups. Try again when the backups have finished.

# The proposer started as many plan dry runs in the last hour as it may.
# $seconds (count): how long until it may start another.
error-dry-run-rate = { $seconds ->
    [one] This client started as many plan dry runs in the last hour as it may. Try again in 1 second.
   *[other] This client started as many plan dry runs in the last hour as it may. Try again in { $seconds } seconds.
  }

# A path the draft plan reads is outside the dry-run allowlist, or could not be resolved, or a marker it names is not a file name alone; the message never says which.
# $setting (text): the plan's setting, as its key in the configuration file: { "sources" }, { "glob-files" }, { "iglob-files" } or { "exclude-if-present" }.
# $entry (count): the entry of that setting, from 1.
error-dry-run-not-allowed = Entry { $entry } of the plan's { $setting } would read outside the { -dry-run-allowlist }, so nothing was read. Give a path within it, and a marker by its name alone, or ask a person to add the folder on the Settings page.

# For this setting of the draft plan, rustic would read files in the folders above the plan's sources, outside the dry-run allowlist, so the dry run read nothing.
# $setting (text): the plan's setting, as its key in the configuration file: { "custom-ignorefiles" }, { "git-ignore" } or { "no-require-git" }.
error-dry-run-reads-above = For the plan's { $setting }, rustic would read files in the folders above its sources, outside the { -dry-run-allowlist }, so nothing was read. Leave { $setting } out of the draft to dry-run the rest.

# The engine cannot apply the draft plan's source filter, as a backup could not.
error-dry-run-filter = The plan's source filter can't be applied, so the plan dry run did not run. Correct its excludes, then try again.

# The walk of the plan dry run failed; the daemon's log says why.
error-dry-run-failed = The plan dry run failed. { -brand-name }'s log says why.

# A folder of the dry-run allowlist is not an absolute path, so the list was not saved.
# $entry (count): the folder's place in the list, from 1.
error-dry-run-folder-invalid = Folder { $entry } of the { -dry-run-allowlist } is not an absolute path, so the list was not saved. Give the full path, then save again.

# The dry-run allowlist holds more folders than it may, so it was not saved.
# $limit (count): how many folders it may hold.
error-dry-run-allowlist-too-long = The { -dry-run-allowlist } may hold at most { $limit } folders, so it was not saved. Remove some, then save again.


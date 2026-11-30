## The "Pending changes" page (decision 89): the proposals an AI agent made
## through the API, each approved or rejected as a whole by a person.

# The "Pending changes" page's title, as the browser's tab and history show it.
ui-proposals-title = Pending changes – { -brand-name }

# The "Pending changes" page's heading: its one main heading, which also names the list of proposals.
ui-proposals-heading = Pending changes

# What the "Pending changes" page is for, under its heading.
ui-proposals-body = An AI agent, or another program with an API token, can propose changes to the configuration. Nothing changes until you approve a proposal as a whole here. Reject one to tell the AI agent why, change by change.

# Said under the heading while sign-in is off, as decision 89 requires: nothing then tells a person's browser from a program's request. The Admin password tab is the tab of Settings named as `ui-admin-password-heading` words it; a password set there turns sign-in on only after a restart.
ui-proposals-sign-in-off = Sign-in is off, so approving here is a convenience, not a safety boundary: a program that can reach { -brand-name } could approve its own proposal. To make approval yours alone, set an admin password in the Admin password tab of Settings and restart { -brand-name }.

# Said in the list's place when no proposal is pending.
ui-proposals-none = No proposal is pending.

# The button that opens a pending proposal an API token made.
# $proposal (text): the proposal's ID.
# $proposer (text): the label of the API token that proposed it.
ui-proposals-review = Review proposal { $proposal } from { $proposer }

# The button that opens a pending proposal made with no API token, as with sign-in off.
# $proposal (text): the proposal's ID.
ui-proposals-review-no-token = Review proposal { $proposal }, made without an API token

# The heading of the proposal opened on the page.
# $proposal (text): the proposal's ID.
ui-proposal-heading = Proposal { $proposal }

# The heading of what the proposal's changes do, which Ladderback writes, never the AI agent.
ui-proposal-summary-heading = What it changes

# A line of the summary: the proposal adds a plan.
# $plan (text): the plan's ID.
ui-proposal-adds-plan = Adds the plan { $plan }.

# A line of the summary: the proposal changes a plan, followed by a list of the settings it changes.
# $plan (text): the plan's ID.
ui-proposal-changes-plan = Changes these settings of the plan { $plan }:

# A line of the summary: the proposal removes a plan. Its snapshots stay in the repository.
# $plan (text): the plan's ID.
ui-proposal-removes-plan = Removes the plan { $plan }. Its { -snapshot(form: "other") } stay in the { -repository }.

# A setting a changed plan's summary line lists: the repository it backs up to.
ui-proposal-setting-repository = its { -repository }

# A setting a changed plan's summary line lists: the host its snapshots are recorded as taken on.
ui-proposal-setting-host = its host

# A setting a changed plan's summary line lists: the label its snapshots get.
ui-proposal-setting-label = its label

# A setting a changed plan's summary line lists: the folders it backs up.
ui-proposal-setting-sources = the folders it backs up

# A setting a changed plan's summary line lists: the tags its snapshots get.
ui-proposal-setting-tags = its tags

# A setting a changed plan's summary line lists: when it runs.
ui-proposal-setting-schedule = its schedule

# A setting a changed plan's summary line lists: what happens when a run is due while one is going.
ui-proposal-setting-overlap = what happens when runs overlap

# A setting a changed plan's summary line lists: how a failed run is tried again.
ui-proposal-setting-retry = how a failed run is tried again

# A setting a changed plan's summary line lists: what it leaves out of a backup.
ui-proposal-setting-filter = what it leaves out

# A setting a changed plan's summary line lists: which snapshots it keeps.
ui-proposal-setting-retention = which { -snapshot(form: "other") } it keeps

# The heading of the AI agent's own rationale, shown apart from the summary, as its words, not Ladderback's.
ui-proposal-rationale-heading = The AI agent's words

# Said in the rationale's place when the AI agent gave none.
ui-proposal-rationale-none = The AI agent gave no reason.

# Said when the configuration file has changed since the proposal was made, by a comment edit for example; the diff is rebuilt against the file as it is now.
ui-proposal-changed-since = The configuration file has changed since this proposal was made. The changes below are worked out again against the file as it is now.

# How often a person rejected the proposals of whoever made this one.
# $count (count): how many of its kept proposals were rejected.
ui-proposal-rejected-before = { $count ->
    [0] None of this proposer's proposals was rejected before.
    [one] One of this proposer's proposals was rejected before.
   *[other] { $count } of this proposer's proposals were rejected before.
}

# The heading of the exact changes to the configuration file, with each secret it holds shown as ***.
ui-proposal-diff-heading = Changes to the configuration file

# Said in the place of Approve for a proposal that could delete snapshots, until the person shows its forget preview: approving it comes with that preview.
ui-proposal-needs-forget-preview = This proposal could delete { -snapshot(form: "other") }. Show what it would forget first: you can approve it once the forget preview shows which ones would go.

# Said in the place of Approve once the forget preview couldn't read a repository the proposal touches: it can be approved only from a preview that read them all.
ui-proposal-forget-preview-unread = A repository this proposal touches couldn't be read, so it can't be approved from this preview. Show what it would forget again once the repository can be read.

# The button that reads what the open proposal would change about the snapshots retention forgets, in each repository it touches.
ui-proposal-forget-preview = Show what it would forget

# Said while the forget preview reads the repositories.
ui-proposal-forget-previewing = Reading what it would forget…

# The heading of the forget preview.
ui-proposal-forget-heading = What it would forget

# The heading of one repository in the forget preview.
# $repository (text): the repository's alias, such as demo.
ui-proposal-forget-repository = Repository { $repository }

# Said of a repository this machine maintains neither before nor after the proposal.
ui-proposal-forget-not-maintained = { -brand-name } doesn't maintain this { -repository }, before or after the proposal, so its retention forgets nothing there.

# Said of a repository this machine doesn't maintain now.
ui-proposal-forget-before-not-maintained = Now, { -brand-name } doesn't maintain this { -repository }, so its retention forgets nothing there.

# Said of a repository this machine wouldn't maintain after the proposal.
ui-proposal-forget-after-not-maintained = After the proposal, { -brand-name } wouldn't maintain this { -repository }, so its retention would forget nothing there.

# Said of a repository where no plan owns any snapshots now.
ui-proposal-forget-before-no-snapshots = Now, no plan owns any { -snapshot(form: "other") } in this { -repository }, so retention forgets nothing there.

# Said of a repository where no plan would own any snapshots after the proposal.
ui-proposal-forget-after-no-snapshots = After the proposal, no plan would own any { -snapshot(form: "other") } in this { -repository }, so retention would forget nothing there.

# Said of a repository where a forget is refused now, so it forgets nothing, because a plan's policy keeps nothing.
# $plan (text): the plan's ID.
ui-proposal-forget-before-keeps-nothing = Now, a forget in this { -repository } is refused, because the policy of the plan { $plan } keeps nothing, so retention forgets nothing there.

# Said of a repository where a forget would be refused after the proposal, so it would forget nothing, because a plan's policy would keep nothing.
# $plan (text): the plan's ID.
ui-proposal-forget-after-keeps-nothing = After the proposal, a forget in this { -repository } would be refused, because the policy of the plan { $plan } would keep nothing, so retention would forget nothing there.

# What retention forgets of one plan now.
# $plan (text): the plan's ID. $remove (count): how many of its snapshots retention forgets. $total (count): how many it owns.
ui-proposal-forget-before =
    { $total ->
        [one] Now, retention forgets { $remove } of the 1 { -snapshot(form: "one") } of the plan { $plan }.
       *[other] Now, retention forgets { $remove } of the { $total } { -snapshot(form: "other") } of the plan { $plan }.
    }

# What retention would forget of one plan after the proposal.
# $plan (text): the plan's ID. $remove (count): how many of its snapshots retention would forget. $total (count): how many it would own.
ui-proposal-forget-after =
    { $total ->
        [one] After the proposal, retention would forget { $remove } of the 1 { -snapshot(form: "one") } of the plan { $plan }.
       *[other] After the proposal, retention would forget { $remove } of the { $total } { -snapshot(form: "other") } of the plan { $plan }.
    }

# Said when the proposal forgets neither more nor less in the repository.
ui-proposal-forget-same = The proposal changes nothing retention forgets in this { -repository }.

# The caption of the snapshots the proposal would forget that retention keeps now.
# $plan (text): the plan's ID. $count (count): how many.
ui-proposal-forgets-more =
    { $count ->
        [one] After the proposal, retention would forget 1 { -snapshot(form: "one") } of the plan { $plan } that it keeps now
       *[other] After the proposal, retention would forget { $count } { -snapshot(form: "other") } of the plan { $plan } that it keeps now
    }

# The caption of the snapshots retention forgets now and would keep after the proposal.
# $plan (text): the plan's ID. $count (count): how many.
ui-proposal-forgets-less =
    { $count ->
        [one] After the proposal, retention would no longer forget 1 { -snapshot(form: "one") } of the plan { $plan }
       *[other] After the proposal, retention would no longer forget { $count } { -snapshot(form: "other") } of the plan { $plan }
    }

# The heading of the part of the page that approves the proposal.
ui-proposal-approve-heading = Approve

# The label of the step-up field with sign-in off: the proposal's short ID confirms the approval.
ui-proposal-id = Proposal ID

# The step-up field's hint with sign-in off, before the short ID shown to copy.
ui-proposal-id-hint = Type or paste this proposal's short ID to confirm:

# The button that approves the proposal as the page shows it.
ui-proposal-approve = Approve the proposal

# Said beside Approve while the approval is applied.
ui-proposal-approving = Applying the proposal…

# The step-up field's error with sign-in off, when what was typed is not the proposal's short ID. Nothing was applied.
# $length (count): how many characters the short ID has.
ui-proposal-wrong-id = That is not this proposal's ID, so nothing was applied. Type or paste the { $length } characters shown above.

# The step-up field's error with sign-in on, when what was typed is not the admin password. Nothing was applied.
ui-proposal-wrong-password = That is not the admin password, so nothing was applied. Type it again, or fill it in from your password manager.

# Announced once the proposal is applied.
# $proposal (text): the proposal's ID.
ui-proposal-applied = Proposal { $proposal } is applied, and the configuration file is saved.

# The heading of the part of the page that rejects the proposal.
ui-proposal-reject-heading = Reject

# What rejecting does, under its heading.
ui-proposal-reject-body = Give a reason for each change you want done another way. The AI agent reads them and can propose again.

# The field for the reason a change is rejected.
# $change (count): the change's place in the proposal, from 1.
ui-proposal-reason = Reason for change { $change } (optional)

# The hint under each reason field: what the AI agent does with it.
ui-proposal-reason-hint = What should this change do differently? Leave it blank if the change is fine as it is.

# The button that rejects the proposal with the reasons typed.
ui-proposal-reject = Reject the proposal

# Said beside Reject while the rejection is sent.
ui-proposal-rejecting = Rejecting the proposal…

# Announced once the proposal is rejected.
# $proposal (text): the proposal's ID.
ui-proposal-rejected = Proposal { $proposal } is rejected. The AI agent can read your reasons.

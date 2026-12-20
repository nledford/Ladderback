# Decision 254: How does a set-and-forget plan remove its old snapshots, and who confirms what it removes?

**Recommended is the default strategy for a new plan: hourly backups, a keep policy of counts, and an automatic forget after the plan's successful backup, at most once in 24 hours, recorded as `auto-forget = true` on the plan. An automatic forget removes a snapshot only under a confirmed policy: one a person confirmed against its preview, or one equal to a Recommended preset the build ships, for the plan's snapshots taken since the daemon first saw it with automatic forget on and that preset's values. Anything else is held, and the repository needs attention. Customized plans keep today's rule and may opt in. After 1.0, `ladderback plan review-forget <plan>` confirms a policy from a terminal or a script, never on a bare `--yes`** (decided by the maintainer 2026-12-01 on #1395 and 2026-12-19 on #1909, and 2026-12-20 on point 7's moment, recorded 2026-12-20; §6.1, §7.3, I2, I6; #1395, #1909).

**Not built.** It comes with #1395, in M14; nothing of it is built. Until then decision 44's rule holds as written: every forget is confirmed by a person who saw its preview.

## Why

A person who doesn't know how to set up backups gets, today, a plan with no schedule and no keep policy, and a forget only by hand. A scheduled prune frees only what forgotten snapshots held, so a set-and-forget repository only grows. Time Machine, Arq, Kopia and Backrest all thin their history on their own, with no confirmation each run. On 2026-12-11 a person trimmed a shared repository with the rustic CLI and no host filter, so one machine's retention applied to every machine's snapshots (#2168): automatic forget removes the main reason to do that.

A plan saved in the web UI confirms its policy on save. A Recommended plan written in `config.toml`, by hand, Ansible, Nix or an AI agent, has no such step, and the daemon listens on loopback by default, so its first automatic forget, on day 2, would be held until someone reaches the web UI. No comparable product asks a person to confirm its own default retention; the preset is a reviewed artifact, chosen by the project and never changed under a plan (#1909).

## The decision

1. **The choice.** The New plan form, and the first-launch guide's step, open on **Recommended**, preselected, beside **Customize**, which shows today's fields. The choice is named Recommended, never "Time Machine". Automatic forget is on by default only under Recommended; a plan created under Customize starts with it off and may turn it on.
2. **What Recommended sets.** An hourly schedule, `0 * * * *`, with `jitter = "5m"` and catch-up; `keep-hourly = 24`, `keep-daily = 30`, `keep-weekly = -1`, counts rather than #388's `keep-within-*`, so time away never thins history; weekly snapshots kept until #1408 offers removal on low space. Backups and maintenance run on any power; AC-only maintenance that waits rather than skips is #1908. A created repository's check and prune are decision 184's point 8. Its sources are decided with #1395's values (#1394), not here.
3. **How a plan records it.** `auto-forget = true`, on the plan's table, outside `[plans.retention]`, written only when on. There is no preset marker: whether a plan is Recommended is worked out from its values. An imported rustic profile never turns it on; an export can't carry it and names it among what the profile leaves out.
4. **When it runs.** After a successful backup of the plan, when no automatic forget of the plan ran in the last 24 hours, in the maintenance queue (I7). It selects as a forget by hand does: only this machine's plan's group, by both tags. At its turn it reads the configuration and the repository once, and judges what its confirmation covers on the same selection it removes, so a policy changed while it waited is judged as changed. It is refused where a run by hand is: not maintained here, no live lease on a paired machine ([decision 151](151-a-paired-machine-maintains-only-under-its-hubs-lease.md)), a copied data folder, a write-only location. A refusal is a line in the log and isn't recorded as having run, so the next successful backup tries again.
5. **What it records.** Each automatic forget is an operation of kind `forget` with the trigger `after-backup`, even when it removes nothing. Its failure tells `forget.failed`. The status summary's plan entry carries `auto-forget`, the last automatic forget and a held run's reason.
6. **A person confirms a policy once.** Saving a plan with `auto-forget` on whose policy, repository or `auto-forget` changed shows what the next automatic forget would remove, and saving confirms it. The plan's keep policy and repository ID, as last confirmed, are kept in SQLite. A repository that can't be read at save leaves the policy unconfirmed. The daemon clears a stored confirmation when it sees `auto-forget` off for the plan, so turning it on again needs a new one. Customizing a Recommended plan keeps automatic forget on, and its save confirms the new policy.

7. **A shipped preset confirms itself, for snapshots taken under it.** A plan whose keep policy equals a Recommended preset version the build ships, as the domain's `RetentionPolicy` compares them (an explicit `0`, or a span in other units, is a different policy), with `auto-forget = true`, has its policy confirmed by the preset. That covers only the plan's snapshots taken after the daemon first saw the plan with `auto-forget` on and its policy equal to that preset version. The moment is kept in SQLite and cleared whenever either stops holding; when it is missing, as in a new database, the preset covers nothing. The maintainer chose this moment on 2026-12-20, narrowing his #1909 wording, "snapshots taken after automatic forget was first seen on for that plan".
8. **Anything else is held.** An automatic forget that would remove a snapshot no confirmation covers is held, not run: a skipped run of the plan, with the reason `policy-unconfirmed`, and the repository needs attention at once, with **Review the forget**, whose confirmation confirms the policy. A held run gives the plan #1456's "needs review" state, and the hub learns of it through `PlansSnapshot`'s skipped runs. A run that would remove nothing runs. There is no percentage backstop.
9. **A later release never changes a plan.** Every released preset version stays in every later build, unchanged, and a test pins each version's values. A plan that matches an earlier version reads "An earlier recommendation", with **Use the current recommendation**, which opens the save's review.
10. **Where a person confirms.** In the web UI only, until #1909 ships after 1.0: `ladderback plan review-forget <plan>` shows decision 44's preview and confirms the plan's policy, as the web UI's review does, through the same use case. With no terminal, `--json` prints the preview and its `selection`, and `--confirm <selection>` confirms only if the preview's selection is still that set. There is no bare `--yes`.
11. **Proposals and the hub.** An AI agent's proposal that turns `auto-forget` on, or changes the keep policy or repository of a plan that has it, could delete snapshots and is approved only from its forget preview ([decision 89](89-agent-proposed-setup.md)). Approving a proposal confirms no policy: the plan's first automatic forget that would remove a snapshot is held and asks for a review. No hub confirms a machine's forget until #572 decides how the hub manages forget; I9 is unchanged.

## What it amends, once built

- **[Decision 44](44-reviewing-maintenance-before-it-runs.md):** every forget is confirmed by a person who saw its preview, except an automatic forget under a policy a person confirmed against a preview (point 6), or one a shipped preset confirms (point 7). An automatic forget carries no `selection`, as decision 44 allows for a run that "selects as it finds the repository". What a person reviewed is still what a forget they start removes.
- **[Decision 184](184-maintenance-runs-on-its-own-schedule.md), point 10:** forget still isn't on the repository's schedule; it runs after a plan's backup, for plans with `auto-forget`.
- **§7.3, "Preview first":** names both exceptions.
- **[Decision 96](96-plans-edited-in-the-ui.md):** the plan form gains the choice, the checkbox **Remove old snapshots on its own**, and the save's review.
- **Decision 89:** turning `auto-forget` on, or changing the keep policy or repository of a plan that has it, is a change that could delete snapshots; approving it confirms no policy.

## Why the invariants hold

- **I6.** A confirmation decides only whether an automatic forget may run without a person, never what it selects. The run selects only this machine's plan's group, by both tags ([decision 8](08-linking-snapshots-to-plans.md)), so every snapshot it can remove is one the plan owns. Point 7's moment keeps snapshots taken before the plan ran under the preset from being removed unreviewed.
- **I2.** Prune still never deletes instantly; a forget removes snapshot files only, and their data waits for prune's `keep-delete`.
- **I1.** It runs only where the repository is maintained here, under the hub's lease on a paired machine.

## Rejected

- **A forget after every backup, on the repository's schedule, or as the weekly prune's first step:** 24 operations a day; two settings at two levels; a week of hourly snapshots lingering.
- **`preset = "recommended"` with no values,** which lets a release change what is deleted, **or beside the values,** which a hand edit can make lie.
- **A percentage backstop:** a threshold low enough to matter misfires on ordinary days, and point 8 covers a changed policy.
- **Customizing turns automatic forget off:** a silent change, after which the repository grows.
- **#388's `keep-within-*` values:** a laptop back after a month away would lose most of its daily snapshots, and the form has no fields for them.
- **The preset covering everything since `auto-forget` was first seen on,** #1909's first wording: a plan confirmed with `keep-daily = 90` in January and edited to the preset in June would lose two months of daily snapshots nobody reviewed under the preset, and one turned off in February and on again in June would be thinned of its February-to-June snapshots.
- **A confirmation fingerprint in `config.toml`:** consent kept in a second place, in a file the daemon rewrites. **Remote confirmation from the hub:** it needs I9 amended; #572 is its home.

## First failing tests

In `features/maintenance/automatic_forget.feature`, untagged, on the fake clock:

- A Recommended plan written in `config.toml`, never reviewed, with hourly snapshots for 30 hours all taken since: a successful backup trims its hourly snapshots older than 24 hours, and the repository doesn't need attention.
- A plan with `keep-daily = 90` and automatic forget, confirmed in January, edited by hand to the preset in June: its next automatic forget removes nothing from before June, and is held for a review.
- A Recommended plan whose automatic forget is turned off in February and on again in June: nothing taken before June is removed without a review.
- A plan confirmed in the web UI, its automatic forget turned off and on again by hand: its next automatic forget that would remove a snapshot is held for a review.
- A covered automatic forget waits behind a check while `keep-daily` is edited from 30 to 7: at its turn it is held, not run.
- An automatic forget ran 3 hours ago: the next successful backup runs none.

## Cost and known limits

- The preset's own confirmation costs about 60 to 100 production lines in `domain` and `app`; the whole of #1395 is built in slices with M14. The command is about 400 lines after 1.0.
- Anyone who can write `config.toml` can turn the preset on, and the plan's new snapshots are then thinned with no review. Decision 99 trusts them; the preset's values and point 7's moment bound what it removes.
- A plan changed into the preset by hand, or turned off and on again, holds every removal of older snapshots until a person reviews them: the safe direction.
- A held run comes back after every hourly backup, each reading every snapshot file and recording a skip, until a person reviews it: the cost the 24-hour rule otherwise avoids.
- Until #1909 ships, a customized policy written in `config.toml` is confirmed only in the web UI. A laptop's Sunday check and prune catch up at wake, possibly on battery.

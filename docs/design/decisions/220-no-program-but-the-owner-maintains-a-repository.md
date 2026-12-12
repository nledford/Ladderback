# Decision 220: No program but the owner maintains a repository Ladderback maintains

**Invariant I5 covers the rustic command line as well as restic, and every way a repository is pruned, forgotten, rewritten or repaired from outside Ladderback. Its new text: *No program but the repository's Ladderback maintenance owner prunes, forgets, rewrites or repairs a repository Ladderback maintains, restic and the rustic command line included. The owner repairs only through its guarded repair. The UI and every exported rustic profile say so, and Ladderback notices when another program has pruned the repository or removed its snapshots*** (recorded 2026-12-12, the maintainer's decision; #2172, #2181, #2182).

## Why

- **The damage of 2026-12-11 came from the rustic command line, which I5's text leaves out.** On the shared `ogc-syn-backup` repository a hand `rustic forget --prune` stopped partway and left packs listed twice, and a later `rustic repair index` made the hidden trees permanent (#2165, #2168; rustic-rs/rustic_core#697). I5 says *restic*, and its enforcement, "Ladderback never invokes restic", says nothing of a person running rustic. The rule agents already followed (rustic or restic, never) was not the text.
- **Ladderback's own export invites it.** An exported profile carries a `[forget]` table with the plan's retention, so `rustic forget --prune` with that profile is one command away, with no word that Ladderback maintains the repository.
- **A repair has to exist.** #2172 adds a repair the owner runs, under the lease, with the repository's backups and maintenance held. I5 as written forbids `repair` outright, so the guarded repair needs the text to say who may run it.
- **Ladderback can't stop another program.** Only what Ladderback controls is enforced: its own runs, its UI and its exports. What another program does is noticed afterwards, and the text says so rather than claiming a guard it can't hold.

## Consequences

- **The text lands in §0 piece by piece, each with its test,** since an invariant must be true when it merges:
  1. the UI part already holds: the Snapshots page's alert names restic and the rustic command line (`ui-maintenance-restic`, `ui-maintenance-restic-elsewhere`, `restic_warning`);
  2. the export part: a pull request in M17 makes every exported profile open with the warning, in the profile's header comment, with its golden file updated; §0's I5 changes to the new text from "The owner repairs" onward left out, with this pull request;
  3. the guarded repair (#2172) adds "The owner repairs only through its guarded repair";
  4. #2182 (another program's prune) and #2181 (snapshots removed without a forget Ladderback ran) add the last clause.
- **I5's "Enforced by" names** the export, the UI alert, the guarded repair's lease and holds, and the two detections; **"Verified by"** adds the export's golden test and, as they land, the repair's and the detections' scenarios.
- **Nothing about restic's own commands changes.** `restic check` stays safe to suggest; `rustic check` too.

## Known limits

- **A person can still run either program.** Ladderback notices a prune or a lost snapshot after it happened; it can't prevent it.
- **A profile exported before this release has no warning.** Re-exporting gives one.

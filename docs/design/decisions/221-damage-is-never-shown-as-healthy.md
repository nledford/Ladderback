# Decision 221: Damage is never shown as healthy (invariant I11)

**A new safety invariant, I11: *A check, backup, restore or prune that meets snapshot data no index file lists never reports success. Ladderback never rewrites a repository's index while a prune is unfinished, and the next prune finishes one that stopped partway*** (recorded 2026-12-12, the maintainer's decision; M17: #2165, #2167, #2168, #2172, #2183).

## Why

- **The 2026-12-11 damage was invisible until a person read the warnings.** Backups that met missing trees ended "Succeeded with warnings" in rustic's words, the check's finding sent the person to `rustic repair index`, and nothing in Ladderback said the repository needed attention. Data no index lists is lost to every read until it is repaired, so a green result over it is false.
- **The index rewrite is what made it permanent.** rustic_core 0.14.0 keeps the first entry for a pack listed in two index files and then drops the marked ones (rustic-rs/rustic_core#697). A prune that stopped partway leaves exactly that, and `repair index` then writes only the marked entries back. Ordinary opens still read every tree; the loss comes from the rewrite (#2168's comment, decision memory 463). So the rule is on the rewrite, and on finishing the prune.
- **One rule, one test path.** Every part meets the same fixture: an `@e2e` repository where a pack is listed twice, or where data no index lists is used by a snapshot.

## Consequences

- **Where it is enforced:** the engine's finding and failure templates and `worker/findings.rs` (`engine`, not mutation-gated); the warning and failure codes in `api`; the attention rule in `domain` and `app`; the guarded repair's refusal in `app` (#2172); the stopped-prune record and the next prune's finish (#2168).
- **It lands in §0 with the last M17 pull request that enforces it.** Until then each M17 pull request cites I11 in its tests and its body, and §0 doesn't claim it. The order: M17 PRs 1–3 (#2165: check, backup, restore), the prune refusals (#2167, #2183), the attention, the stopped prune (#2168), then the guarded repair (#2172) with the row in §0.
- **"Verified by" in §0:** a check over the fixture names the data no index lists and doesn't pass; a backup that meets it ends with a warning; a restore fails with its own code; a prune refuses and deletes nothing; a repair index is refused while a prune is unfinished; the next prune after a stopped one leaves every pack listed once.

## Known limits

- **Data Ladderback never reads isn't judged.** Only a check that reads the data, or a run that meets it, can tell; a check without `read-data` sees the index only.
- **Another program's rewrite isn't stopped.** Decision 220's detections notice it afterwards.

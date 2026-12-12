# Decision 220: A check tells an incomplete index from data awaiting recovery

**A check that finds data snapshots use missing from the index reads the repository's index files once more, and tells the data snapshots use that its index doesn't list into two kinds: data no index file lists, an incomplete index (`repository-index-incomplete`), and data only packs a prune marked hold that the storage still holds, which a later prune brings back (`repository-data-awaiting-recovery`). Each kind is one error-level warning per check, with how many pieces of data it found and rustic's words for the first, sent before every other finding, and the check's result counts both and says whether its walk through the snapshots' trees ran to its end** (recorded 2026-12-12; #2165). It amends [decision 51](51-what-a-checks-findings-are.md) after its two amendments of #2180. The number may move when the branch is rebased.

## Why

- **rustic reports both alike.** A read, and the index a check walks, see only packs an index file lists unmarked. A pack a prune marked for deletion that a backup used again, the race I3 allows (`background.md`), becomes marked for recovery, and returns to the live index only at a prune `keep-delete` later. Until then rustic's check reports its data as `SubTreeMissingInIndex` or `FileBlobNotInIndex`, in the same words as data lost with an index file. Calling a healthy repository damaged would send a person to a repair that drops data a prune would have brought back.
- **The scan is what tells them apart.** `stream_files::<IndexFile>()` reads every index file's delete-marked and recover-marked packs, and keeps each blob they list with its pack, blob by blob as rustic reads. A finding's blob is looked up there by its full ID, or, for the tree rustic's `ErrorCheckingTrees` names, among the marked trees by the 8 hex digits it gives.
- **A marked pack must still be there.** A marked pack the storage doesn't hold, or holds at another size (rustic's `NoPack`, `PackSizeMismatchIndex`, cold half only), brings nothing back, so data only such packs hold counts as an incomplete index.
- **Scanned only when needed.** The scan runs after rustic's check, and only when it reported data missing from the index, so a healthy check pays nothing. The summaries are still sent first: the findings are sent only once the check has ended. A prune can't run between the two reads (I7), and a backup adds only live packs.
- **One warning per kind, first.** A damaged index makes one finding per folder and file that uses lost data, more than the 10,000 warnings an operation keeps. Folded, each piece of data counts once however many snapshots, folders or files name it, and the summaries lead, so the cap never drops them.

## Consequences

- **The walk can stop.** rustic stops its walk through the trees at the first tree it can't read (`ErrorCheckingTrees`), so a lost root tree leaves the other snapshots unwalked. That error is still sent, in rustic's words, and counts once among the data when its cause is exactly rustic's "Tree ID … not found in index"; any other cause counts nothing. The result's `trees_walked` is false whenever the walk stopped, and is false too in a result recorded before this change, so no older check reads as having walked every tree.
- **Levels hold.** A finding is folded only at rustic 0.14's error level; at another level it goes in rustic's words at the level reported, as decision 51 says.
- **What a program sees.** rustic's words can name a file, so a program without Snapshot contents sees the count alone (`<count>:`), never the words.
- **Cost.** When it runs, the scan decrypts the index files a second time, folding one file at a time, and keeps 48 bytes for each blob a marked pack lists plus 32 for each marked pack: about 48 MB for a million marked blobs. Ladderback's prune always marks before deleting, so after a large prune that can be a large share of the index.
- **An index file the scan can't read** is logged and left out, so the data only it lists counts as an incomplete index. rustic's own check fails on such a file before the scan would run, as it did before this decision.

## Known limits

- **An 8-digit prefix can collide.** The tree that stopped the walk is named only by its short ID. It is filed as awaiting recovery if a marked tree starts with the same 8 digits, about one in 2³² for each marked tree, or as already counted if a tree counted by its full ID does. A million marked trees give about 1 in 4,300 for each such tree.
- **Nothing raises attention yet.** The counts are in the result for the attention a later change adds; until then the warnings and the Snapshots page say what the check found.

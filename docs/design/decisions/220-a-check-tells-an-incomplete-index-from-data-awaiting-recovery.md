# Decision 220: A check tells an incomplete index from data awaiting recovery

**A check reads the repository's index files once before it runs, and tells the data snapshots use that its index doesn't list into two kinds: data no index file lists, an incomplete index (`repository-index-incomplete`), and data only packs a prune marked hold, which a later prune brings back (`repository-data-awaiting-recovery`). Each kind is one error-level warning per check, with how many pieces of data it found and rustic's words for the first, sent before every other finding, and the check's result counts both and says whether its walk through the snapshots' trees ran to its end** (recorded 2026-12-12; #2165). It amends [decision 51](51-what-a-checks-findings-are.md) after its two amendments of #2180. The number may move when the branch is rebased.

## Why

- **rustic reports both alike.** A read, and the index a check walks, see only packs an index file lists unmarked. A pack a prune marked for deletion that a backup used again, the race I3 allows (`background.md`), becomes marked for recovery, and returns to the live index only at a prune `keep-delete` later. Until then rustic's check reports its data as `SubTreeMissingInIndex` or `FileBlobNotInIndex`, in the same words as data lost with an index file. Calling a healthy repository damaged would send a person to a repair that drops data a prune would have brought back.
- **The scan is what tells them apart.** `stream_files::<IndexFile>()` reads every index file's live, delete-marked and recover-marked packs. The blobs of a marked pack that no file also lists live are kept, by full ID; a finding's blob is looked up there, by its full ID, or by the 8 hex digits rustic's `ErrorCheckingTrees` gives for a tree.
- **One warning per kind, first.** A damaged index makes one finding per folder and file that uses lost data, more than the 10,000 warnings an operation keeps. Folded, each piece of data counts once however many snapshots, folders or files name it, and the summaries lead, so the cap never drops them.

## Consequences

- **The walk can stop.** rustic stops its walk through the trees at the first tree it can't read (`ErrorCheckingTrees`), so a lost root tree leaves the other snapshots unwalked. That error is still sent, in rustic's words, and counts once among the data when its cause is exactly rustic's "Tree ID … not found in index"; any other cause counts nothing. The result's `trees_walked` is false whenever the walk stopped, and is false too in a result recorded before this change, so no older check reads as having walked every tree.
- **Levels hold.** A finding is folded only at rustic 0.14's error level; at another level it goes in rustic's words at the level reported, as decision 51 says.
- **What a program sees.** rustic's words can name a file, so a program without Snapshot contents sees the count alone (`<count>:`), never the words.
- **Cost.** The scan decrypts the index files a second time and keeps 32 bytes for each blob only marked packs hold, usually a small share of the index.

## Known limits

- **An 8-digit prefix can collide.** A tree named only by its short ID is filed as awaiting recovery if any marked blob starts with the same 8 digits: about one in 2³² for each marked blob.
- **Nothing raises attention yet.** The counts are in the result for the attention a later change adds; until then the warnings and the Snapshots page say what the check found.

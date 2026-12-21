//! What the repository's index files list beyond what a read sees (§16,
//! decision 220; #2165). A read, and the index a check walks, see only the
//! blobs an index file lists in a pack it doesn't mark. A pack a prune
//! marked, for deletion or for recovery, holds data a snapshot can still
//! use: a backup that overlapped the prune saved it again (I3), and a later
//! prune brings it back. Until then rustic reports that data missing from
//! the index exactly as it reports data no index file lists at all, so a
//! check that found data missing scans the index files to tell the two
//! apart.
//!
//! A later prune keeps one listing of each pack, the earliest by its mark's
//! time, an unmarked one before any (rustic_core 0.14, `prune.rs:593-605`),
//! and brings back only what that listing lists. So a blob awaits recovery
//! only where the listing prune keeps of its pack is marked and lists it.
//!
//! The scan folds each index file as it is read, keeping each pack listing's
//! pack, time and mark, 64 bytes, and each blob a marked listing lists, 48
//! bytes; what it keeps afterwards is 72 bytes for each blob a listing
//! prune keeps lists.

use std::collections::BTreeSet;
use std::fmt::Display;

use rustic_core::jiff::Timestamp;
use rustic_core::repofile::{BlobType, IndexFile, IndexId, IndexPack};
use rustic_core::{Id, Open, Repository};

/// One index file's listing of a pack.
#[derive(Clone, Copy, Debug)]
struct Listing {
    pack: Id,
    time: Option<Timestamp>,
    marked: bool,
    /// Marked for deletion, not for recovery.
    deleted: bool,
}

/// A blob a marked listing lists, while the index files are read.
#[derive(Clone, Copy, Debug)]
struct Listed {
    blob: Id,
    /// Where in the listings its listing is.
    listing: usize,
    tree: bool,
}

/// A blob a marked listing that prune keeps lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Kept {
    blob: Id,
    pack: Id,
    tree: bool,
}

/// The blobs the index lists in marked packs that a later prune keeps
/// marked, and so can bring back, with those packs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct IndexScan {
    /// Sorted by blob, then pack, each pair once.
    kept: Vec<Kept>,
    /// The packs prune deletes, sorted: those whose listings prune may keep
    /// all mark them for deletion.
    deleted: Vec<Id>,
    /// How many index files couldn't be read, and why the first couldn't.
    unread: Option<(u64, String)>,
}

/// The index files, as they are folded.
#[derive(Default)]
struct Fold {
    listings: Vec<Listing>,
    listed: Vec<Listed>,
    unread: Option<(u64, String)>,
}

impl Fold {
    fn add(&mut self, pack: &IndexPack, marked: bool, deleted: bool) {
        let listing = self.listings.len();
        self.listings.push(Listing {
            pack: *pack.id,
            time: pack.time,
            marked,
            deleted,
        });
        if marked {
            self.listed.extend(pack.blobs.iter().map(|blob| Listed {
                blob: *blob.id,
                listing,
                tree: blob.tpe == BlobType::Tree,
            }));
        }
    }

    /// The blobs prune brings back: for each pack, the listings it may keep
    /// are those of the earliest time, an unmarked one's `None` first; it
    /// keeps one of them, whichever it sorts first. A blob counts only where
    /// every one of them is marked and lists it, so a tie never promises
    /// what prune may drop.
    fn finish(self) -> IndexScan {
        let Fold {
            listings,
            mut listed,
            unread,
        } = self;
        let mut order: Vec<usize> = (0..listings.len()).collect();
        let key = |at: &usize| {
            listings
                .get(*at)
                .map(|listing| (listing.pack, listing.time))
        };
        order.sort_unstable_by_key(key);
        // For each listing prune may keep, how many it chooses among; 0 for
        // any other.
        let mut choices = vec![0_usize; listings.len()];
        // Sorted, since the groups come in the packs' order.
        let mut deleted = Vec::new();
        for group in
            order.chunk_by(|a, b| key(a).map(|(pack, _)| pack) == key(b).map(|(pack, _)| pack))
        {
            let earliest: Vec<usize> = group
                .iter()
                .copied()
                .take_while(|at| {
                    key(at).map(|(_, time)| time)
                        == group.first().and_then(key).map(|(_, time)| time)
                })
                .collect();
            let all_marked = earliest
                .iter()
                .all(|at| listings.get(*at).is_some_and(|listing| listing.marked));
            let all_deleted = earliest
                .iter()
                .all(|at| listings.get(*at).is_some_and(|listing| listing.deleted));
            if all_deleted && let Some((pack, _)) = group.first().and_then(key) {
                deleted.push(pack);
            }
            if all_marked {
                for at in &earliest {
                    if let Some(choice) = choices.get_mut(*at) {
                        *choice = earliest.len();
                    }
                }
            }
        }
        listed.retain(|blob| choices.get(blob.listing).is_some_and(|choice| *choice > 0));
        let pack_of = |blob: &Listed| listings.get(blob.listing).map(|listing| listing.pack);
        listed.sort_unstable_by_key(|blob| (blob.blob, pack_of(blob)));
        let mut kept = Vec::new();
        for same in listed.chunk_by(|a, b| a.blob == b.blob && pack_of(a) == pack_of(b)) {
            let (Some(first), Some(pack)) = (same.first(), same.first().and_then(pack_of)) else {
                continue;
            };
            if choices.get(first.listing) == Some(&same.len()) {
                kept.push(Kept {
                    blob: first.blob,
                    pack,
                    tree: same.iter().any(|blob| blob.tree),
                });
            }
        }
        IndexScan {
            kept,
            deleted,
            unread,
        }
    }
}

impl IndexScan {
    /// Reads every index file of `repository` once. One that can't be read
    /// is left out and counted ([`IndexScan::unread`]): the data only it
    /// lists then counts as listed nowhere, never as awaiting recovery.
    pub(crate) fn read<S: Open>(repository: &Repository<S>) -> IndexScan {
        match repository.stream_files::<IndexFile>() {
            Ok(files) => IndexScan::of(files.map(|file| file.map(|(_, file)| file))),
            Err(error) => IndexScan::of([Err::<IndexFile, _>(error)]),
        }
    }

    /// Reads the index files `files` of `repository` once, as
    /// [`IndexScan::read`] reads them all.
    pub(crate) fn read_listed<S: Open>(
        repository: &Repository<S>,
        files: &BTreeSet<Id>,
    ) -> IndexScan {
        let files = files.iter().copied().map(IndexId::from).collect();
        match repository.stream_files_list::<IndexFile>(files) {
            Ok(files) => IndexScan::of(files.map(|file| file.map(|(_, file)| file))),
            Err(error) => IndexScan::of([Err::<IndexFile, _>(error)]),
        }
    }

    /// The scan of `files`, folded one at a time.
    pub(crate) fn of<E: Display>(
        files: impl IntoIterator<Item = Result<IndexFile, E>>,
    ) -> IndexScan {
        let mut fold = Fold::default();
        for file in files {
            match file {
                Ok(file) => {
                    for pack in &file.packs {
                        fold.add(pack, false, false);
                    }
                    for pack in &file.packs_to_delete {
                        fold.add(pack, true, true);
                    }
                    for pack in &file.packs_to_recover {
                        fold.add(pack, true, false);
                    }
                }
                Err(error) => {
                    let (count, _) = fold.unread.get_or_insert_with(|| (0, error.to_string()));
                    *count = count.saturating_add(1);
                }
            }
        }
        fold.finish()
    }

    /// How many index files couldn't be read, and why the first couldn't.
    pub(crate) fn unread(&self) -> Option<(u64, &str)> {
        self.unread
            .as_ref()
            .map(|(count, first)| (*count, first.as_str()))
    }

    /// Whether prune deletes `pack`: the listings of it prune may keep, the
    /// earliest, all mark it for deletion. A pack no index file lists, or
    /// only one that couldn't be read, is not one prune deletes.
    pub(crate) fn deletes(&self, pack: &Id) -> bool {
        self.deleted.binary_search(pack).is_ok()
    }

    /// The marked packs prune keeps that list the blob `id`.
    pub(crate) fn holders(&self, id: Id) -> impl Iterator<Item = &Id> {
        let start = self.kept.partition_point(|kept| kept.blob < id);
        self.kept
            .get(start..)
            .unwrap_or_default()
            .iter()
            .take_while(move |kept| kept.blob == id)
            .map(|kept| &kept.pack)
    }

    /// The marked packs prune keeps that list a tree whose ID rustic writes
    /// as `short`, its first 8 hex digits. Another tree whose ID starts
    /// alike is found too: about one in 2³² for each marked tree.
    pub(crate) fn tree_holders<'a>(&'a self, short: &'a str) -> impl Iterator<Item = &'a Id> {
        self.short_holders(short, true)
    }

    /// The marked packs prune keeps that list a file's data whose ID rustic
    /// writes as `short`, its first 8 hex digits, as [`Self::tree_holders`]
    /// finds a tree's.
    pub(crate) fn data_holders<'a>(&'a self, short: &'a str) -> impl Iterator<Item = &'a Id> {
        self.short_holders(short, false)
    }

    /// The marked packs prune keeps that list a blob whose ID rustic writes
    /// as `short`, a tree when `tree` and a file's data otherwise.
    fn short_holders<'a>(&'a self, short: &'a str, tree: bool) -> impl Iterator<Item = &'a Id> {
        let start = format!("{short:0<64}")
            .parse::<Id>()
            .map_or(self.kept.len(), |lowest| {
                self.kept.partition_point(|kept| kept.blob < lowest)
            });
        self.kept
            .get(start..)
            .unwrap_or_default()
            .iter()
            .take_while(move |kept| kept.blob.to_string() == short)
            .filter(move |kept| kept.tree == tree)
            .map(|kept| &kept.pack)
    }

    /// A scan whose marked packs prune keeps list exactly `listed`: each
    /// blob's full ID, its pack's full ID and whether it is a tree.
    #[cfg(test)]
    pub(crate) fn marking(listed: &[(&str, &str, bool)]) -> IndexScan {
        let id = |hex: &str| hex.parse::<Id>().unwrap();
        let mut kept: Vec<Kept> = listed
            .iter()
            .map(|(blob, pack, tree)| Kept {
                blob: id(blob),
                pack: id(pack),
                tree: *tree,
            })
            .collect();
        kept.sort_unstable_by_key(|kept| (kept.blob, kept.pack));
        IndexScan {
            kept,
            deleted: Vec::new(),
            unread: None,
        }
    }

    /// This scan, with prune deleting the packs `packs`, by their full IDs.
    #[cfg(test)]
    pub(crate) fn deleting(mut self, packs: &[&str]) -> IndexScan {
        self.deleted = packs
            .iter()
            .map(|pack| pack.parse::<Id>().unwrap())
            .collect();
        self.deleted.sort_unstable();
        self
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn hex(byte: u8) -> String {
        format!("{byte:02x}").repeat(32)
    }

    fn id(byte: u8) -> Id {
        hex(byte).parse().unwrap()
    }

    /// A pack as an index file lists it, holding a blob of `tpe` for each
    /// byte of `blobs`.
    fn listed(byte: u8, tpe: &str, blobs: &[u8]) -> Value {
        let blobs: Vec<Value> = blobs
            .iter()
            .map(|blob| json!({ "id": hex(*blob), "type": tpe, "offset": 0, "length": 1 }))
            .collect();
        json!({ "id": hex(byte), "blobs": blobs })
    }

    fn pack(byte: u8, blobs: &[u8]) -> Value {
        listed(byte, "data", blobs)
    }

    fn file(
        live: Vec<Value>,
        delete: Vec<Value>,
        recover: Vec<Value>,
    ) -> Result<IndexFile, String> {
        Ok(serde_json::from_value(json!({
            "packs": live,
            "packs_to_delete": delete,
            "packs_to_recover": recover,
        }))
        .unwrap())
    }

    fn holders(scan: &IndexScan, blob: u8) -> Vec<Id> {
        scan.holders(id(blob)).copied().collect()
    }

    #[test]
    fn blobs_marked_packs_list_are_held_by_those_packs_and_no_others() {
        let scan = IndexScan::of([
            file(vec![pack(0x01, &[0x11])], vec![pack(0x02, &[0x22])], vec![]),
            file(
                vec![],
                vec![pack(0x04, &[0x33])],
                vec![pack(0x03, &[0x33, 0x34])],
            ),
        ]);
        assert_eq!(holders(&scan, 0x22), [id(0x02)]);
        let mut both = holders(&scan, 0x33);
        both.sort_unstable();
        assert_eq!(both, [id(0x03), id(0x04)]);
        assert_eq!(holders(&scan, 0x34), [id(0x03)]);
        for blob in [0x11, 0x00, 0x44] {
            assert_eq!(holders(&scan, blob), [], "{blob:x}");
        }
        assert_eq!(scan.unread(), None);
    }

    /// A marked pack's listing with the time a prune marked it.
    fn at(mut pack: Value, time: &str) -> Value {
        pack["time"] = json!(time);
        pack
    }

    /// Prune keeps a pack's unmarked listing over any marked one, so a blob
    /// only the marked listing lists is lost to the next prune, not brought
    /// back. A real pack's listings list the same blobs; listings that
    /// differ come only from a damaged index (#2165, review Kimi 1 and its
    /// second review).
    #[test]
    fn a_blob_only_a_marked_listing_lists_of_a_pack_also_listed_live_is_lost() {
        let scan = IndexScan::of([
            file(
                vec![],
                vec![at(pack(0x02, &[0x0b]), "2026-12-01T00:00:00Z")],
                vec![],
            ),
            file(vec![pack(0x02, &[0x0a])], vec![], vec![]),
        ]);
        assert_eq!(holders(&scan, 0x0b), []);
        assert_eq!(holders(&scan, 0x0a), []);
    }

    /// Of two marked listings of one pack, prune keeps the one marked
    /// earlier, and brings back what that one lists alone.
    #[test]
    fn of_two_marked_listings_prune_keeps_the_earlier() {
        let scan = IndexScan::of([
            file(
                vec![],
                vec![at(pack(0x02, &[0x0b, 0x0c]), "2026-12-02T00:00:00Z")],
                vec![],
            ),
            file(
                vec![],
                vec![],
                vec![at(pack(0x02, &[0x0a, 0x0c]), "2026-12-01T00:00:00Z")],
            ),
        ]);
        assert_eq!(holders(&scan, 0x0a), [id(0x02)]);
        assert_eq!(holders(&scan, 0x0c), [id(0x02)]);
        assert_eq!(holders(&scan, 0x0b), []);
    }

    /// Listings of one time are a tie prune breaks either way: a blob counts
    /// only when every one of them lists it, and an unmarked one among them
    /// may win, so then none does.
    #[test]
    fn a_tie_promises_only_what_every_listing_prune_may_keep_lists() {
        let time = "2026-12-01T00:00:00Z";
        let scan = IndexScan::of([
            file(vec![], vec![at(pack(0x02, &[0x0a, 0x0b]), time)], vec![]),
            file(vec![], vec![at(pack(0x02, &[0x0a]), time)], vec![]),
            file(vec![], vec![at(pack(0x03, &[0x0d]), time)], vec![]),
            file(vec![at(pack(0x03, &[0x0e]), time)], vec![], vec![]),
        ]);
        assert_eq!(holders(&scan, 0x0a), [id(0x02)]);
        assert_eq!(holders(&scan, 0x0b), []);
        assert_eq!(holders(&scan, 0x0d), []);
    }

    /// rustic writes a tree's ID in its errors by its first 8 hex digits;
    /// only trees are found by them.
    #[test]
    fn a_marked_tree_is_found_by_the_short_id_rustic_writes_and_no_data_is() {
        let scan = IndexScan::of([file(
            vec![],
            vec![listed(0x02, "tree", &[0x22]), pack(0x03, &[0x5c])],
            vec![],
        )]);
        assert_eq!(
            scan.tree_holders("22222222").copied().collect::<Vec<_>>(),
            [id(0x02)]
        );
        for other in ["5c5c5c5c", "22222223", "2222222a", "22222221", "zz", "6"] {
            assert_eq!(scan.tree_holders(other).count(), 0, "{other}");
        }
    }

    /// A file's data is found by the short ID rustic writes for it, as a
    /// tree is, and only data: a tree is no file's data (#2229).
    #[test]
    fn marked_data_is_found_by_the_short_id_rustic_writes_and_no_tree_is() {
        let scan = IndexScan::of([file(
            vec![],
            vec![listed(0x02, "tree", &[0x22]), pack(0x03, &[0x5c])],
            vec![],
        )]);
        assert_eq!(
            scan.data_holders("5c5c5c5c").copied().collect::<Vec<_>>(),
            [id(0x03)]
        );
        for other in ["22222222", "5c5c5c5d", "5c5c5c5b", "zz", "5"] {
            assert_eq!(scan.data_holders(other).count(), 0, "{other}");
        }
    }

    /// An index file that can't be read is counted and left out; the scan
    /// goes on with the others.
    #[test]
    fn an_index_file_that_cant_be_read_is_counted_and_left_out() {
        let scan = IndexScan::of([
            Err("first".to_owned()),
            file(vec![], vec![pack(0x02, &[0x22])], vec![]),
            Err("second".to_owned()),
        ]);
        assert_eq!(scan.unread(), Some((2, "first")));
        assert_eq!(holders(&scan, 0x22), [id(0x02)]);
    }

    /// Prune deletes a pack whose listing it keeps, the earliest, marks it
    /// for deletion; any other pack it needs (#2234).
    #[test]
    fn prune_deletes_a_pack_only_when_the_listing_it_keeps_marks_it_for_deletion() {
        let scan = IndexScan::of([
            file(
                vec![pack(0x01, &[0x11])],
                vec![
                    at(pack(0x02, &[0x22]), "2026-12-01T00:00:00Z"),
                    at(pack(0x04, &[0x44]), "2026-12-02T00:00:00Z"),
                ],
                vec![at(pack(0x03, &[0x33]), "2026-12-01T00:00:00Z")],
            ),
            // Recovered after it was marked: the earlier listing is kept.
            file(
                vec![],
                vec![],
                vec![at(pack(0x04, &[0x44]), "2026-12-01T00:00:00Z")],
            ),
            // Marked for deletion, and listed live elsewhere: kept live.
            file(
                vec![pack(0x05, &[0x55])],
                vec![at(pack(0x05, &[0x55]), "2026-12-01T00:00:00Z")],
                vec![],
            ),
        ]);
        assert!(scan.deletes(&id(0x02)));
        for kept in [0x01, 0x03, 0x04, 0x05, 0x06] {
            assert!(!scan.deletes(&id(kept)), "{kept:x}");
        }
    }

    /// Listings of one time are a tie prune breaks either way: a pack is
    /// deleted only when every one of them marks it for deletion.
    #[test]
    fn a_tie_deletes_a_pack_only_when_every_listing_marks_it_for_deletion() {
        let time = "2026-12-01T00:00:00Z";
        let scan = IndexScan::of([
            file(vec![], vec![at(pack(0x02, &[0x22]), time)], vec![]),
            file(vec![], vec![at(pack(0x02, &[0x22]), time)], vec![]),
            file(vec![], vec![at(pack(0x03, &[0x33]), time)], vec![]),
            file(vec![], vec![], vec![at(pack(0x03, &[0x33]), time)]),
        ]);
        assert!(scan.deletes(&id(0x02)));
        assert!(!scan.deletes(&id(0x03)));
    }

    /// A repository's index file that can't be decrypted is counted and
    /// left out by the read, never a failure: the scan runs after rustic's
    /// own read of the same files, which could have read it (#2165, review
    /// Kimi, second review).
    #[test]
    fn the_read_leaves_out_and_counts_an_index_file_it_cant_decrypt() {
        use rustic_backend::BackendOptions;
        use rustic_core::{ConfigOptions, Credentials, KeyOptions, RepositoryOptions};

        let folder = tempfile::tempdir().unwrap();
        let backends = BackendOptions::default()
            .repository(folder.path().to_string_lossy().into_owned())
            .to_backends()
            .unwrap();
        let repository = Repository::new(&RepositoryOptions::default().no_cache(true), &backends)
            .unwrap()
            .init(
                &Credentials::password("canary-not-a-secret"),
                &KeyOptions::default(),
                &ConfigOptions::default(),
            )
            .unwrap();
        assert_eq!(IndexScan::read(&repository), IndexScan::default());
        let index = folder.path().join("index");
        std::fs::create_dir_all(&index).unwrap();
        std::fs::write(index.join(hex(0x0f)), b"not an index file").unwrap();

        let scan = IndexScan::read(&repository);

        assert_eq!(scan.unread().map(|(count, _)| count), Some(1));
        assert_eq!(scan.kept, []);
    }
}

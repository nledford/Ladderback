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
//! The scan folds each index file as it is read, keeping only the blobs
//! marked packs list: for each, its ID, the pack that lists it and whether
//! it is a tree, 48 bytes, plus 32 bytes for each marked pack.

use std::fmt::Display;

use rustic_core::repofile::{BlobType, IndexFile};
use rustic_core::{Id, Open, Repository};

/// A blob a marked pack lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Marked {
    blob: Id,
    /// Where in [`IndexScan::packs`] the pack that lists it is.
    pack: usize,
    tree: bool,
}

/// The blobs the index lists in packs a prune marked, with the packs that
/// list them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct IndexScan {
    /// Every blob a marked pack lists, sorted by its ID; a blob two marked
    /// packs list is there twice.
    marked: Vec<Marked>,
    /// The marked packs, once for each listing.
    packs: Vec<Id>,
    /// How many index files couldn't be read, and why the first couldn't.
    unread: Option<(u64, String)>,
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

    /// The scan of `files`, folded one at a time. rustic reads a blob
    /// through any listing of it in a pack an index file doesn't mark, so
    /// what a marked pack lists is kept blob by blob, whatever another file
    /// lists for the same pack: a blob rustic reads is never reported
    /// missing, and its being kept here changes nothing.
    pub(crate) fn of<E: Display>(
        files: impl IntoIterator<Item = Result<IndexFile, E>>,
    ) -> IndexScan {
        let mut scan = IndexScan::default();
        for file in files {
            match file {
                Ok(file) => {
                    for pack in file
                        .packs_to_delete
                        .into_iter()
                        .chain(file.packs_to_recover)
                    {
                        let at = scan.packs.len();
                        scan.packs.push(*pack.id);
                        scan.marked.extend(pack.blobs.iter().map(|blob| Marked {
                            blob: *blob.id,
                            pack: at,
                            tree: blob.tpe == BlobType::Tree,
                        }));
                    }
                }
                Err(error) => {
                    let (count, _) = scan.unread.get_or_insert_with(|| (0, error.to_string()));
                    *count = count.saturating_add(1);
                }
            }
        }
        scan.marked.sort_unstable_by_key(|marked| marked.blob);
        scan
    }

    /// How many index files couldn't be read, and why the first couldn't.
    pub(crate) fn unread(&self) -> Option<(u64, &str)> {
        self.unread
            .as_ref()
            .map(|(count, first)| (*count, first.as_str()))
    }

    /// The marked packs that list the blob `id`.
    pub(crate) fn holders(&self, id: Id) -> impl Iterator<Item = &Id> {
        let start = self.marked.partition_point(|marked| marked.blob < id);
        self.marked
            .get(start..)
            .unwrap_or_default()
            .iter()
            .take_while(move |marked| marked.blob == id)
            .filter_map(|marked| self.packs.get(marked.pack))
    }

    /// The marked packs that list a tree whose ID rustic writes as `short`,
    /// its first 8 hex digits. Another tree whose ID starts alike is found
    /// too: about one in 2³² for each marked tree.
    pub(crate) fn tree_holders<'a>(&'a self, short: &'a str) -> impl Iterator<Item = &'a Id> {
        let start = format!("{short:0<64}")
            .parse::<Id>()
            .map_or(self.marked.len(), |lowest| {
                self.marked.partition_point(|marked| marked.blob < lowest)
            });
        self.marked
            .get(start..)
            .unwrap_or_default()
            .iter()
            .take_while(move |marked| marked.blob.to_string() == short)
            .filter(|marked| marked.tree)
            .filter_map(|marked| self.packs.get(marked.pack))
    }

    /// A scan whose marked packs list exactly `listed`: each blob's full
    /// ID, its pack's full ID and whether it is a tree.
    #[cfg(test)]
    pub(crate) fn marking(listed: &[(&str, &str, bool)]) -> IndexScan {
        let id = |hex: &str| hex.parse::<Id>().unwrap();
        let mut scan = IndexScan::default();
        for (blob, pack, tree) in listed {
            scan.marked.push(Marked {
                blob: id(blob),
                pack: scan.packs.len(),
                tree: *tree,
            });
            scan.packs.push(id(pack));
        }
        scan.marked.sort_unstable_by_key(|marked| marked.blob);
        scan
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

    /// rustic reads blob by blob: a pack one file lists live with `A` and
    /// another marked with `B` gives rustic `A` only, so `B` is still held
    /// by the marked listing (#2165, review Kimi 1).
    #[test]
    fn a_marked_listing_keeps_the_blobs_a_live_listing_of_its_pack_lacks() {
        let scan = IndexScan::of([
            file(vec![], vec![pack(0x02, &[0x0b])], vec![]),
            file(vec![pack(0x02, &[0x0a])], vec![], vec![]),
        ]);
        assert_eq!(holders(&scan, 0x0b), [id(0x02)]);
        assert_eq!(holders(&scan, 0x0a), []);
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
}

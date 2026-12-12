//! What the repository's index files list beyond what a read sees (§16,
//! decision 51; #2165). A read, and the index a check walks, see only the
//! packs an index file lists unmarked. A pack a prune marked, for deletion
//! or for recovery, holds data a snapshot can still use: a backup that
//! overlapped the prune saved it again (I3), and a later prune brings it
//! back. Until then rustic reports that data missing from the index exactly
//! as it reports data no index file lists at all, so a check scans the
//! index files once, before it runs, to tell the two apart.
//!
//! The scan keeps the IDs of the blobs that only marked packs hold: usually
//! a small share of the index, 32 bytes each.

use std::collections::{BTreeSet, HashSet};

use rustic_core::repofile::{IndexFile, PackId};
use rustic_core::{Open, Repository};

use super::convert::JobError;

/// The blobs the index lists only in packs a prune marked, each as its full
/// ID in lowercase hex.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct IndexScan {
    marked: BTreeSet<String>,
}

impl IndexScan {
    /// Reads every index file of `repository` once.
    pub(crate) fn read<S: Open>(repository: &Repository<S>) -> Result<IndexScan, JobError> {
        let mut files = Vec::new();
        for file in repository.stream_files::<IndexFile>()? {
            files.push(file?.1);
        }
        Ok(IndexScan::of(files))
    }

    /// The scan of `files`. A pack listed unmarked in any of them is live,
    /// and its blobs are read whatever another file marks it as; the blobs
    /// of a pack listed only marked are kept.
    pub(crate) fn of(files: impl IntoIterator<Item = IndexFile>) -> IndexScan {
        let mut live: HashSet<PackId> = HashSet::new();
        let mut marked = Vec::new();
        for file in files {
            live.extend(file.packs.iter().map(|pack| pack.id));
            marked.extend(file.packs_to_delete);
            marked.extend(file.packs_to_recover);
        }
        IndexScan {
            marked: marked
                .into_iter()
                .filter(|pack| !live.contains(&pack.id))
                .flat_map(|pack| pack.blobs)
                .map(|blob| blob.id.to_hex().to_string())
                .collect(),
        }
    }

    /// A scan whose marked packs hold exactly the blobs `ids`, full IDs in
    /// lowercase hex.
    #[cfg(test)]
    pub(crate) fn marking(ids: &[&str]) -> IndexScan {
        IndexScan {
            marked: ids.iter().map(|id| (*id).to_owned()).collect(),
        }
    }

    /// Whether the blob `id`, its full ID or a prefix of it as rustic writes
    /// an ID in its messages, is one only marked packs hold. A prefix that
    /// another blob also starts with may misfile a blob no index lists as
    /// marked; at 8 hex digits that is about one in 2³² for each marked
    /// blob.
    pub(crate) fn marked(&self, id: &str) -> bool {
        !id.is_empty()
            && self
                .marked
                .range(id.to_owned()..)
                .next()
                .is_some_and(|found| found.starts_with(id))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn hex(byte: u8) -> String {
        format!("{byte:02x}").repeat(32)
    }

    /// A pack as an index file lists it, holding a data blob for each byte
    /// of `blobs`.
    fn pack(byte: u8, blobs: &[u8]) -> Value {
        let blobs: Vec<Value> = blobs
            .iter()
            .map(|blob| json!({ "id": hex(*blob), "type": "data", "offset": 0, "length": 1 }))
            .collect();
        json!({ "id": hex(byte), "blobs": blobs })
    }

    fn file(live: Vec<Value>, delete: Vec<Value>, recover: Vec<Value>) -> IndexFile {
        serde_json::from_value(json!({
            "packs": live,
            "packs_to_delete": delete,
            "packs_to_recover": recover,
        }))
        .unwrap()
    }

    #[test]
    fn blobs_only_marked_packs_hold_are_marked_and_no_others() {
        let scan = IndexScan::of([
            file(vec![pack(0x01, &[0x11])], vec![pack(0x02, &[0x22])], vec![]),
            file(vec![], vec![], vec![pack(0x03, &[0x33, 0x34])]),
        ]);
        for blob in [0x22, 0x33, 0x34] {
            assert!(scan.marked(&hex(blob)), "{blob:x}");
        }
        for blob in [0x11, 0x44] {
            assert!(!scan.marked(&hex(blob)), "{blob:x}");
        }
    }

    /// A pack one index file lists unmarked is read, so a marked listing of
    /// it in another file, or in the same one, leaves its blobs unmarked.
    #[test]
    fn a_pack_also_listed_unmarked_is_live() {
        let scan = IndexScan::of([
            file(vec![], vec![pack(0x02, &[0x22])], vec![pack(0x03, &[0x33])]),
            file(
                vec![pack(0x02, &[0x22]), pack(0x03, &[0x33])],
                vec![],
                vec![],
            ),
        ]);
        assert_eq!(scan, IndexScan::default());
    }

    /// rustic writes an ID in its messages by its first 8 hex digits.
    #[test]
    fn a_marked_blob_is_found_by_the_prefix_rustic_writes() {
        let scan = IndexScan::of([file(vec![], vec![pack(0x02, &[0x22, 0x5c])], vec![])]);
        assert!(scan.marked("22222222"));
        assert!(scan.marked("5c5c5c5c"));
        assert!(scan.marked("5"));
        for other in ["22222223", "2222222a", "5c5c5c5d", "", "6", "zz"] {
            assert!(!scan.marked(other), "{other}");
        }
        assert!(!IndexScan::default().marked("22222222"));
    }
}

//! Hourly fingerprints. A seal proves a record existed at that time and has
//! not changed since. It does not prove the record was true.

use crate::store::Store;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};

pub const SEAL_EVERY_SECS: i64 = 3600;

pub type Hash = [u8; 32];

pub fn leaf(salt: &[u8], json: &str) -> Hash {
    Sha256::new()
        .chain_update([0u8])
        .chain_update(salt)
        .chain_update(json)
        .finalize()
        .into()
}

fn node(left: &Hash, right: &Hash) -> Hash {
    Sha256::new()
        .chain_update([1u8])
        .chain_update(left)
        .chain_update(right)
        .finalize()
        .into()
}

fn level_up(level: &[Hash]) -> Vec<Hash> {
    level
        .chunks(2)
        .map(|pair| {
            if let [l, r] = pair {
                node(l, r)
            } else {
                pair[0]
            }
        })
        .collect()
}

/// `None` when there are no leaves.
pub fn root(mut level: Vec<Hash>) -> Option<Hash> {
    while level.len() > 1 {
        level = level_up(&level);
    }
    level.pop()
}

/// One event shown to a reviewer, with what they need to check it. The other
/// events in the seal stay hidden behind their salted hashes.
#[allow(dead_code)] // Submissions will reveal events; the format is fixed now so old seals stay checkable.
#[derive(Debug, Clone)]
pub struct Revealed {
    pub index: usize,
    pub salt: Vec<u8>,
    pub json: String,
    /// Sibling hashes from the leaf up, skipping levels where it had none.
    pub path: Vec<Hash>,
}

#[allow(dead_code)]
pub fn path(leaves: &[Hash], mut index: usize) -> Vec<Hash> {
    let mut level = leaves.to_vec();
    let mut path = Vec::new();
    while level.len() > 1 {
        path.extend(level.get(index ^ 1));
        level = level_up(&level);
        index /= 2;
    }
    path
}

/// Whether every revealed event was in the seal, at a distinct position.
#[allow(dead_code)]
pub fn verify(root: &Hash, count: usize, revealed: &[Revealed]) -> bool {
    let mut seen = std::collections::HashSet::new();
    revealed.iter().all(|r| {
        if r.index >= count || !seen.insert(r.index) {
            return false;
        }
        let (mut hash, mut index, mut width) = (leaf(&r.salt, &r.json), r.index, count);
        let mut path = r.path.iter();
        while width > 1 {
            if index ^ 1 < width {
                let Some(sibling) = path.next() else {
                    return false;
                };
                hash = if index % 2 == 0 {
                    node(&hash, sibling)
                } else {
                    node(sibling, &hash)
                };
            }
            index /= 2;
            width = width.div_ceil(2);
        }
        path.next().is_none() && hash == *root
    })
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Seals everything ingested since the last seal, if an hour has passed.
/// Returns whether it made one.
pub fn seal_if_due(store: &mut Store, now_secs: i64) -> Result<bool> {
    // Immediate, so two processes cannot both make the next seal.
    let tx = store
        .conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let last: Option<(i64, i64, i64)> = tx
        .query_row(
            "SELECT seq, last_event_id, sealed_at FROM seals ORDER BY seq DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    // If the clock went back, `sealed_at` can be in the future. Don't wait for it.
    if last.is_some_and(|(_, _, at)| (0..SEAL_EVERY_SECS).contains(&(now_secs - at))) {
        return Ok(false);
    }
    let (seq, after) = last.map_or((0, 0), |l| (l.0, l.1));
    let mut last_id = after;
    let mut leaves = Vec::new();
    {
        let mut stmt = tx.prepare("SELECT id, salt, json FROM events WHERE id > ?1 ORDER BY id")?;
        let mut rows = stmt.query([after])?;
        while let Some(r) = rows.next()? {
            last_id = r.get(0)?;
            // The stored text is the canonical JSON; writing it out again could change it.
            leaves.push(leaf(r.get_ref(1)?.as_blob()?, r.get_ref(2)?.as_str()?));
        }
    }
    let count = leaves.len() as i64;
    let Some(root) = root(leaves) else {
        return Ok(false);
    };
    tx.execute(
        "INSERT INTO seals (seq, root, count, last_event_id, sealed_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![seq + 1, hex(&root), count, last_id, now_secs],
    )?;
    tx.commit()?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answer::testkit::*;

    /// Computed separately with Python's hashlib; see the constants below.
    fn leaves(n: u8) -> Vec<Hash> {
        (0..n)
            .map(|i| leaf(&[i; 16], &format!("{{\"n\":{i}}}")))
            .collect()
    }

    #[test]
    fn known_answers() {
        assert_eq!(hex(&leaves(1)[0]), KNOWN[0]);
        for (n, want) in [(1, KNOWN[0]), (2, KNOWN[1]), (3, KNOWN[2]), (5, KNOWN[3])] {
            assert_eq!(hex(&root(leaves(n)).unwrap()), want, "{n} leaves");
        }
        assert_eq!(root(vec![]), None);
    }

    const KNOWN: [&str; 4] = [
        "6be2531e3bf740bce4acf935122adf35bff2712f8888c4a41f922a8f53e86591",
        "dda57e6ccbde0da2cd1147d1901f3fea5d637d5bc3c7b38585cef518a2853a27",
        "c51094ea8d355f36a771aecdd47ef08737ad80d095a460670e8554bedd5eb040",
        "56c4fa1568ab8a3cf079c44761ed4d11e8958db47a2780215cfefc214c3aaa35",
    ];

    #[test]
    fn any_subset_verifies_and_changes_do_not() {
        for n in 1..=9u8 {
            let all = leaves(n);
            let root = root(all.clone()).unwrap();
            let show = |i: u8| Revealed {
                index: i as usize,
                salt: vec![i; 16],
                json: format!("{{\"n\":{i}}}"),
                path: path(&all, i as usize),
            };
            let some: Vec<_> = (0..n).step_by(2).map(show).collect();
            assert!(verify(&root, n as usize, &some));
            assert!(verify(&root, n as usize, &[]));
            assert!(
                !verify(&root, n as usize, &[show(0), show(0)]),
                "same event twice"
            );

            let mut bad = show(n - 1);
            bad.json.push(' ');
            assert!(!verify(&root, n as usize, &[bad]), "changed event");
            let mut bad = show(n - 1);
            bad.salt[0] ^= 1;
            assert!(!verify(&root, n as usize, &[bad]), "changed salt");
            let mut bad = show(0);
            bad.path.push([0; 32]);
            assert!(!verify(&root, n as usize, &[bad]), "extra step");
            let mut bad = show(0);
            bad.index = n as usize;
            assert!(!verify(&root, n as usize, &[bad]), "outside the seal");
        }
    }

    #[test]
    fn seals_once_an_hour_and_only_new_events() {
        let (_dir, mut store) = store();
        assert!(!seal_if_due(&mut store, 1000).unwrap(), "nothing to seal");
        store.add_events(&[input(0), input(1), input(2)]).unwrap();
        assert!(seal_if_due(&mut store, 1000).unwrap());
        store.add_events(&[input(3)]).unwrap();
        assert!(!seal_if_due(&mut store, 1000 + 3599).unwrap());
        assert!(seal_if_due(&mut store, 1000 + 3600).unwrap());
        assert!(
            !seal_if_due(&mut store, 1000 + 7200).unwrap(),
            "no new events"
        );

        let rows: Vec<(i64, i64, i64, String)> = store
            .conn
            .prepare("SELECT seq, count, last_event_id, root FROM seals ORDER BY seq")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!((rows[0].0, rows[0].1, rows[0].2), (1, 3, 3));
        assert_eq!((rows[1].0, rows[1].1, rows[1].2), (2, 1, 4));
        // One leaf is its own root, so the stored row can be checked by hand.
        let (salt, json): (Vec<u8>, String) = store
            .conn
            .query_row("SELECT salt, json FROM events WHERE id = 4", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!(rows[1].3, hex(&leaf(&salt, &json)));
    }
}

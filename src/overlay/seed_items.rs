//! Which checks hold this seed's shards and O Mother.
//!
//! The randomizer only ever puts shards (and O Mother) on check locations,
//! and the seed's regulation.bin says exactly what every check gives. The
//! overlay reads that when the game starts (er/regulation.rs: each check's
//! item lots), and this file picks out:
//!
//!   shard checks    every check whose lot gives the shard item (Messmer's
//!                   Kindling, goods 2008021). A shard check that's done is a
//!                   shard found there: no guessing. The website counts team
//!                   shards from these (two teammates at the same spot = one).
//!   O Mother check  the check whose lot gives O Mother: `[summary]
//!                   o_mother_item_id` if set, otherwise the one check that
//!                   gives any gesture (O Mother is the only gesture the HFaM
//!                   randomizer places on checks).
//!
//! This file only uses the standard library, so its tests run anywhere.

use std::collections::HashSet;

/// What this seed's checks hold.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SeedItems {
    /// Check flags with a shard, in checks-list order.
    pub shard_checks: Vec<i32>,
    /// The check flag with O Mother, if it could be told.
    pub o_mother_check: Option<i32>,
}

/// Picks out the shard and O Mother checks.
///
/// - `goods_by_check`: each check's flag and the goods its lots give, in
///   checks-list order.
/// - `shard_goods`: the shard's goods ID.
/// - `o_mother_goods`: O Mother's goods ID from the settings, if set.
/// - `gesture_goods`: every goods ID that unlocks a gesture (GestureParam).
pub fn find_seed_items(
    goods_by_check: &[(i32, Vec<i32>)],
    shard_goods: i32,
    o_mother_goods: Option<i32>,
    gesture_goods: &HashSet<i32>,
) -> SeedItems {
    let shard_checks = goods_by_check
        .iter()
        .filter(|(_, goods)| goods.contains(&shard_goods))
        .map(|&(flag, _)| flag)
        .collect();

    let o_mother_check = match o_mother_goods {
        // Told which item it is: the first check that gives it.
        Some(wanted) => goods_by_check
            .iter()
            .find(|(_, goods)| goods.contains(&wanted))
            .map(|&(flag, _)| flag),
        // Otherwise: the check that gives a gesture, if exactly one does.
        None => {
            let mut gesture_checks = goods_by_check
                .iter()
                .filter(|(_, goods)| goods.iter().any(|id| gesture_goods.contains(id)))
                .map(|&(flag, _)| flag);
            match (gesture_checks.next(), gesture_checks.next()) {
                (Some(only), None) => Some(only),
                _ => None,
            }
        }
    };

    SeedItems {
        shard_checks,
        o_mother_check,
    }
}

#[cfg(test)]
mod tests {
    use super::{SeedItems, find_seed_items};
    use std::collections::HashSet;

    const SHARD: i32 = 2008021;
    const GESTURE: i32 = 9112;

    fn checks() -> Vec<(i32, Vec<i32>)> {
        vec![
            (100, vec![SHARD]),
            (200, vec![10, 11]),
            (300, vec![GESTURE]),
            (400, vec![SHARD, 12]),
            (500, vec![]),
        ]
    }

    #[test]
    fn finds_every_shard_check_in_order() {
        let gestures = HashSet::from([GESTURE]);
        let items = find_seed_items(&checks(), SHARD, None, &gestures);
        assert_eq!(
            items,
            SeedItems {
                shard_checks: vec![100, 400],
                o_mother_check: Some(300),
            }
        );
    }

    #[test]
    fn a_configured_o_mother_item_wins() {
        let gestures = HashSet::from([GESTURE]);
        let items = find_seed_items(&checks(), SHARD, Some(11), &gestures);
        assert_eq!(items.o_mother_check, Some(200));
    }

    #[test]
    fn two_gesture_checks_are_ambiguous() {
        let mut list = checks();
        list.push((600, vec![GESTURE + 1]));
        let gestures = HashSet::from([GESTURE, GESTURE + 1]);
        assert_eq!(
            find_seed_items(&list, SHARD, None, &gestures).o_mother_check,
            None
        );
    }

    #[test]
    fn no_shards_found_is_an_empty_list() {
        let items = find_seed_items(&checks(), 1, None, &HashSet::new());
        assert!(items.shard_checks.is_empty());
        assert_eq!(items.o_mother_check, None);
    }
}
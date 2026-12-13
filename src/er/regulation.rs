//! Reads what each check gives, straight from the seed's regulation.bin as
//! the game loaded it (SoloParamRepository). overlay/seed_items.rs then picks
//! out the shard and O Mother checks.
//!
//! How a check is matched to its item lot (ItemLotParam rows):
//!   - checks with an `item_lot_id` in the checks list (boss rewards): that
//!     lot in ItemLotParam_map (or ItemLotParam_enemy if the map has none);
//!   - other checks: the ItemLotParam_map rows that turn the check's flag on
//!     when picked up (getItemFlagId).
//! A pickup's items sit on consecutive lot rows (N, N+1, ...), so each match
//! also takes the rows right after it.

use std::collections::{HashMap, HashSet};

use eldenring::{
    cs::{GestureParam, ItemLotParam_enemy, ItemLotParam_map, SoloParam, SoloParamRepository},
    param::ITEMLOT_PARAM_ST,
};
use fromsoftware_shared::FromStatic;

/// ItemLotParam's category number for goods (key items, gestures...). If no
/// shard is found with it, the overlay also tries ignoring categories (see
/// `RegulationItems::ids_by_check`).
pub const LOT_CATEGORY_GOODS: i32 = 1;
/// How many rows after a matched lot row can belong to the same pickup.
const MAX_CHAINED_ROWS: u32 = 9;

/// What the regulation says about the checks.
pub struct RegulationItems {
    /// Each check's flag and the (category, item ID) its lots give, in
    /// checks-list order.
    pub items_by_check: Vec<(i32, Vec<(i32, i32)>)>,
    /// Every goods ID that unlocks a gesture.
    pub gesture_goods: HashSet<i32>,
    /// Checks no item lot was found for (shown in the console).
    pub unmatched: Vec<i32>,
}

impl RegulationItems {
    /// Each check and the goods its lots give.
    pub fn goods_by_check(&self) -> Vec<(i32, Vec<i32>)> {
        self.items_by_check
            .iter()
            .map(|(flag, items)| {
                let goods = items
                    .iter()
                    .filter(|(category, _)| *category == LOT_CATEGORY_GOODS)
                    .map(|&(_, id)| id)
                    .collect();
                (*flag, goods)
            })
            .collect()
    }

    /// Each check and every item ID its lots give, whatever the category.
    pub fn ids_by_check(&self) -> Vec<(i32, Vec<i32>)> {
        self.items_by_check
            .iter()
            .map(|(flag, items)| (*flag, items.iter().map(|&(_, id)| id).collect()))
            .collect()
    }
}

/// The 8 (category, item ID) slots of a lot row.
fn slots(row: &ITEMLOT_PARAM_ST) -> [(i32, i32); 8] {
    [
        (row.lot_item_category01(), row.lot_item_id01()),
        (row.lot_item_category02(), row.lot_item_id02()),
        (row.lot_item_category03(), row.lot_item_id03()),
        (row.lot_item_category04(), row.lot_item_id04()),
        (row.lot_item_category05(), row.lot_item_id05()),
        (row.lot_item_category06(), row.lot_item_id06()),
        (row.lot_item_category07(), row.lot_item_id07()),
        (row.lot_item_category08(), row.lot_item_id08()),
    ]
}

/// Every flag a lot row turns on when picked up (the row's own, and each slot's).
fn pickup_flags(row: &ITEMLOT_PARAM_ST) -> [u32; 9] {
    [
        row.get_item_flag_id(),
        row.get_item_flag_id01(),
        row.get_item_flag_id02(),
        row.get_item_flag_id03(),
        row.get_item_flag_id04(),
        row.get_item_flag_id05(),
        row.get_item_flag_id06(),
        row.get_item_flag_id07(),
        row.get_item_flag_id08(),
    ]
}

/// Adds the items of lot `first` and the rows chained after it. False if
/// `first` doesn't exist in this lot table.
fn chain_items<P: SoloParam<StructType = ITEMLOT_PARAM_ST>>(
    repo: &SoloParamRepository,
    first: u32,
    items: &mut Vec<(i32, i32)>,
) -> bool {
    let Some(row) = repo.get::<P>(first) else {
        return false;
    };
    let mut add = |row: &ITEMLOT_PARAM_ST| {
        for slot in slots(row) {
            if slot.1 > 0 && !items.contains(&slot) {
                items.push(slot);
            }
        }
    };
    add(row);
    for id in first.saturating_add(1)..=first.saturating_add(MAX_CHAINED_ROWS) {
        match repo.get::<P>(id) {
            Some(row) => add(row),
            None => break,
        }
    }
    true
}

/// Reads what each check gives. `checks` is (check flag, item lot ID from the
/// checks list). None until the game has loaded its params.
pub fn read_regulation_items(checks: &[(i32, Option<i32>)]) -> Option<RegulationItems> {
    let repo = unsafe { SoloParamRepository::instance() }.ok()?;

    // Map lots by the flags they turn on when picked up.
    let mut lots_by_flag: HashMap<u32, Vec<u32>> = HashMap::new();
    for (id, row) in repo.rows::<ItemLotParam_map>() {
        for flag in pickup_flags(row) {
            if flag != 0 {
                lots_by_flag.entry(flag).or_default().push(id);
            }
        }
    }
    if lots_by_flag.is_empty() {
        // Params not loaded yet.
        return None;
    }

    let mut items_by_check = Vec::with_capacity(checks.len());
    let mut unmatched = Vec::new();
    for &(flag, item_lot_id) in checks {
        let mut items = Vec::new();
        let matched = match item_lot_id.filter(|&id| id > 0) {
            Some(lot) => {
                let lot = lot as u32;
                chain_items::<ItemLotParam_map>(repo, lot, &mut items)
                    || chain_items::<ItemLotParam_enemy>(repo, lot, &mut items)
            }
            None => {
                let mut any = false;
                for &lot in lots_by_flag.get(&(flag as u32)).into_iter().flatten() {
                    any |= chain_items::<ItemLotParam_map>(repo, lot, &mut items);
                }
                any
            }
        };
        if !matched {
            unmatched.push(flag);
        }
        items_by_check.push((flag, items));
    }

    let gesture_goods = repo
        .rows::<GestureParam>()
        .map(|(_, gesture)| gesture.item_id())
        .filter(|&id| id > 0)
        .collect();

    Some(RegulationItems {
        items_by_check,
        gesture_goods,
        unmatched,
    })
}
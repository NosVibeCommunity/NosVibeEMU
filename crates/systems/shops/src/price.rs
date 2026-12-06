//! The prices of the shops (`docs/spec/shops/shops.md` §3, D136): pure, so each rule is tested alone.

use ids::{Class, ItemKind};

/// A row's unit price before tax: its own price, else the item's.
///
/// Source: reference server, the NPC shop listing and purchase (`shop item price ?? item price`).
#[must_use]
pub fn unit(row_price: Option<u64>, item_price: u64) -> u64 {
    row_price.unwrap_or(item_price)
}

/// A gold unit price with the dignity tax (`percent`, 100: none), rounded down: what `n_inv` shows and what each one
/// bought costs, so the price shown is the price charged (D136; the reference shows `price × factor` with a fraction
/// and charges `⌊price × amount × factor⌋`).
#[must_use]
pub fn taxed(unit: u64, percent: u16) -> u64 {
    let taxed = u128::from(unit) * u128::from(percent) / 100;
    u64::try_from(taxed).unwrap_or(u64::MAX)
}

/// What `amount` cost at a unit price, saturating (a cost above any purse is refused as not enough).
#[must_use]
pub fn total(unit: u64, amount: u16) -> u64 {
    unit.saturating_mul(u64::from(amount))
}

/// What an NPC pays for one item: the item's price for an item of the sell kind, else `max(1, price / divisor)`
/// (`[economy] sell_divisor`, 20).
///
/// Source: reference server, the sell handler (`ItemType.Sell ? price : max(1, price / 20)`).
#[must_use]
pub fn sale(item_price: u64, kind: ItemKind, divisor: u32) -> u64 {
    if kind == ItemKind::Sell {
        item_price
    } else {
        (item_price / u64::from(divisor.max(1))).max(1)
    }
}

/// The class points a character has: `40` for a class other than the adventurer, plus `2` per job level, less the
/// costs of the learned skills that are not passive (`cp_costs`).
///
/// Source: reference server, the player's class points (`(class > 0 ? 40 : 0) + job level × 2 − Σ CP cost of the
/// non-passive skills`).
#[must_use]
pub fn class_points(class: Class, job_level: u8, cp_costs: impl IntoIterator<Item = u8>) -> i64 {
    let max = if class == Class::Adventurer { 0 } else { 40 } + 2 * i64::from(job_level);
    max - cp_costs.into_iter().map(i64::from).sum::<i64>()
}

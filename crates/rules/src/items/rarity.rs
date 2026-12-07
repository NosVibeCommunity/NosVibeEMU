//! The rarity bonus an item rolls when it is made (`docs/spec/items/commands.md` §2): what a weapon's or armour's
//! rarity adds to its damage, hit rate, defences and dodge, fixed for the item's life ([`RarityBonus`]). Shared by
//! every system that makes such an item with a rarity: `$item`, the shops (task 7.4), the rarity upgrade (task 7.5).
//!
//! Source: reference server, item instance extensions ("set rarity point": its rarity multipliers, the item level of
//! heroic items, its rolls), reworked to integer arithmetic (every `floor` of a product of a fraction is the floor of
//! the exact quotient) and the shard's generator. Its "booster" (an equipment bomb's upgrade) has no source here: 0.

use super::{Draw, RarityBonus};
use content::ItemStats;
use ids::EquipSlot;

/// The rarity's multiplier: −2 → −20, −1 → −10, 1–5 → the rarity, 6 → 7, 7 and 8 → 10, anything else 0.
#[must_use]
pub const fn multiplier(rarity: i8) -> i64 {
    match rarity {
        -2 => -20,
        -1 => -10,
        1..=5 => rarity as i64,
        6 => 7,
        7 | 8 => 10,
        _ => 0,
    }
}

/// The level the roll reads: the item's level, or for a heroic item `⌊100 + (level − 20) / 4⌋`.
#[must_use]
pub const fn item_level(stats: &ItemStats) -> i64 {
    let level = stats.level as i64;
    if stats.heroic {
        100 + (level - 20).div_euclid(4)
    } else {
        level
    }
}

/// A number in `low..high` (`high` excluded, as the reference server's generator draws), `high` when the two are
/// equal; swapped when `low` is above `high`.
fn draw(rng: &mut dyn Draw, low: i64, high: i64) -> i64 {
    let (low, high) = if low > high { (high, low) } else { (low, high) };
    if low == high {
        return high;
    }
    let span = u64::try_from(high - low).unwrap_or(0);
    low + i64::try_from(rng.below(span)).unwrap_or(0)
}

/// `⌊(⌊level / 5⌋ + 1 + fix) × m⌋`, the fix 0.05 for heroic items: the base of a positive rarity's bonus.
const fn base_points(level: i64, heroic: bool, m: i64) -> i64 {
    let hundredths = (level / 5 + 1) * 100 + if heroic { 5 } else { 0 };
    (hundredths * m).div_euclid(100)
}

/// The bonus an item of `stats` rolls at `rarity`: weapons (main and secondary) and armour only; nothing at rarity 0
/// or for anything else (no draw then).
#[must_use]
pub fn roll(stats: &ItemStats, rarity: i8, rng: &mut dyn Draw) -> RarityBonus {
    let m = multiplier(rarity);
    if m == 0 {
        return RarityBonus::NONE;
    }
    let level = item_level(stats);
    let points = |value: i64| i32::try_from(value).unwrap_or(0);
    match stats.slot {
        Some(EquipSlot::MainWeapon | EquipSlot::SecondaryWeapon) if rarity > 0 => {
            let mut attack = base_points(level, stats.heroic, m);
            if rarity == 8 {
                attack += draw(rng, 40, 101);
            }
            let least = (level * m).div_euclid(25);
            let most = ((level + 20) * m).div_euclid(20) + (level * m).div_euclid(40);
            let hit = draw(rng, least, most);
            RarityBonus {
                min_damage: points(attack - hit),
                max_damage: points(attack - hit),
                hit_rate: points(hit),
                ..RarityBonus::NONE
            }
        }
        Some(EquipSlot::MainWeapon | EquipSlot::SecondaryWeapon) => RarityBonus {
            min_damage: points(m),
            max_damage: points(m),
            ..RarityBonus::NONE
        },
        Some(EquipSlot::Armor) if rarity > 0 => {
            let mut armour = base_points(level, stats.heroic, m);
            if rarity == 8 {
                armour += draw(rng, 40, 101);
            }
            let dodge = draw(rng, (level * m).div_euclid(75), ((level + 30) * m).div_euclid(30));
            let magic = draw(rng, (level * m).div_euclid(50), ((level + 25) * m).div_euclid(25));
            let share = draw(rng, 70, 131);
            let left = armour - dodge - magic;
            // ⌊left / 2 × share / 100⌋.
            let ranged = (left * share).div_euclid(200);
            RarityBonus {
                melee_defence: points(left - ranged),
                ranged_defence: points(ranged),
                magic_defence: points(magic),
                dodge: points(dodge),
                ..RarityBonus::NONE
            }
        }
        Some(EquipSlot::Armor) => RarityBonus {
            melee_defence: points(m),
            ranged_defence: points(m),
            magic_defence: points(m),
            ..RarityBonus::NONE
        },
        _ => RarityBonus::NONE,
    }
}

/// The chance, in percent, that a reputation-priced item bought at a shop is of at least each rarity (index): every
/// such item is of rarity 1 at least.
///
/// Source: reference server, the NPC shop's purchase (`{ 100, 100, 70, 50, 30, 15, 5, 1 }` against a draw in
/// `0..100`); owner question 4 of `docs/plan/phase-7.md` (`Assumed`).
pub const REPUTATION_RARITY: [u8; 8] = [100, 100, 70, 50, 30, 15, 5, 1];

/// The rarity of a reputation-priced item bought at a shop: one draw in `0..100`, the highest rarity whose chance
/// is above it ([`REPUTATION_RARITY`]): 1 (30 %), 2 and 3 (20 % each), 4 (15 %), 5 (10 %), 6 (4 %), 7 (1 %).
#[must_use]
pub fn reputation_rarity(rng: &mut dyn Draw) -> i8 {
    let roll = rng.below(100);
    let rarity = REPUTATION_RARITY
        .iter()
        .rposition(|&chance| roll < u64::from(chance))
        .unwrap_or(0);
    i8::try_from(rarity).unwrap_or(0)
}

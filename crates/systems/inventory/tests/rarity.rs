//! The rarity bonus an item rolls when it is made (`docs/spec/items/commands.md` §2; `rules::items::rarity`, which
//! `$item` uses): the multipliers, the heroic item level, and the parts of each roll adding up to the rolled total.

use crate::support::{stats, vnum};
use game_api::Rng;
use game_api::items::RarityBonus;
use rules::items::rarity::{item_level, multiplier, roll};

#[test]
fn multipliers_follow_the_rarity_table() {
    let table: Vec<i64> = (-3..=9).map(multiplier).collect();
    assert_eq!(table, [0, -20, -10, 0, 1, 2, 3, 4, 5, 7, 10, 10, 0]);
}

#[test]
fn a_heroic_items_level_is_100_plus_a_quarter_above_20() {
    // The synthetic heroic weapon is level 10: 100 + ⌊(10 − 20) / 4⌋ = 97.
    assert_eq!(item_level(stats(vnum::HEROIC).0), 97);
    assert_eq!(item_level(stats(vnum::PLATE).0), 50);
}

#[test]
fn a_weapons_attack_is_split_between_damage_and_hit_rate() {
    for seed in 0..200 {
        let mut rng = Rng::seeded(seed);
        let bonus = roll(stats(vnum::HEROIC).0, 7, &mut rng);
        // ⌊(⌊97 / 5⌋ + 1 + 0.05) × 10⌋ = 200; the hit rate in ⌊97 × 10 / 25⌋ .. ⌊117 × 10 / 20⌋ + ⌊97 × 10 / 40⌋,
        // 38..82.
        assert!((38..82).contains(&bonus.hit_rate), "{bonus:?}");
        assert_eq!(bonus.min_damage + bonus.hit_rate, 200, "{bonus:?}");
        assert_eq!(bonus.min_damage, bonus.max_damage);
        let mut rng = Rng::seeded(seed);
        let eight = roll(stats(vnum::HEROIC).0, 8, &mut rng);
        assert!((240..301).contains(&(eight.min_damage + eight.hit_rate)), "{eight:?}");
    }
}

#[test]
fn an_armours_points_are_split_between_its_defences_and_dodge() {
    for seed in 0..200 {
        let mut rng = Rng::seeded(seed);
        let b = roll(stats(vnum::PLATE).0, 5, &mut rng);
        // ⌊(50 / 5 + 1) × 5⌋ = 55; dodge in ⌊250 / 75⌋ .. ⌊80 × 5 / 30⌋, magic in ⌊250 / 50⌋ .. ⌊75 × 5 / 25⌋.
        assert_eq!(
            b.melee_defence + b.ranged_defence + b.magic_defence + b.dodge,
            55,
            "{b:?}"
        );
        assert!((3..13).contains(&b.dodge), "{b:?}");
        assert!((5..15).contains(&b.magic_defence), "{b:?}");
    }
}

#[test]
fn a_negative_rarity_takes_its_multiplier_off_and_other_items_roll_nothing() {
    let mut rng = Rng::seeded(1);
    let sword = roll(stats(vnum::SWORD).0, -2, &mut rng);
    assert_eq!((sword.min_damage, sword.max_damage, sword.hit_rate), (-20, -20, 0));
    let armour = roll(stats(vnum::ARMOR).0, -1, &mut rng);
    assert_eq!(
        (
            armour.melee_defence,
            armour.ranged_defence,
            armour.magic_defence,
            armour.dodge
        ),
        (-10, -10, -10, 0)
    );
    assert_eq!(roll(stats(vnum::RING).0, 7, &mut rng), RarityBonus::NONE);
    assert_eq!(roll(stats(vnum::SWORD).0, 0, &mut rng), RarityBonus::NONE);
}

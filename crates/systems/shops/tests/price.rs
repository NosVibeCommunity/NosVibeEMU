//! The prices (D136): the tax shown and charged alike, sales, class points.

use game_api::skills::class_points_of as class_points;
use ids::{Class, ItemKind};
use system_shops::price::{sale, taxed, total, unit};

#[test]
fn a_rows_price_is_its_own_else_the_items() {
    assert_eq!(unit(Some(120), 80), 120);
    assert_eq!(unit(None, 80), 80);
}

#[test]
fn the_tax_rounds_each_unit_down_and_the_total_is_units_times_amount() {
    // Reference server: dignity icon 3 pays ×1.1, 4 ×1.2, 5 and 6 ×1.5.
    assert_eq!(taxed(55, 100), 55);
    assert_eq!(taxed(55, 110), 60); // 60.5 shown by the reference; ours shows and charges 60.
    assert_eq!(taxed(55, 150), 82);
    assert_eq!(total(taxed(55, 110), 3), 180);
    assert_eq!(total(u64::MAX, 2), u64::MAX, "saturates: refused as not enough gold");
}

#[test]
fn a_sale_pays_a_twentieth_at_least_one_and_the_sell_kind_its_full_price() {
    // Reference server: `ItemType.Sell ? price : max(1, price / 20)`.
    assert_eq!(sale(55, ItemKind::Weapon, 20), 2);
    assert_eq!(sale(10, ItemKind::Material, 20), 1);
    assert_eq!(sale(0, ItemKind::Material, 20), 1);
    assert_eq!(sale(40, ItemKind::Sell, 20), 40);
}

#[test]
fn class_points_come_from_the_class_and_job_level_less_the_skills_learned() {
    // Reference server: `(class > 0 ? 40 : 0) + job level × 2 − Σ CP cost`.
    assert_eq!(class_points(Class::Adventurer, 3, [4]), 2);
    assert_eq!(class_points(Class::Swordsman, 1, []), 42);
    assert_eq!(class_points(Class::Adventurer, 1, [4]), -2);
}

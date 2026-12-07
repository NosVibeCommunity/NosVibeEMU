//! The families' pure rules on the shard's side (`docs/spec/families/families.md`, `warehouse.md`): the name, the
//! texts' cut, the join date, the history's entries, the warehouse's eligibility, Salim's buttons.

use content::{FamilyUpgradeKind, ItemFlag};
use game_api::items::{ItemInstance, Lines, WallTime};
use game_api::realm::families::{FamilyLog, log_kind};
use ids::{CharacterId, ItemInstanceId, ItemKind, ItemVnum, Pocket, Rarity};
use system_families::answers::{civil, history_entry, join_stamp};
use system_families::founding::name_allowed;
use system_families::members::cut;
use system_families::stash::{stash_item, storable, upgrade_of};

/// 2026-12-07 15:30 UTC in microseconds since the epoch.
const DEC_7_2026_1530: i64 = 1_796_657_400_000_000;

/// Source: reference servers, the family creation (`^[a-zA-Z0-9_\-\*]*$`, 3 to 20 characters; research 2 §1.11).
#[test]
fn a_family_name_is_three_to_twenty_letters_digits_and_three_marks() {
    assert!(name_allowed("Abc", 3, 20));
    assert!(name_allowed("a_b-c*9", 3, 20));
    assert!(name_allowed(&"x".repeat(20), 3, 20));
    assert!(!name_allowed("ab", 3, 20));
    assert!(!name_allowed(&"x".repeat(21), 3, 20));
    assert!(!name_allowed("a b c", 3, 20));
    assert!(!name_allowed("Abé", 3, 20));
    assert!(!name_allowed("a|bc", 3, 20));
}

/// A family line is trimmed, its `^` a space, cut to its most characters; nothing left is nothing.
#[test]
fn a_family_line_is_trimmed_and_cut() {
    assert_eq!(cut("  hello^world^ ", 60).as_deref(), Some("hello world"));
    assert_eq!(cut("abcdef", 3).as_deref(), Some("abc"));
    assert_eq!(cut("ab ^cd", 3).as_deref(), Some("ab"));
    assert_eq!(cut(" ^ ", 60), None);
}

/// `gmbr`'s join date is `yyMMddHH` in UTC (the client's layout; the references' stray `)` left out).
#[test]
fn the_join_date_is_year_month_day_hour() {
    assert_eq!(civil(DEC_7_2026_1530), (2026, 12, 7, 15));
    assert_eq!(join_stamp(DEC_7_2026_1530).0, 26_120_715);
    assert_eq!(civil(0), (1970, 1, 1, 0));
    // A leap day.
    assert_eq!(civil(951_782_400_000_000), (2000, 2, 29, 0));
}

fn log(kind: u8, actor: &str, args: [&str; 3], at: i64) -> FamilyLog {
    FamilyLog {
        kind,
        actor: actor.into(),
        args: args.map(Into::into),
        at,
    }
}

/// Source: reference servers, the family history generator (research 2 §1.6: each kind's fields, the hours ago
/// rounded down, a quote's spaces as `0x0B`).
#[test]
fn each_history_kind_writes_its_fields() {
    let now = DEC_7_2026_1530;
    let hour = 3_600_000_000;
    let entry = |log: &FamilyLog| history_entry(log, now).0;
    assert_eq!(
        entry(&log(
            log_kind::DAILY_MESSAGE,
            "Ada",
            ["good day", "", ""],
            now - hour - 1
        )),
        "1|Ada|good\u{b}day|1"
    );
    assert_eq!(entry(&log(log_kind::FAMILY_LEVEL_UP, "-", ["3", "", ""], now)), "5|3|0");
    assert_eq!(
        entry(&log(log_kind::LEVEL_UP, "Ada", ["30", "", ""], now)),
        "6|Ada|30|0"
    );
    assert_eq!(
        entry(&log(log_kind::ITEM_UPGRADED, "Ada", ["1", "5", ""], now)),
        "7|Ada|1|5|0"
    );
    assert_eq!(
        entry(&log(log_kind::RIGHT_CHANGED, "Ada", ["2", "5", "1"], now)),
        "8|Ada|2|5|1|0"
    );
    assert_eq!(
        entry(&log(log_kind::AUTHORITY_CHANGED, "Ada", ["1", "Bo", ""], now)),
        "9|Ada|1|Bo|0"
    );
    assert_eq!(entry(&log(log_kind::MEMBER_LEAVE, "Bo", ["", "", ""], now)), "10|Bo|0");
    assert_eq!(
        entry(&log(log_kind::MEMBER_JOIN, "Ada", ["Cy", "", ""], now)),
        "11|Ada|Cy|0"
    );
    assert_eq!(
        entry(&log(log_kind::FAMILY_XP, "Keeper", ["500", "", ""], now)),
        "4|Keeper|500|0"
    );
}

/// Source: reference servers, the warehouse deposit (not tradable, not sellable, bound, specialist and quest items
/// refused; research 2 §1.10).
#[test]
fn bound_untradable_cards_and_quest_items_stay_out_of_the_warehouse() {
    let item = ItemInstance::new(ItemInstanceId::new(1), ItemVnum::new(1), 1);
    assert!(storable(&item, ItemKind::Weapon, &[]));
    assert!(!storable(&item, ItemKind::Weapon, &[ItemFlag::CannotTrade]));
    assert!(!storable(&item, ItemKind::Weapon, &[ItemFlag::CannotSell]));
    assert!(!storable(&item, ItemKind::Specialist, &[]));
    assert!(!storable(&item, ItemKind::Quest1, &[]));
    assert!(!storable(&item, ItemKind::Quest2, &[]));
    let mut bound = item;
    bound.bound = Some(CharacterId::new(5));
    assert!(!storable(&bound, ItemKind::Weapon, &[]));
}

/// The warehouse's forms of two items merge exactly when the items stack (`ItemInstance::stacks_with`): their number
/// and amount aside, a rarity, an upgrade, a bonus, a binding, an expiry or lines of their own keep them apart (PR #21
/// review: a merge kept one stack's properties and lost the other's).
#[test]
fn warehouse_stacks_merge_exactly_when_the_items_stack() {
    let base = ItemInstance::new(ItemInstanceId::new(1), ItemVnum::new(1002), 5);
    let mut other = base.clone();
    other.id = ItemInstanceId::new(2);
    other.amount = 9;
    let mut variants = vec![other.clone()];
    let mut v = other.clone();
    v.rarity = Rarity::new(3).unwrap();
    variants.push(v);
    let mut v = other.clone();
    v.upgrade = 2;
    variants.push(v);
    let mut v = other.clone();
    v.bonus.dodge = 4;
    variants.push(v);
    let mut v = other.clone();
    v.bound = Some(CharacterId::new(7));
    variants.push(v);
    let mut v = other.clone();
    v.expires_at = Some(WallTime(DEC_7_2026_1530));
    variants.push(v);
    let mut v = other.clone();
    v.lines = Some(Box::new(Lines::default()));
    variants.push(v);
    let mut v = other;
    v.vnum = ItemVnum::new(1003);
    variants.push(v);
    let mine = stash_item(&base, Pocket::Main);
    for variant in &variants {
        let theirs = stash_item(variant, Pocket::Main);
        assert_eq!(mine.stacks_with(&theirs), base.stacks_with(variant), "{variant:?}");
        assert_eq!(theirs.stacks_with(&mine), base.stacks_with(variant), "{variant:?}");
    }
    assert!(mine.stacks_with(&stash_item(&variants[0], Pocket::Main)));
    // Two items with equal lines stack in no pocket; nothing of the equipment does.
    let lined = &variants[variants.len() - 2];
    assert!(!stash_item(lined, Pocket::Main).stacks_with(&stash_item(lined, Pocket::Main)));
    assert!(!stash_item(&base, Pocket::Equipment).stacks_with(&stash_item(&base, Pocket::Equipment)));
}

/// Source: the client's `npctalk.dat` (Salim's page 7: the warehouse's two levels, the members' two).
#[test]
fn salims_buttons_name_four_upgrades() {
    assert_eq!(upgrade_of(1602), Some((FamilyUpgradeKind::Warehouse, 1)));
    assert_eq!(upgrade_of(1603), Some((FamilyUpgradeKind::Warehouse, 2)));
    assert_eq!(upgrade_of(1604), Some((FamilyUpgradeKind::Members, 1)));
    assert_eq!(upgrade_of(1605), Some((FamilyUpgradeKind::Members, 2)));
    assert_eq!(upgrade_of(1600), None);
}

/// Review R1-11: what each level up to the one reached gives (the synthetic rules: every second level above 2 gives
/// level × 20; every hero level hero level × 20), so the realm counts each level a jump passes.
#[test]
fn every_level_up_to_the_one_reached_has_its_award() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../synthetic-content");
    let content = content::load(&root).expect("the synthetic content loads");
    let (levels, heroes) = system_families::progress::awards(content.family_rules(), 7, 2);
    assert_eq!(&*levels, &[(4, 80), (6, 120)]);
    assert_eq!(&*heroes, &[(1, 20), (2, 40)]);
}

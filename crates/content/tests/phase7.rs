//! The economy data of format 5 (`docs/spec/content/format.md` §2–§3, `docs/plan/phase-7.md` D150): dialogs, shops,
//! recipes, the upgrade rules and the cost tables of the upgrade files on the synthetic content, their accessors at the
//! boundaries, the validation rules, the whole-content references and the diff of each new part.

use crate::support::{problems, synthetic};
use content::reload::{ContentKind, ContentPart};
use content::{AmuletEffect, ChangeSet, Content, ConvertSlot, Material, Producer, Reason};
use ids::{Class, ItemVnum, MapId, MonsterVnum, SkillVnum, SpawnId};

content::declare_reads!(
    /// The four new parts and the parts holding the new tables.
    struct Reads {
        Dialogs: ReadAtUse,
        Shops: ReadAtUse,
        Recipes: ReadAtUse,
        UpgradeRules: ReadAtUse,
        Shells: ReadAtUse,
        Runes: ReadAtUse,
        Cellons: ReadAtUse,
        Tattoos: ReadAtUse,
        SpecialistRules: ReadAtUse,
        WorldSettings: ReadAtUse,
    }
);

fn edited(content: &Content, path: &str, from: &str, to: &str) -> Result<content::Prepared, content::Refused> {
    let text = String::from_utf8(content.source().file(path).unwrap().to_vec()).unwrap();
    assert!(text.contains(from), "{path} holds {from:?}");
    let mut changes = ChangeSet::new();
    changes.write(path, text.replacen(from, to, 1).into_bytes());
    content::prepare(content, changes)
}

fn refused(content: &Content, path: &str, from: &str, to: &str) -> Vec<Reason> {
    match edited(content, path, from, to) {
        Ok(_) => panic!("{path}: {from:?} -> {to:?} is accepted"),
        Err(refused) => problems(&refused).into_iter().map(|(_, _, _, reason)| reason).collect(),
    }
}

#[test]
fn a_dialog_offers_exactly_the_buttons_it_lists() {
    let content = synthetic();
    let dialogs = content.view::<Reads>().dialogs();
    let town = dialogs.get(100).unwrap();
    assert!(town.offers_run(14, 0));
    assert!(!town.offers_run(14, 1) && !town.offers_run(2, 0));
    assert!(town.offers_run(12, 0) && !town.offers_run(12, 7));
    assert!(town.offers_run_kind(14) && town.offers_run_kind(12));
    assert!(!town.offers_run_kind(2));
    // A dialog's `shopping` names its shop's sign (council P7A N1).
    assert!(town.offers_shopping(1));
    assert!(!town.offers_shopping(2));
    assert!(dialogs.get(7).unwrap().runs.is_empty());
    assert!(dialogs.get(8).is_none());
    assert!(content.gaps().missing_dialogs.is_empty());
}

/// The shop signs (`shoptype.dat`): the services of a sign's window open the windows their tabs name, each with its
/// argument where the window needs one (council P7A N1).
#[test]
fn a_sign_offers_the_windows_of_its_services() {
    let content = synthetic();
    let dialogs = content.view::<Reads>().dialogs();
    let town = dialogs.sign(1).unwrap();
    for (kind, arg) in [(2, 0), (2, 3), (10, 0), (12, 7), (12, 8), (12, 9), (12, 41)] {
        assert!(town.offers_run(kind, arg), "n_run {kind} {arg}");
    }
    // Same kind, another window: n_run 12 opens only the windows its services name (D133); no production service.
    assert!(!town.offers_run(12, 42) && !town.offers_run(14, 0) && !town.offers_run(4, 0));
    let teacher = dialogs.sign(2).unwrap();
    assert!(!teacher.offers_run(2, 0));
    assert!(dialogs.sign(3).is_none());
    // A sign twice is refused.
    let reasons = refused(&content, "dialogs.toml", "[[sign]]\nid = 2", "[[sign]]\nid = 1");
    assert!(
        reasons.contains(&Reason::Duplicate {
            kind: ContentKind::Dialog,
            id: 1
        }),
        "{reasons:?}"
    );
}

#[test]
fn shop_rows_are_numbered_across_tabs_and_found_by_placement() {
    let content = synthetic();
    let shops = content.view::<Reads>().shops();
    let (map, shop) = shops.get(SpawnId::npc(1)).unwrap();
    assert_eq!(map, MapId::new(1));
    assert!(!shop.is_skill_shop());
    let slots: Vec<(u8, u16, u32)> = shop
        .items
        .iter()
        .map(|row| (row.tab, row.slot, row.item.get()))
        .collect();
    assert_eq!(slots, [(1, 0, 1), (1, 1, 1200), (1, 2, 12), (2, 3, 1243), (2, 4, 75)]);
    assert_eq!(shop.items_on(2).count(), 2);
    let weapon = shop.item_at(0).unwrap();
    assert_eq!((weapon.rarity, weapon.upgrade, weapon.price), (1, 2, None));
    assert_eq!(shop.item_at(2).unwrap().price, Some(120));
    assert!(shop.item_at(5).is_none());
    assert!(shop.has_tab(2) && !shop.has_tab(0));
    let (map, teacher) = shops.get(SpawnId::npc(2)).unwrap();
    assert_eq!(map, MapId::new(2));
    assert!(teacher.is_skill_shop());
    assert_eq!(teacher.menu, 1);
    assert_eq!(teacher.skill(SkillVnum::new(1800)).unwrap().slot, 1);
    assert!(teacher.skill(SkillVnum::new(201)).is_none());
    assert!(shops.get(SpawnId::npc(3)).is_none());
    assert!(shops.get(SpawnId::monster(1)).is_none());
    // A shop without a tab is a sign only (the reference data has 50): accepted, with nothing to sell.
    let sign = edited(
        &content,
        "shops/2.toml",
        "\n[[shop.tab]]\ntab = 0\nskills = [200, 1800, 1801, 1802, 1803, 1804]\n",
        "\n",
    )
    .unwrap_or_else(|refused| panic!("{refused}"));
    let (_, shop) = sign.content().shops().get(SpawnId::npc(2)).unwrap();
    assert!(shop.items.is_empty() && shop.skills.is_empty() && !shop.has_tab(0));
}

#[test]
fn recipes_are_found_by_producer_and_result() {
    let content = synthetic();
    let recipes = content.view::<Reads>().recipes();
    let at_npc: Vec<u32> = recipes
        .of(Producer::Npc(SpawnId::npc(1)))
        .map(|recipe| recipe.id)
        .collect();
    assert_eq!(at_npc, [1]);
    let with_item = recipes
        .making(Producer::Item(ItemVnum::new(1242)), ItemVnum::new(1201))
        .unwrap();
    assert_eq!(with_item.amount, 2);
    assert_eq!(
        &*with_item.materials,
        [Material { item: 1003, amount: 5 }, Material { item: 1242, amount: 1 }]
    );
    assert!(recipes.of(Producer::NpcVnum(MonsterVnum::new(2))).next().is_none());
    assert!(
        recipes
            .making(Producer::Npc(SpawnId::npc(1)), ItemVnum::new(1201))
            .is_none()
    );
}

#[test]
fn the_upgrade_rules_answer_at_their_boundaries() {
    let content = synthetic();
    let rules = content.view::<Reads>().upgrade_rules();
    assert!(rules.is_present());
    assert_eq!(rules.upgrade(false, 2).unwrap().fixed, 1000);
    // Heroic items read their own table (D146), which ends earlier here.
    assert_eq!(rules.upgrade(true, 1).unwrap().gold, 10_000);
    assert!(rules.upgrade(true, 2).is_none());
    assert!(rules.upgrade(false, 3).is_none());
    assert_eq!(rules.rarity_success(-2), 10_000);
    assert_eq!(rules.rarity_success(7), 2000);
    assert_eq!(rules.rarity_success(8), 0);
    // A normal item never draws rarity 8; a heroic one may (D146).
    assert_eq!(rules.rarity_weights(false).map(|row| row.rarity).max(), Some(7));
    assert_eq!(rules.rarity_weights(true).map(|row| row.rarity).max(), Some(8));
    let amulet = rules.amulet(ItemVnum::new(1208)).unwrap();
    assert_eq!(
        (amulet.effect, amulet.heroic, amulet.bonus, amulet.shell),
        (AmuletEffect::Protection, true, 1000, true)
    );
    assert_eq!(rules.sum(2).unwrap().success, 5000);
    assert!(rules.sum(3).is_none());
    assert_eq!(
        rules.partner_item(ConvertSlot::Armor, Class::Mage, false),
        Some(ItemVnum::new(1081))
    );
    assert_eq!(rules.partner_item(ConvertSlot::Weapon, Class::Mage, true), None);
    assert_eq!(
        rules.partner_item(ConvertSlot::SecondaryWeapon, Class::Swordsman, false),
        Some(ItemVnum::new(1081))
    );
    assert_eq!(
        rules.partner_item(ConvertSlot::SecondaryWeapon, Class::Mage, false),
        None
    );
    assert_eq!(rules.perfume_band(49, false).unwrap().gold, 500);
    assert!(rules.perfume_band(50, false).is_none());
    assert_eq!(rules.perfume_band(50, true).unwrap().gold, 5000);
}

#[test]
fn the_cost_tables_of_the_upgrade_files_answer() {
    let content = synthetic();
    let view = content.view::<Reads>();
    let shells = view.shells().rules();
    assert_eq!(shells.identify.levels_per_pearl, 10);
    assert_eq!(shells.upgrade_step(1).unwrap().downgrade, 1000);
    assert!(shells.upgrade_step(3).is_none());
    assert!(shells.upgrade_modes.divine.always_succeeds);
    assert_eq!(view.shells().options().first().unwrap().upgrade_bonus, 2);
    let carving = view.runes().carving();
    assert_eq!(carving.step(true, 1).unwrap().ruin, 500);
    assert!(carving.step(true, 2).is_none());
    assert_eq!(carving.step(false, 2).unwrap().ruin, 400);
    assert_eq!(carving.side(false).premium_bonus, 3000);
    let cellons = view.cellons().costs();
    assert_eq!(cellons.of_item(ItemVnum::new(1227)).unwrap().gold, 1400);
    assert_eq!(cellons.chance(0), Some(8500));
    assert_eq!(cellons.chance(3), None);
    let tattoos = view.tattoos().costs();
    assert_eq!(tattoos.learn.most, 2);
    assert_eq!(tattoos.step(1).unwrap().downgrade, 1000);
    let cards = view.specialists().cards();
    let step = cards.upgrade_step(1).unwrap();
    // A card of the group spends its group's souls; another card none of them.
    let souls: Vec<Material> = cards.souls(step, ItemVnum::new(50)).collect();
    assert_eq!(souls, [Material { item: 1235, amount: 2 }]);
    assert_eq!(cards.souls(step, ItemVnum::new(1055)).count(), 0);
    // A row without a group is every card's.
    assert_eq!(
        cards.souls(cards.upgrade_step(2).unwrap(), ItemVnum::new(1055)).count(),
        1
    );
    assert_eq!(cards.perfection_step(9).unwrap().stones, 1);
    assert_eq!(cards.perfection_step(99).unwrap().points, [1, 2]);
    assert!(cards.perfection_step(100).is_none());
    assert_eq!(cards.stone(ItemVnum::new(1051)), Some(ItemVnum::new(1237)));
    assert_eq!(cards.stone(ItemVnum::new(1055)), None);
    assert_eq!(cards.free_scroll(35).unwrap().cards, [50]);
    assert!(cards.free_scroll(38).is_none());
    assert_eq!(cards.upgrade_buff(19).map(|card| card.get()), Some(6));
    assert_eq!(cards.wings_look(2), Some(ItemVnum::new(71)));
    // The blessing from +20: the gem's element's card, else the card of no element.
    assert_eq!(cards.blessing_card(19, 1), None);
    assert_eq!(cards.blessing_card(20, 1).map(|card| card.get()), Some(8));
    assert_eq!(cards.blessing_card(20, 3).map(|card| card.get()), Some(2));
    assert_eq!(cards.gem_element(ItemVnum::new(1239)), Some(1));
    assert_eq!(cards.wings_item(ItemVnum::new(1246)).unwrap().needs, Some([2, 3]));
    assert_eq!(cards.perfection_effects.in_order(), [10, 10, 1, 100, 1, 1, 1, 1]);
    // While transformed at +20 with wings of design 2 and a fire gem: the wings' cards, the +20 buff, the blessing.
    let transformed: Vec<u16> = view
        .specialists()
        .transformed_cards(2, 20, 1)
        .map(|card| card.get())
        .collect();
    assert_eq!(transformed, [4, 21, 25, 8]);
}

#[test]
fn the_tax_is_the_lowest_row_at_or_above_the_dignity() {
    let content = synthetic();
    let economy = content.view::<Reads>().world().economy();
    assert_eq!((economy.npc_reach, economy.max_gold), (5, 1_000_000_000));
    let percents: Vec<u16> = [100, 0, -199, -200, -399, -400, -600, -800, -1000]
        .into_iter()
        .map(|dignity| economy.tax_percent(dignity))
        .collect();
    assert_eq!(percents, [100, 100, 100, 110, 110, 120, 150, 150, 150]);
}

#[test]
fn rates_above_the_unit_and_bad_rows_are_refused() {
    let content = synthetic();
    let equipment = "upgrades/equipment.toml";
    // An amulet's charges are its item's `uses` alone (council P7B U16): the rarity row names none.
    refused(
        &content,
        equipment,
        "{ item = 1207, effect = \"increase\" }",
        "{ item = 1207, effect = \"increase\", charges = 2 }",
    );
    assert_eq!(
        refused(
            &content,
            equipment,
            "fixed = 1000\nfail = 2000",
            "fixed = 9000\nfail = 2000"
        ),
        [Reason::Rates { sum: 11_000 }]
    );
    // Costs by level never fall.
    assert!(matches!(
        refused(&content, equipment, "gold = 2000\n", "gold = 900\n")[..],
        [Reason::OutOfRange { value: 900, .. }]
    ));
    assert_eq!(
        refused(
            &content,
            equipment,
            "{ item = 1200, amount = 2 }",
            "{ item = 1200, amount = 0 }"
        ),
        [Reason::Zero]
    );
    // A normal item's gamble draws at most rarity 8 in the table; 9 is out of range.
    assert!(matches!(
        refused(
            &content,
            equipment,
            "{ rarity = 8, weight = 50 }",
            "{ rarity = 9, weight = 50 }"
        )[..],
        [Reason::OutOfRange { value: 9, .. }]
    ));
    assert_eq!(
        refused(
            &content,
            "upgrades/shells.toml",
            "fail = 2500\ndowngrade = 2500",
            "fail = 7500\ndowngrade = 2600"
        ),
        [Reason::Rates { sum: 10_100 }]
    );
    assert_eq!(
        refused(
            &content,
            "upgrades/cellons.toml",
            "chances = [8500,",
            "chances = [10001,"
        ),
        [Reason::Rates { sum: 10_001 }]
    );
    // A perfection range without stones.
    assert_eq!(
        refused(&content, "specialists.toml", "stones = 1\n", "stones = 0\n"),
        [Reason::Zero]
    );
    assert_eq!(
        refused(
            &content,
            "specialists.toml",
            "group = \"first\"\nitem = 1237",
            "group = \"second\"\nitem = 1237"
        ),
        [Reason::UnknownName("second".into())]
    );
    assert_eq!(
        refused(
            &content,
            "recipes.toml",
            "producer_item = 1242\n",
            "producer_item = 1242\nnpc = 1\n"
        ),
        [Reason::Missing]
    );
}

#[test]
fn what_the_economy_tables_name_must_exist() {
    let content = synthetic();
    let unknown = |kind, id| Reason::Unknown { kind, id };
    assert_eq!(
        refused(&content, "shops/1.toml", "{ item = 1200 }", "{ item = 1999 }"),
        [unknown(ContentKind::Item, 1999)]
    );
    assert_eq!(
        refused(&content, "shops/2.toml", "skills = [200, 1800,", "skills = [200, 299,"),
        [unknown(ContentKind::Skill, 299)]
    );
    // A shop stands on an NPC placement of its own map.
    assert_eq!(
        refused(&content, "shops/1.toml", "npc = 1\n", "npc = 2\n"),
        [unknown(ContentKind::Spawn, 2)]
    );
    assert_eq!(
        refused(&content, "recipes.toml", "item = 8\nnpc = 1", "item = 8\nnpc = 9"),
        [unknown(ContentKind::Spawn, 9)]
    );
    assert_eq!(
        refused(
            &content,
            "upgrades/equipment.toml",
            "scroll = 1204\nreinforcement",
            "scroll = 1999\nreinforcement"
        ),
        [unknown(ContentKind::Item, 1999)]
    );
    assert_eq!(
        refused(
            &content,
            "specialists.toml",
            "upgrade = 18\ncard = 22",
            "upgrade = 18\ncard = 999"
        ),
        [unknown(ContentKind::Card, 999)]
    );
    // A dialog a placement names that `dialogs.toml` lacks is a gap, not a refusal (D150).
    let prepared = edited(&content, "spawns/1.toml", "dialog = 100", "dialog = 555").unwrap();
    assert_eq!(&*prepared.content().gaps().missing_dialogs, [555]);
}

#[test]
fn each_new_part_has_its_diff() {
    let content = synthetic();
    let diff = |path: &str, from: &str, to: &str| {
        let prepared = edited(&content, path, from, to).unwrap();
        content::Diff::between(&content, prepared.content())
    };
    let changed = diff("dialogs.toml", "shopping = [1]", "shopping = [1, 2]");
    assert_eq!(changed.dialogs().changed(), [100]);
    assert_eq!(changed.parts().collect::<Vec<_>>(), [ContentPart::Dialogs]);
    // A sign's services gate `n_run` as a dialog's buttons do: a sign-only edit is a dialogs change (PR #18 F8).
    let changed = diff(
        "dialogs.toml",
        "services = [1, 2, 4, 6, 10, 12, 20, 45]",
        "services = [1, 2, 4]",
    );
    assert_eq!(changed.signs().changed(), [1]);
    assert!(changed.dialogs().is_empty());
    assert_eq!(changed.parts().collect::<Vec<_>>(), [ContentPart::Dialogs]);
    assert_eq!(changed.to_string(), "signs: added none; removed none; changed 1");
    let changed = diff(
        "shops/1.toml",
        "{ item = 12, price = 120 }",
        "{ item = 12, price = 121 }",
    );
    assert_eq!(changed.shops().changed(), [SpawnId::npc(1)]);
    assert_eq!(
        changed.maps(ContentPart::Shops),
        content::Touched::Maps(&[MapId::new(1)])
    );
    let changed = diff(
        "recipes.toml",
        "{ item = 1003, amount = 5 }",
        "{ item = 1003, amount = 6 }",
    );
    assert_eq!(changed.recipes().changed(), [2]);
    let changed = diff("upgrades/equipment.toml", "gold = 1500", "gold = 1600");
    assert!(changed.upgrade_rules());
    assert_eq!(changed.parts().collect::<Vec<_>>(), [ContentPart::UpgradeRules]);
    // The cost tables of the upgrade files change their file's part.
    let changed = diff("upgrades/cellons.toml", "gold = 1400", "gold = 1500");
    assert_eq!(changed.parts().collect::<Vec<_>>(), [ContentPart::Cellons]);
    let changed = diff("upgrades/tattoos.toml", "remover = 1230", "remover = 1229");
    assert_eq!(changed.parts().collect::<Vec<_>>(), [ContentPart::Tattoos]);
    let changed = diff("upgrades/runes.toml", "fortune_bonus = 500", "fortune_bonus = 600");
    assert_eq!(changed.parts().collect::<Vec<_>>(), [ContentPart::Runes]);
    let changed = diff("world.toml", "npc_reach = 5", "npc_reach = 6");
    assert_eq!(changed.parts().collect::<Vec<_>>(), [ContentPart::WorldSettings]);
}

/// `[economy]` and a recipe's rarity are range-checked (council P7A N12); `[[full_potion]]` names a potion once, with
/// a pool (N8).
#[test]
fn economy_values_recipe_rarities_and_full_potions_are_checked() {
    let content = synthetic();
    let out_of_range = |value: i64, least: i64, most: i64| Reason::OutOfRange { value, least, most };
    for (from, to, reason) in [
        (
            "durable_retry_ms = 10_000",
            "durable_retry_ms = 0",
            out_of_range(0, 1, 3_600_000),
        ),
        (
            "durable_retry_ms = 10_000",
            "durable_retry_ms = 3_600_001",
            out_of_range(3_600_001, 1, 3_600_000),
        ),
        ("sell_divisor = 20", "sell_divisor = 0", Reason::Zero),
        ("percent = 110", "percent = 0", Reason::Zero),
        (
            "max_gold = 1_000_000_000",
            "max_gold = 9_223_372_036_854_775_808",
            out_of_range(i64::MAX, 0, i64::MAX),
        ),
    ] {
        let reasons = refused(&content, "world.toml", from, to);
        assert!(reasons.contains(&reason), "{to}: {reasons:?}");
    }
    let reasons = refused(&content, "recipes.toml", "item = 8\n", "item = 8\nrarity = 9\n");
    assert!(reasons.contains(&out_of_range(9, -2, 8)), "{reasons:?}");
    assert!(edited(&content, "recipes.toml", "item = 8\n", "item = 8\nrarity = -2\n").is_ok());
    for (to, reason) in [
        (
            "item = 9999",
            Reason::Unknown {
                kind: ContentKind::Item,
                id: 9999,
            },
        ),
        ("item = 1003", Reason::NotForKind(ids::ItemKind::Material)),
    ] {
        let reasons = refused(&content, "world.toml", "item = 1249", to);
        assert!(reasons.contains(&reason), "{to}: {reasons:?}");
    }
    let reasons = refused(&content, "world.toml", "hp = true\nmp = true", "hp = false");
    assert!(reasons.contains(&Reason::Missing), "{reasons:?}");
    let full = content
        .view::<Reads>()
        .world()
        .full_potion(ItemVnum::new(1249))
        .unwrap();
    assert!(full.hp && full.mp);
    assert!(
        content
            .view::<Reads>()
            .world()
            .full_potion(ItemVnum::new(1001))
            .is_none()
    );
}

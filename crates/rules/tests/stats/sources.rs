//! Each source of this phase (`docs/spec/stats/sheet.md` §3.2): a worn item's own numbers, rarity, upgrade and
//! effects, its shell, rune and cellon lines, the fairy, the tattoos; inert sources add nothing. On the synthetic
//! content (`synthetic-content/items/00.toml`, `upgrades/*.toml`, `skills/00.toml`).

use crate::stats::support::{TestGear, Worn, items, sheet, sheet_on, with};
use content::Element;
use effects::{Bucket, Condition, StatId, TriggerEvent};
use ids::{Class, EquipSlot, SkillVnum};
use rules::stats::{Bonus, FairyProfile, ItemPart, ProfileField, Source, Target, window};

const SWORD: u32 = 1;
const BOW: u32 = 8;
const TUNIC: u32 = 12;
const HAT: u32 = 20;
const RING: u32 = 30;
const FAIRY: u32 = 40;
const SPECIALIST: u32 = 50;

fn main_weapon() -> Worn {
    Worn::new(EquipSlot::MainWeapon, SWORD)
}

/// Reference server (player entity, damage and hit rate by weapon): a weapon's damage, hit rate and critical values
/// count for its own attack only. The synthetic sword: 14–23, hit 17, crit 3 % / 60 %; a level-1 synthetic
/// swordsman's base melee attack is 10 and melee hit rate 22.
#[test]
fn a_weapon_adds_its_numbers_to_its_own_attack() {
    let bare = window(&sheet(Class::Swordsman, 1, &TestGear::default()));
    let armed = sheet(Class::Swordsman, 1, &TestGear::wearing([main_weapon()]));
    let w = window(&armed);
    assert_eq!((w.main.min, w.main.max, w.main.hit), (24, 33, 39));
    assert_eq!((w.main.crit_chance, w.main.crit_damage), (3, 60));
    assert_eq!(w.secondary, bare.secondary, "the secondary attack does not change");
    let weapon = armed.main().weapon.unwrap();
    assert_eq!((weapon.min, weapon.max, weapon.hit), (14, 23, 17));
    assert_eq!(
        armed.main().attack(),
        10,
        "the attack without the weapon (the damage research's P)"
    );
}

/// Reference server (item instance, its "additional values"): the rarity bonus rolled at creation adds to the
/// weapon's damage and hit rate, recorded as the rarity part.
#[test]
fn a_rarity_bonus_adds_to_the_weapon_and_is_its_own_part() {
    let bonus = Bonus {
        min_damage: 5,
        max_damage: 5,
        hit_rate: 3,
        ..Bonus::default()
    };
    let sheet = sheet(Class::Swordsman, 1, &TestGear::wearing([main_weapon().bonus(bonus)]));
    let w = window(&sheet);
    assert_eq!((w.main.min, w.main.max, w.main.hit), (29, 38, 42));
    let rarity: Vec<_> = sheet
        .contributions()
        .iter()
        .filter(|c| {
            matches!(
                c.source,
                Source::Item {
                    part: ItemPart::Rarity,
                    ..
                }
            )
        })
        .map(|c| (c.target, c.value))
        .collect();
    assert_eq!(
        rarity,
        [
            (Target::Profile(ProfileField::MainMin), 5),
            (Target::Profile(ProfileField::MainMax), 5),
            (Target::Profile(ProfileField::MainHit), 3),
        ]
    );
}

/// Reference server (`sc`): the window shows each weapon's and the armour's upgrade; the upgrade's damage and
/// defence bonus is the damage pipeline's (the upgrade lead, Phase 5), not the window's.
#[test]
fn upgrades_are_shown_and_left_to_the_pipeline() {
    let gear = TestGear::wearing([
        main_weapon().upgrade(7),
        Worn::new(EquipSlot::SecondaryWeapon, BOW).upgrade(13),
        Worn::new(EquipSlot::Armor, TUNIC).upgrade(9),
    ]);
    let sheet = sheet(Class::Swordsman, 1, &gear);
    let w = window(&sheet);
    assert_eq!((w.main.upgrade, w.secondary.upgrade, w.armor_upgrade), (7, 13, 9));
    assert_eq!(
        (w.main.min, w.main.max),
        (24, 33),
        "no damage from the upgrade in the window"
    );
}

/// Reference server (player statistics): the armour's defences and dodge (one dodge, for melee and ranged) and any
/// other worn item's add to the character's; the armour's own numbers are kept for the upgrade lead.
#[test]
fn armour_and_other_items_add_their_defences() {
    let gear = TestGear::wearing([Worn::new(EquipSlot::Armor, TUNIC), Worn::new(EquipSlot::Hat, HAT)]);
    let sheet = sheet(Class::Swordsman, 1, &gear);
    let w = window(&sheet);
    // Base 5 / 5 / 5 and dodge 10 / 10; tunic 12 / 10 / 8, dodge 6; hat 2 / 2 / 2.
    assert_eq!(
        (
            w.melee_defence,
            w.ranged_defence,
            w.magic_defence,
            w.melee_dodge,
            w.ranged_dodge
        ),
        (19, 17, 15, 16, 16)
    );
    let armour = sheet.defence().armour.unwrap();
    assert_eq!(
        (armour.melee, armour.ranged, armour.magic, armour.dodge),
        (12, 10, 8, 6)
    );
}

/// Decision D76: a specialist card can be worn and adds nothing while its wearer is not transformed (the Squire Card
/// has resistances; transformed, `specialist.rs`).
#[test]
fn a_specialist_card_adds_nothing_untransformed() {
    let bare = sheet(Class::Swordsman, 20, &TestGear::default());
    let worn = sheet(
        Class::Swordsman,
        20,
        &TestGear::wearing([Worn::new(EquipSlot::Specialist, SPECIALIST)]),
    );
    assert_eq!(worn, bare);
}

/// Plan D67: an item whose definition the content no longer has is inert; it adds nothing.
#[test]
fn an_item_without_a_definition_is_inert() {
    let bare = sheet(Class::Mage, 10, &TestGear::default());
    let worn = sheet(Class::Mage, 10, &TestGear::wearing([Worn::new(EquipSlot::Ring, 4242)]));
    assert_eq!(worn, bare);
}

/// An item's effects decode for its slot (D60): the Copper Ring's 3.1 +5 is "all attacks +5", on both attacks; the
/// Practice Sword's 25.1 (cast 1) is a proc on attack with its chance and card.
#[test]
fn an_items_effects_are_contributions_of_their_slot() {
    let gear = TestGear::wearing([main_weapon(), Worn::new(EquipSlot::Ring, RING)]);
    let sheet = sheet(Class::Swordsman, 1, &gear);
    let w = window(&sheet);
    assert_eq!((w.main.min, w.secondary.min), (29, 15));
    let ring = sheet.sources_of(Target::Stat(StatId::AttackFlatAll)).next().unwrap();
    assert!(matches!(
        ring.source,
        Source::Item {
            slot: EquipSlot::Ring,
            part: ItemPart::Effect { index: 0 },
            ..
        }
    ));
    let [proc] = sheet.procs() else {
        panic!("one proc: {:?}", sheet.procs())
    };
    assert_eq!(proc.effect.when, effects::Activation::Trigger(TriggerEvent::Attack));
    assert_eq!((proc.chance, proc.effect.args.card()), (4, Some(ids::CardId::new(1))));
}

/// Catalogue §0: an item's level-scaled value resolves with its holder's level.
#[test]
fn a_level_scaled_value_resolves_with_the_holders_level() {
    let content = with(&[(
        "items/02.toml",
        &items(&[(2000, "ring", r#"{ bcard = "3.1", first = 2, scale = "level" }"#)]),
    )]);
    let gear = TestGear::wearing([Worn::new(EquipSlot::Ring, 2000)]);
    let sheet = sheet_on(&content, Class::Adventurer, 40, &gear);
    assert_eq!(sheet.total(StatId::AttackFlatAll), 80);
}

/// Shells (`effects::decode::shell`; reference server: each weapon's shell values count for that weapon): enhanced
/// damage on the main weapon raises the main attack only; a race shell is kept apart with its condition (the owner's
/// S-% bucket, before defence); an armour shell's melee defence adds to the character's.
#[test]
fn shell_lines_add_by_their_option() {
    let gear = TestGear::wearing([
        main_weapon().shell(1, 15).shell(9, 10),
        Worn::new(EquipSlot::SecondaryWeapon, BOW),
        Worn::new(EquipSlot::Armor, TUNIC).shell(51, 60),
    ]);
    let sheet = sheet(Class::Swordsman, 1, &gear);
    let w = window(&sheet);
    assert_eq!((w.main.min, w.main.max), (39, 48));
    assert_eq!(
        (w.secondary.min, w.secondary.max),
        (20, 24),
        "base 10 and the bow's 10–14"
    );
    assert_eq!(w.melee_defence, 5 + 12 + 60);
    let [plant] = sheet.conditional() else {
        panic!("{:?}", sheet.conditional())
    };
    assert_eq!(
        (plant.target, plant.value, plant.effect.condition),
        (Target::Bucket(Bucket::BaseSPct), 10, Condition::TargetPlant)
    );
    assert_eq!(
        sheet.bucket(Bucket::BaseSPct),
        0,
        "a conditional value is never in a total"
    );
}

/// D148: a line the shell upgrade raised counts `value + weight × the option's upgrade bonus` (second reference server,
/// the shell upgrade bonus provider): the synthetic armour option 51 adds 2 a weight.
#[test]
fn a_weighted_shell_line_adds_its_upgrade_bonus() {
    let gear = TestGear::wearing([
        main_weapon(),
        Worn::new(EquipSlot::Armor, TUNIC).weighted_shell(51, 60, 2),
    ]);
    let sheet = sheet(Class::Swordsman, 1, &gear);
    assert_eq!(window(&sheet).melee_defence, 5 + 12 + 60 + 2 * 2);
}

/// Shell critical chance on one weapon counts for that weapon; critical chance from a BCard counts for both (reference
/// server: shell values per weapon, 5.1 on both).
#[test]
fn shell_crits_stay_on_their_weapon() {
    let content = with(&[(
        "upgrades/shells.toml",
        &format!(
            "{}\n[[option]]\nid = 15\ntext = 1\nranges = {{ c = [1, 10] }}\n",
            include_str!("../../../../synthetic-content/upgrades/shells.toml")
        ),
    )]);
    let gear = TestGear::wearing([
        main_weapon().shell(15, 6),
        Worn::new(EquipSlot::SecondaryWeapon, BOW).rune(2, 2),
    ]);
    let sheet = sheet_on(&content, Class::Swordsman, 1, &gear);
    let w = window(&sheet);
    // Main: the sword's 3, its shell's 6, the bow's rune 5.1 +5; secondary: the rune only.
    assert_eq!((w.main.crit_chance, w.secondary.crit_chance), (14, 5));
    assert_eq!(sheet.total(StatId::CritChance), 11, "the total lists every source");
}

/// Carved runes are BCards at their tier (`upgrades/runes.toml`: rune 1 is 3.1 7 / 13 / 21); a rune the content no
/// longer has is inert.
#[test]
fn rune_lines_add_at_their_tier() {
    let gear = TestGear::wearing([main_weapon().rune(1, 2).rune(99, 1).rune(1, 9)]);
    let sheet = sheet(Class::Swordsman, 1, &gear);
    assert_eq!(sheet.total(StatId::AttackFlatAll), 13);
    let rune = sheet.sources_of(Target::Stat(StatId::AttackFlatAll)).next().unwrap();
    assert!(matches!(
        rune.source,
        Source::Item {
            part: ItemPart::Rune { line: 0 },
            ..
        }
    ));
}

/// Cellons (`effects::decode::cellon`): max HP adds to the HP maximum after the percent; less MP used lowers
/// `mp_cost.pct`; an option the content does not have is inert.
#[test]
fn cellon_lines_add_by_their_option() {
    let ring = Worn::new(EquipSlot::Ring, RING)
        .cellon(0, 100)
        .cellon(4, 5)
        .cellon(3, 9);
    let sheet = sheet(Class::Adventurer, 1, &TestGear::wearing([ring]));
    assert_eq!(window(&sheet).hp_max, 221 + 100);
    assert_eq!(sheet.total(StatId::MpCostPct), -5);
    assert_eq!(sheet.total(StatId::MpRegenFlat), 0);
}

/// Reference server (element rate): the fairy's element, and its rate from the definition and the instance (and
/// 96.1 effects) in `element.fairy`.
#[test]
fn the_fairy_gives_its_element_and_rate() {
    let fairy = Worn::new(EquipSlot::Fairy, FAIRY).fairy_rate(10);
    let worn = sheet(Class::Archer, 1, &TestGear::wearing([fairy]));
    assert_eq!(
        worn.fairy(),
        Some(FairyProfile {
            element: Element::Fire,
            rate: 40
        })
    );
    assert_eq!(sheet(Class::Archer, 1, &TestGear::default()).fairy(), None);
}

/// Tattoos are skills (D57): Fern Mark (700, 3.1 +10) adds to both attacks, with its slot, skill and level as the
/// source; a skill no tattoo design names is inert.
#[test]
fn a_tattoo_adds_its_skills_effects() {
    let gear = TestGear::default().tattoo(0, 700, 3).tattoo(1, 1, 9);
    let sheet = sheet(Class::Swordsman, 1, &gear);
    assert_eq!(sheet.total(StatId::AttackFlatAll), 10);
    let [tattoo] = sheet
        .sources_of(Target::Stat(StatId::AttackFlatAll))
        .collect::<Vec<_>>()[..]
    else {
        panic!()
    };
    assert_eq!(
        tattoo.source,
        Source::Tattoo {
            index: 0,
            skill: SkillVnum::new(700),
            level: 3,
            effect: 0
        }
    );
}

/// A tattoo slot with a cast type is a proc on that cast (`Container::Tattoo`, `effects.md` §3.2): the sheet reads the
/// slots the content decoded for the tattoo (`View::tattoo_effects`), not the skill's per-cast effects.
#[test]
fn a_tattoo_slot_with_a_cast_type_is_a_proc() {
    let skills = include_str!("../../../../synthetic-content/skills/00.toml").replacen(
        r#"effects = [{ bcard = "3.1", first = 10 }]"#,
        r#"effects = [{ bcard = "25.1", first = 30, second = 2, cast = 1 }]"#,
        1,
    );
    let content = with(&[("skills/00.toml", &skills)]);
    let sheet = sheet_on(&content, Class::Swordsman, 1, &TestGear::default().tattoo(0, 700, 3));
    let [proc] = sheet.procs() else {
        panic!("one proc: {:?}", sheet.procs())
    };
    assert_eq!(proc.effect.when, effects::Activation::Trigger(TriggerEvent::Attack));
    assert_eq!((proc.chance, proc.effect.args.card()), (30, Some(ids::CardId::new(2))));
    assert_eq!(sheet.total(StatId::AttackFlatAll), 0);
}

/// Shells 86 and 87 dodge in PvP only (client texts 2910 and 2911; council P4A): 86 adds to the PvP magic dodge, a
/// total the pipeline reads in PvP; 87, the guaranteed dodge, carries its PvP condition and stays out of the total.
#[test]
fn the_pvp_dodge_shells_count_in_pvp_only() {
    let content = with(&[(
        "upgrades/shells.toml",
        &format!(
            "{}\n[[option]]\nid = 86\ntext = 1\nranges = {{ c = [1, 9] }}\n\n[[option]]\nid = 87\ntext = 1\nranges = {{ c = [1, 9] }}\n",
            include_str!("../../../../synthetic-content/upgrades/shells.toml")
        ),
    )]);
    let gear = TestGear::wearing([Worn::new(EquipSlot::Armor, TUNIC).shell(86, 7).shell(87, 4)]);
    let sheet = sheet_on(&content, Class::Swordsman, 1, &gear);
    assert_eq!(sheet.total(StatId::DodgePvpMagic), 7);
    assert_eq!(sheet.total(StatId::DodgeGuaranteedChance), 0);
    let [dodge] = sheet.conditional() else {
        panic!("{:?}", sheet.conditional())
    };
    assert_eq!(
        (dodge.target, dodge.value, dodge.effect.condition),
        (Target::Stat(StatId::DodgeGuaranteedChance), 4, Condition::Pvp)
    );
}

/// A rune power names the card it applies (`upgrades/runes.toml`: rune 4 is 116.3, chance 5 / 10 / 15, card 2): a proc
/// with its tier's chance and the card (council P4A).
#[test]
fn a_rune_power_is_a_proc_naming_its_card() {
    let gear = TestGear::wearing([Worn::new(EquipSlot::Armor, TUNIC).rune(4, 2)]);
    let sheet = sheet(Class::Swordsman, 1, &gear);
    let [proc] = sheet.procs() else {
        panic!("one proc: {:?}", sheet.procs())
    };
    assert_eq!(proc.effect.when, effects::Activation::Trigger(TriggerEvent::Defend));
    assert_eq!((proc.chance, proc.effect.args.card()), (10, Some(ids::CardId::new(2))));
}

/// The family's attack and defence upgrade: its percent to the dealt bucket and off the received one, as one source
/// (`docs/spec/stats/sheet.md` §3.9). Source: reference servers, the damage extension (the attacker's multiplier
/// plus the percent, the defender's received multiplier minus it).
#[test]
fn the_familys_percent_adds_to_damage_dealt_and_takes_from_damage_received() {
    let bare = sheet(Class::Swordsman, 1, &TestGear::default());
    assert_eq!(
        (bare.bucket(Bucket::TotalFamily), bare.bucket(Bucket::TotalReceived)),
        (0, 0)
    );
    let gear = TestGear {
        family: 4,
        ..TestGear::default()
    };
    let member = sheet(Class::Swordsman, 1, &gear);
    assert_eq!(member.bucket(Bucket::TotalFamily), 4);
    assert_eq!(member.bucket(Bucket::TotalReceived), -4);
    assert!(
        member
            .contributions()
            .iter()
            .any(|c| c.source == Source::Family { percent: 4 }),
        "one family source"
    );
}

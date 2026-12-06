//! A partner's equipment rules (`docs/spec/items/equipment.md` §6), one test per rule, from the reference server's
//! partner equip handler: `system_inventory::partner::check` on the synthetic content's items and tables.

use crate::support::{content, stats, vnum};
use content::AttackKind;
use ids::{ItemVnum, PartnerPart};
use system_inventory::partner::{PartnerRefusal, PartnerWearer, check, kind_of_card, kind_of_classes};

/// The synthetic partner gear (`companions.toml` `[partner_gear]`, heroic level 8).
const WEAPON: ItemVnum = ItemVnum::new(1080);
const ARMOUR: ItemVnum = ItemVnum::new(1081);
const HEROIC_WEAPON: ItemVnum = ItemVnum::new(1084);
const ARCHER_ARMOUR: ItemVnum = ItemVnum::new(1085);
const CARD: ItemVnum = ItemVnum::new(1055);
const RANGED_CARD: ItemVnum = ItemVnum::new(1086);

/// A level-5 melee partner, untransformed, of an owner without hero levels.
const MELEE: PartnerWearer = PartnerWearer {
    level: 5,
    attack: Some(AttackKind::Melee),
    transformed: false,
    card_cooldown: 0,
    owner_hero_level: 0,
};

fn wear(wearer: &PartnerWearer, item: ItemVnum) -> Result<PartnerPart, PartnerRefusal> {
    let content = content();
    check(wearer, stats(item).0, content.companions(), item.get())
}

#[test]
fn partner_gear_goes_to_its_part() {
    assert_eq!(wear(&MELEE, WEAPON), Ok(PartnerPart::Weapon));
    assert_eq!(wear(&MELEE, ARMOUR), Ok(PartnerPart::Armor));
    assert_eq!(wear(&MELEE, vnum::GLOVES), Ok(PartnerPart::Gloves));
    assert_eq!(wear(&MELEE, vnum::BOOTS), Ok(PartnerPart::Boots));
    assert_eq!(wear(&MELEE, CARD), Ok(PartnerPart::Specialist));
}

#[test]
fn an_item_of_a_slot_a_partner_has_not_is_refused() {
    assert_eq!(wear(&MELEE, vnum::HAT), Err(PartnerRefusal::CantWear));
    assert_eq!(wear(&MELEE, vnum::RING), Err(PartnerRefusal::CantWear));
}

#[test]
fn a_main_weapon_or_armour_must_be_a_partners() {
    assert_eq!(wear(&MELEE, vnum::SWORD), Err(PartnerRefusal::CantWear));
    assert_eq!(wear(&MELEE, vnum::ARMOR), Err(PartnerRefusal::CantWear));
}

#[test]
fn a_secondary_weapon_needs_no_list_and_is_worn_as_the_weapon() {
    let mut wearer = MELEE;
    wearer.level = 30;
    assert_eq!(wear(&wearer, vnum::CROSSBOW), Ok(PartnerPart::Weapon));
}

#[test]
fn a_card_must_be_a_partners_card_of_its_attack_kind_untransformed_and_cooled_down() {
    assert_eq!(wear(&MELEE, vnum::CARD), Err(PartnerRefusal::Silent));
    let transformed = PartnerWearer {
        transformed: true,
        ..MELEE
    };
    assert_eq!(wear(&transformed, CARD), Err(PartnerRefusal::Silent));
    assert_eq!(wear(&MELEE, RANGED_CARD), Err(PartnerRefusal::CantWear));
    let ranged = PartnerWearer {
        attack: Some(AttackKind::Ranged),
        ..MELEE
    };
    assert_eq!(wear(&ranged, RANGED_CARD), Ok(PartnerPart::Specialist));
    let cooling = PartnerWearer {
        card_cooldown: 12,
        ..MELEE
    };
    assert_eq!(wear(&cooling, CARD), Err(PartnerRefusal::Cooldown(12)));
}

#[test]
fn the_level_must_reach_the_items_and_a_heroic_one_needs_hero_levels_and_the_heroic_level() {
    let low = PartnerWearer { level: 0, ..MELEE };
    assert_eq!(wear(&low, WEAPON), Err(PartnerRefusal::CantWear));
    // Heroic level 5: the owner's hero level 5 and a partner of level 8.
    let hero = PartnerWearer {
        owner_hero_level: 5,
        ..MELEE
    };
    assert_eq!(wear(&hero, HEROIC_WEAPON), Err(PartnerRefusal::CantWear));
    let grown = PartnerWearer { level: 8, ..hero };
    assert_eq!(wear(&grown, HEROIC_WEAPON), Ok(PartnerPart::Weapon));
    let no_hero = PartnerWearer { level: 8, ..MELEE };
    assert_eq!(wear(&no_hero, HEROIC_WEAPON), Err(PartnerRefusal::CantWear));
}

#[test]
fn a_weapons_or_armours_class_must_fit_the_partners_attack_kind() {
    assert_eq!(wear(&MELEE, ARCHER_ARMOUR), Err(PartnerRefusal::CantWear));
    let ranged = PartnerWearer {
        attack: Some(AttackKind::Ranged),
        ..MELEE
    };
    assert_eq!(wear(&ranged, ARCHER_ARMOUR), Ok(PartnerPart::Armor));
    assert_eq!(wear(&ranged, WEAPON), Err(PartnerRefusal::CantWear));
    // Gloves fit any partner.
    assert_eq!(wear(&ranged, vnum::GLOVES), Ok(PartnerPart::Gloves));
}

#[test]
fn the_classes_and_partner_classes_name_attack_kinds() {
    use ids::Class;
    assert_eq!(kind_of_classes(&[]), Some(AttackKind::Melee));
    assert_eq!(kind_of_classes(&[Class::Swordsman]), Some(AttackKind::Melee));
    assert_eq!(kind_of_classes(&[Class::Archer]), Some(AttackKind::Ranged));
    assert_eq!(kind_of_classes(&[Class::Mage]), Some(AttackKind::Magic));
    assert_eq!(kind_of_classes(&[Class::Adventurer, Class::Swordsman]), None);
    assert_eq!(kind_of_card(2), Some(AttackKind::Magic));
    assert_eq!(kind_of_card(3), None);
}

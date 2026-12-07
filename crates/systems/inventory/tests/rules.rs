//! The equip rules (`docs/spec/items/equipment.md` §1), one test per rule, ported from the reference server's equip
//! handler: `system_inventory::equip::check` on the synthetic content's items.

use crate::support::{item, stats, vnum};
use content::{Element, Specialist};
use ids::{CharacterId, Class, EquipSlot, Gender, Rarity};
use system_inventory::equip::{Allowed, Refusal, Wearer, check};

/// A level-1 adventurer, job level 1, a man.
const ADVENTURER: Wearer = Wearer {
    character: CharacterId::new(1),
    class: Class::Adventurer,
    gender: Gender::Male,
    level: 1,
    job_level: 1,
    hero_level: 0,
    transformed: None,
};

fn allowed(slot: EquipSlot, bind: bool) -> Result<Allowed, Refusal> {
    Ok(Allowed { slot, bind })
}

#[test]
fn an_ordinary_item_goes_to_its_slot_without_binding() {
    let sword = item(1, vnum::SWORD, 1);
    assert_eq!(
        check(&ADVENTURER, &sword, Some(stats(vnum::SWORD)), false),
        allowed(EquipSlot::MainWeapon, false)
    );
    let armor = item(2, vnum::ARMOR, 1);
    assert_eq!(
        check(&ADVENTURER, &armor, Some(stats(vnum::ARMOR)), false),
        allowed(EquipSlot::Armor, false)
    );
}

#[test]
fn an_inert_item_cannot_be_worn() {
    assert_eq!(
        check(&ADVENTURER, &item(1, vnum::GONE, 1), None, false),
        Err(Refusal::CantWear)
    );
}

#[test]
fn what_is_not_worn_is_refused_silently() {
    let potion = item(1, vnum::POTION, 1);
    assert_eq!(
        check(&ADVENTURER, &potion, Some(stats(vnum::POTION)), false),
        Err(Refusal::Silent)
    );
}

#[test]
fn the_level_and_the_hero_level_must_reach_the_item() {
    let plate = item(1, vnum::PLATE, 1);
    assert_eq!(
        check(&ADVENTURER, &plate, Some(stats(vnum::PLATE)), false),
        Err(Refusal::CantWear)
    );
    let at_50 = Wearer {
        level: 50,
        ..ADVENTURER
    };
    assert!(check(&at_50, &plate, Some(stats(vnum::PLATE)), false).is_ok());
    // The heroic sword needs hero level 10, whatever the level.
    let heroic = item(2, vnum::HEROIC, 1);
    let at_99 = Wearer {
        level: 99,
        ..ADVENTURER
    };
    assert_eq!(
        check(&at_99, &heroic, Some(stats(vnum::HEROIC)), false),
        Err(Refusal::CantWear)
    );
    let hero = Wearer {
        hero_level: 10,
        ..ADVENTURER
    };
    assert_eq!(
        check(&hero, &heroic, Some(stats(vnum::HEROIC)), false),
        allowed(EquipSlot::MainWeapon, false)
    );
}

#[test]
fn the_sex_must_fit() {
    let mask = item(1, vnum::MASK, 1);
    assert_eq!(
        check(&ADVENTURER, &mask, Some(stats(vnum::MASK)), false),
        Err(Refusal::CantWear)
    );
    let woman = Wearer {
        gender: Gender::Female,
        ..ADVENTURER
    };
    assert_eq!(
        check(&woman, &mask, Some(stats(vnum::MASK)), false),
        allowed(EquipSlot::Mask, false)
    );
}

#[test]
fn the_class_must_fit_except_for_jewellery_gloves_and_boots() {
    let bow = item(1, vnum::HUNTER_BOW, 1);
    assert_eq!(
        check(&ADVENTURER, &bow, Some(stats(vnum::HUNTER_BOW)), false),
        Err(Refusal::CantWear)
    );
    let archer = Wearer {
        class: Class::Archer,
        ..ADVENTURER
    };
    assert!(check(&archer, &bow, Some(stats(vnum::HUNTER_BOW)), false).is_ok());
    // Gloves, boots and the bracelet name no class at all, and still fit everyone.
    for (vnum, slot) in [
        (vnum::GLOVES, EquipSlot::Gloves),
        (vnum::BOOTS, EquipSlot::Boots),
        (ids::ItemVnum::new(73), EquipSlot::Bracelet),
    ] {
        assert!(stats(vnum).0.classes.is_empty());
        assert_eq!(
            check(&ADVENTURER, &item(2, vnum, 1), Some(stats(vnum)), false),
            allowed(slot, false)
        );
    }
}

#[test]
fn an_item_bound_to_another_character_is_refused() {
    let mut sword = item(1, vnum::SWORD, 1);
    sword.bound = Some(CharacterId::new(2));
    assert_eq!(
        check(&ADVENTURER, &sword, Some(stats(vnum::SWORD)), false),
        Err(Refusal::CantWear)
    );
    sword.bound = Some(ADVENTURER.character);
    assert!(check(&ADVENTURER, &sword, Some(stats(vnum::SWORD)), false).is_ok());
}

#[test]
fn the_job_level_must_reach_the_item() {
    let crossbow = item(1, vnum::CROSSBOW, 1);
    assert_eq!(
        check(&ADVENTURER, &crossbow, Some(stats(vnum::CROSSBOW)), false),
        Err(Refusal::LowJob)
    );
    let trained = Wearer {
        job_level: 30,
        ..ADVENTURER
    };
    assert!(check(&trained, &crossbow, Some(stats(vnum::CROSSBOW)), false).is_ok());
}

#[test]
fn a_destroyed_specialist_card_is_refused() {
    let swordsman = Wearer {
        class: Class::Swordsman,
        level: 20,
        job_level: 10,
        ..ADVENTURER
    };
    let mut card = item(1, vnum::CARD, 1);
    assert_eq!(
        check(&swordsman, &card, Some(stats(vnum::CARD)), false),
        allowed(EquipSlot::Specialist, false)
    );
    // Rarity −2 is the reference's mark, not ours (D138).
    card.rarity = Rarity::MIN;
    assert!(check(&swordsman, &card, Some(stats(vnum::CARD)), false).is_ok());
    let mut progress = card.specialist();
    progress.destroyed = true;
    card.set_specialist(progress);
    assert_eq!(
        check(&swordsman, &card, Some(stats(vnum::CARD)), false),
        Err(Refusal::CardDestroyed)
    );
}

/// D113 and the reference server's equip handler: no card is put on while transformed (silently), and a fairy must
/// fit the element of the card the wearer is transformed with.
#[test]
fn transformed_no_card_is_worn_and_a_fairy_must_fit_the_cards_element() {
    let swordsman = Wearer {
        class: Class::Swordsman,
        level: 20,
        job_level: 10,
        transformed: Some(Specialist::default()),
        ..ADVENTURER
    };
    let card = item(1, vnum::CARD, 1);
    assert_eq!(
        check(&swordsman, &card, Some(stats(vnum::CARD)), false),
        Err(Refusal::Silent)
    );
    // The synthetic fairy is of fire: a neutral card takes it, a water card does not, a fire card does.
    let fairy = item(2, vnum::FAIRY, 1);
    assert!(check(&swordsman, &fairy, Some(stats(vnum::FAIRY)), false).is_ok());
    let card = |element| Specialist {
        element,
        ..Specialist::default()
    };
    let water = Wearer {
        transformed: Some(card(Element::Water)),
        ..swordsman
    };
    assert_eq!(
        check(&water, &fairy, Some(stats(vnum::FAIRY)), false),
        Err(Refusal::FairyElement)
    );
    let fire = Wearer {
        transformed: Some(card(Element::Fire)),
        ..swordsman
    };
    assert!(check(&fire, &fairy, Some(stats(vnum::FAIRY)), false).is_ok());
}

#[test]
fn timed_costumes_and_weapon_skins_ask_before_they_bind() {
    for (vnum, slot) in [
        (vnum::SUIT, EquipSlot::CostumeSuit),
        (vnum::SKIN, EquipSlot::WeaponSkin),
    ] {
        let costume = item(1, vnum, 1);
        assert_eq!(
            check(&ADVENTURER, &costume, Some(stats(vnum)), false),
            Err(Refusal::AskBind)
        );
        assert_eq!(
            check(&ADVENTURER, &costume, Some(stats(vnum)), true),
            allowed(slot, true)
        );
    }
    // A costume hat that does not expire neither asks nor binds.
    let hat = item(2, vnum::COSTUME_HAT, 1);
    assert_eq!(
        check(&ADVENTURER, &hat, Some(stats(vnum::COSTUME_HAT)), false),
        allowed(EquipSlot::CostumeHat, false)
    );
}

#[test]
fn a_heroic_weapon_of_rarity_1_or_more_asks_before_it_binds() {
    let hero = Wearer {
        hero_level: 10,
        ..ADVENTURER
    };
    let mut heroic = item(1, vnum::HEROIC, 1);
    heroic.rarity = Rarity::new(1).unwrap();
    assert_eq!(
        check(&hero, &heroic, Some(stats(vnum::HEROIC)), false),
        Err(Refusal::AskBind)
    );
    assert_eq!(
        check(&hero, &heroic, Some(stats(vnum::HEROIC)), true),
        allowed(EquipSlot::MainWeapon, true)
    );
}

#[test]
fn timed_jewellery_and_fairies_of_70_or_80_percent_bind_without_asking() {
    let necklace = item(1, vnum::NECKLACE, 1);
    assert_eq!(
        check(&ADVENTURER, &necklace, Some(stats(vnum::NECKLACE)), false),
        allowed(EquipSlot::Necklace, true)
    );
    // The synthetic fairy's highest rate is 70 %.
    let fairy = item(2, vnum::FAIRY, 1);
    assert_eq!(
        check(&ADVENTURER, &fairy, Some(stats(vnum::FAIRY)), false),
        allowed(EquipSlot::Fairy, true)
    );
    // A ring that does not expire does not bind.
    let ring = item(3, vnum::RING, 1);
    let at_10 = Wearer {
        level: 10,
        ..ADVENTURER
    };
    assert_eq!(
        check(&at_10, &ring, Some(stats(vnum::RING)), false),
        allowed(EquipSlot::Ring, false)
    );
}

#[test]
fn a_mini_pet_asks_then_binds() {
    let pet = item(1, vnum::MINI_PET, 1);
    assert_eq!(
        check(&ADVENTURER, &pet, Some(stats(vnum::MINI_PET)), false),
        Err(Refusal::AskBind)
    );
    assert_eq!(
        check(&ADVENTURER, &pet, Some(stats(vnum::MINI_PET)), true),
        allowed(EquipSlot::MiniPet, true)
    );
}

#[test]
fn an_answer_to_the_bind_question_for_a_bound_item_is_ignored() {
    let mut suit = item(1, vnum::SUIT, 1);
    suit.bound = Some(ADVENTURER.character);
    assert_eq!(
        check(&ADVENTURER, &suit, Some(stats(vnum::SUIT)), true),
        Err(Refusal::Silent)
    );
    // Bound already, it is worn without a question.
    assert_eq!(
        check(&ADVENTURER, &suit, Some(stats(vnum::SUIT)), false),
        allowed(EquipSlot::CostumeSuit, false)
    );
}

/// Council P7B U12: a specialist card's line in `inv` and `ivn` carries its perfections (the stone upgrade) and, when
/// destroyed, rarity −2.
///
/// Source: reference server, the inventory add packet (a card's `SpStoneUpgrade`; a destroyed card's rarity −2).
#[test]
fn a_cards_line_carries_its_perfections_and_a_destroyed_cards_rarity() {
    use game_api::items::{ItemInstance, Perfection, SpecialistProgress};
    use packets::items::PocketEntry;
    let mut card = ItemInstance::new(ids::ItemInstanceId::new(1), ids::ItemVnum::new(50), 1);
    card.upgrade = 3;
    card.set_specialist(SpecialistProgress {
        destroyed: true,
        perfection: Perfection {
            count: 7,
            ..Perfection::NONE
        },
        ..SpecialistProgress::NEW
    });
    for listed in [true, false] {
        let entry = system_inventory::listing::entry(ids::Pocket::Specialist, 0, &card, None, listed);
        assert_eq!(
            entry,
            PocketEntry::Card {
                slot: 0,
                item: ids::ItemVnum::new(50),
                rarity: -2,
                upgrade: 3,
                extra: 7,
            }
        );
    }
}

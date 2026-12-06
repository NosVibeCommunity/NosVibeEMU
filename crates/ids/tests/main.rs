//! The game codes of `ids` are wire and storage formats: these tests pin them.

use ids::{Class, EquipSlot, Gender, HairColor, HairStyle, ItemKind, PartnerPart, Pocket, Rarity, UnknownCode};

/// Source: reference server, class enum (the client's numbers).
#[test]
fn class_codes_are_the_games() {
    let expected = [
        (Class::Adventurer, 0),
        (Class::Swordsman, 1),
        (Class::Archer, 2),
        (Class::Mage, 3),
        (Class::MartialArtist, 4),
    ];
    for (class, code) in expected {
        assert_eq!(class.code(), code);
        assert_eq!(Class::try_from(code), Ok(class));
    }
    assert_eq!(Class::try_from(5), Err(UnknownCode(5)));
    assert_eq!(Class::from_code(u8::MAX), None);
}

/// Source: reference server, gender enum; `2` (unisex) is for items only.
#[test]
fn gender_codes_are_the_games() {
    assert_eq!(u8::from(Gender::Male), 0);
    assert_eq!(u8::from(Gender::Female), 1);
    assert_eq!(Gender::try_from(1), Ok(Gender::Female));
    assert_eq!(Gender::try_from(2), Err(UnknownCode(2)));
}

/// Hair codes keep any number: items reach codes the creation screen does not offer.
#[test]
fn hair_keeps_every_code() {
    assert_eq!(HairStyle::B.code(), 1);
    assert_eq!(HairStyle::JELLY_ROLLS.code(), 15);
    assert_eq!(u8::from(HairStyle::from(200)), 200);
    assert_eq!(HairColor::new(9).code(), 9);
    assert_eq!(HairColor::from(255), HairColor::new(255));
}

/// Source: reference server, portal type enum (the codes `gp` carries).
#[test]
fn portal_type_codes_are_the_clients() {
    use ids::PortalType;
    assert_eq!(PortalType::MAP.code(), -1);
    assert_eq!(PortalType::TIME_SPACE_NORMAL.code(), 0);
    assert_eq!(PortalType::EFFECT.code(), 9);
    assert_eq!(PortalType::TIME_SPACE.code(), 12);
    assert_eq!(PortalType::SHOP_TELEPORT.code(), 20);
    assert_eq!(i8::from(PortalType::from(-100)), -100);
}

/// Source: reference server, inventory type enum (its database-only `200` is not a pocket).
#[test]
fn pocket_codes_are_the_games() {
    let expected = [
        (Pocket::Equipment, 0, "equipment"),
        (Pocket::Main, 1, "main"),
        (Pocket::Etc, 2, "etc"),
        (Pocket::Miniland, 3, "miniland"),
        (Pocket::Specialist, 6, "specialist"),
        (Pocket::Costume, 7, "costume"),
    ];
    for (pocket, code, name) in expected {
        assert_eq!(Pocket::try_from(code), Ok(pocket));
        assert_eq!(Pocket::from_name(name), Some(pocket));
        assert_eq!(pocket.name(), name);
    }
    assert_eq!(Pocket::ALL.len(), expected.len());
    assert_eq!(Pocket::try_from(4), Err(UnknownCode(4)));
    assert_eq!(Pocket::from_code(200), None);
}

/// Source: reference server, equipment type enum: the 18 slots, main weapon 0 to mini pet 17.
#[test]
fn equip_slot_codes_are_the_games() {
    assert_eq!(EquipSlot::ALL.len(), EquipSlot::COUNT);
    for (code, slot) in (0u8..).zip(EquipSlot::ALL) {
        assert_eq!(slot.code(), code);
        assert_eq!(EquipSlot::from_name(slot.name()), Some(*slot));
    }
    assert_eq!(EquipSlot::SecondaryWeapon.code(), 5);
    assert_eq!(EquipSlot::Fairy.code(), 10);
    assert_eq!(EquipSlot::Specialist.code(), 12);
    assert_eq!(EquipSlot::MiniPet.code(), 17);
    assert_eq!(EquipSlot::from_code(18), None);
}

/// Source: reference server, item type enum (the pocket number, then the file's item type).
#[test]
fn item_kind_codes_are_the_games() {
    let expected = [
        (ItemKind::Weapon, 0),
        (ItemKind::Specialist, 4),
        (ItemKind::Shell, 6),
        (ItemKind::Main, 10),
        (ItemKind::Special, 14),
        (ItemKind::Potion, 15),
        (ItemKind::Sell, 20),
        (ItemKind::Ammo, 27),
        (ItemKind::MinilandTheme, 34),
    ];
    for (kind, code) in expected {
        assert_eq!(ItemKind::try_from(code), Ok(kind));
    }
    for code in [7, 8, 9, 19, 29, 35] {
        assert_eq!(ItemKind::from_code(code), None);
    }
    for kind in ItemKind::ALL {
        assert_eq!(ItemKind::from_name(kind.name()), Some(*kind));
    }
}

/// The wearable kinds and their slots, as the reference server's item data pairs them: every slot belongs to exactly
/// one wearable kind.
#[test]
fn every_slot_belongs_to_one_wearable_kind() {
    for slot in EquipSlot::ALL {
        let kinds: Vec<ItemKind> = ItemKind::ALL
            .iter()
            .copied()
            .filter(|kind| kind.slots().contains(slot))
            .collect();
        assert_eq!(kinds.len(), 1, "{slot:?}");
        assert!(kinds[0].is_wearable());
    }
    assert!(ItemKind::Box.slots().is_empty() && !ItemKind::Box.is_wearable());
}

/// Rarity runs from −2 to 8 (reference server: item instance rarity).
#[test]
fn rarity_is_minus_two_to_eight() {
    assert_eq!(Rarity::new(-2), Some(Rarity::MIN));
    assert_eq!(Rarity::new(8), Some(Rarity::MAX));
    assert_eq!(Rarity::new(-3), None);
    assert_eq!(Rarity::try_from(9), Err(9));
    assert_eq!(i8::from(Rarity::NORMAL), 0);
}

/// Text tables name the content's text files (`texts/<lang>/<table>.txt`, `docs/plan/phase-4.md` D59): each name
/// reads back as its table and no two tables share one.
#[test]
fn text_table_names_read_back() {
    for table in ids::TextTable::ALL {
        assert_eq!(ids::TextTable::from_name(table.name()), Some(table));
    }
    assert_eq!(ids::TextTable::from_name("Item"), None);
    let key = ids::TextKey::new(ids::TextTable::Item, 3);
    assert_eq!(key.to_string(), "item:zts3e");
}

/// The partner places are stored as their codes (`items.place`, migration 0005); each has the equipment slot the
/// client names it by, and a secondary weapon is worn as the weapon (reference server, partner equipment).
#[test]
fn partner_parts_map_to_equipment_slots() {
    for (index, &part) in PartnerPart::ALL.iter().enumerate() {
        assert_eq!(usize::from(part.code()), index);
        assert_eq!(PartnerPart::of_slot(part.slot()), Some(part));
    }
    assert_eq!(PartnerPart::ALL.len(), PartnerPart::COUNT);
    assert_eq!(
        PartnerPart::of_slot(EquipSlot::SecondaryWeapon),
        Some(PartnerPart::Weapon)
    );
    assert_eq!(PartnerPart::of_slot(EquipSlot::Hat), None);
    assert_eq!(PartnerPart::of_slot(EquipSlot::Fairy), None);
}

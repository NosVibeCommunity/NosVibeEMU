//! A contribution's text (`docs/spec/stats/sheet.md` §6; catalogue §5): the client's template by the sign of the
//! stored value, its `%s` filled in order, `%%` as `%`; names for cards; shell and cellon option texts; our own text
//! where the client has none. On the synthetic texts (`synthetic-content/texts/`).

use crate::stats::support::{TestGear, Worn, items, sheet, sheet_on, synthetic, with};
use content::Lang;
use effects::StatId;
use ids::{Class, EquipSlot};
use rules::stats::{Explained, StatSheet, Target, explain};

fn text_of(sheet: &StatSheet, target: Target, lang: Lang, content: &content::Content) -> Explained {
    let contribution = sheet
        .contributions()
        .iter()
        .rev()
        .find(|c| c.target == target)
        .unwrap_or_else(|| panic!("no contribution to {target:?}"));
    explain(contribution, content, lang)
}

#[test]
fn a_bcard_uses_its_template_in_the_asked_language() {
    let sheet = sheet(Class::Mage, 1, &TestGear::wearing([Worn::new(EquipSlot::Ring, 30)]));
    let target = Target::Stat(StatId::AttackFlatAll);
    let uk = text_of(&sheet, target, Lang::Uk, synthetic());
    assert_eq!((uk.text.as_str(), uk.ours), ("All attacks are increased by 5.", false));
    assert_eq!(
        text_of(&sheet, target, Lang::De, synthetic()).text,
        "Alle Angriffe werden um 5 erhöht."
    );
}

/// Catalogue §0: a negative stored value selects the sub-type's negative text, filled with the magnitude.
#[test]
fn a_negative_value_takes_the_negative_text() {
    let content = with(&[(
        "items/02.toml",
        &items(&[(2000, "ring", r#"{ bcard = "3.1", first = -3 }"#)]),
    )]);
    let sheet = sheet_on(
        &content,
        Class::Mage,
        1,
        &TestGear::wearing([Worn::new(EquipSlot::Ring, 2000)]),
    );
    let text = text_of(&sheet, Target::Stat(StatId::AttackFlatAll), Lang::Uk, &content);
    assert_eq!(text.text, "All attacks are decreased by 3.");
}

/// Plan D64: a level-scaled value is written resolved, with "(N × level)" after it.
#[test]
fn a_level_scaled_value_is_written_resolved() {
    let content = with(&[(
        "items/02.toml",
        &items(&[(2000, "ring", r#"{ bcard = "3.1", first = 2, scale = "level" }"#)]),
    )]);
    let sheet = sheet_on(
        &content,
        Class::Mage,
        40,
        &TestGear::wearing([Worn::new(EquipSlot::Ring, 2000)]),
    );
    let text = text_of(&sheet, Target::Stat(StatId::AttackFlatAll), Lang::Uk, &content);
    assert_eq!(text.text, "All attacks are increased by 80 (2 × level).");
}

/// Catalogue §5, value format 4: a chance and a card's name ("[%s]"), `%%` written as `%`.
#[test]
fn a_card_proc_names_its_card() {
    let sheet = sheet(
        Class::Swordsman,
        1,
        &TestGear::wearing([Worn::new(EquipSlot::MainWeapon, 1)]),
    );
    let uk = text_of(&sheet, Target::Proc, Lang::Uk, synthetic());
    assert_eq!(uk.text, "With a 4% chance, causes [Sore Arm].");
    let de = text_of(&sheet, Target::Proc, Lang::De, synthetic());
    assert_eq!(de.text, "Mit 4% Chance wird [Lahmer Arm] verursacht.");
}

/// Shells and cellons are not BCards (catalogue §5): their option's text from the client's constant strings.
#[test]
fn a_shell_line_uses_its_options_text() {
    let gear = TestGear::wearing([Worn::new(EquipSlot::MainWeapon, 1).shell(1, 15).shell(9, 10)]);
    let sheet = sheet(Class::Swordsman, 1, &gear);
    let enhanced = text_of(&sheet, Target::Stat(StatId::AttackFlatWeapon), Lang::Uk, synthetic());
    assert_eq!(enhanced.text, "Enhanced damage: 15");
    let plant = text_of(&sheet, Target::Bucket(effects::Bucket::BaseSPct), Lang::Uk, synthetic());
    assert_eq!(plant.text, "Damage to plants increased by 10%");
}

/// Plan D64: values without a client text (the base, an item's own numbers) and BCards without a template get our
/// own text, marked.
#[test]
fn values_without_a_client_text_get_ours() {
    let sheet = sheet(
        Class::Swordsman,
        1,
        &TestGear::wearing([Worn::new(EquipSlot::Armor, 12)]),
    );
    let base = text_of(&sheet, Target::Stat(StatId::AttackFlatMelee), Lang::Uk, synthetic());
    assert_eq!((base.text.as_str(), base.ours), ("attack.flat.melee +10", true));
    let content = with(&[(
        "items/02.toml",
        &items(&[(2000, "ring", r#"{ bcard = "9.1", first = 4 }"#)]),
    )]);
    let sheet = sheet_on(
        &content,
        Class::Mage,
        1,
        &TestGear::wearing([Worn::new(EquipSlot::Ring, 2000)]),
    );
    let untemplated = text_of(&sheet, Target::Stat(StatId::DefenceFlatAll), Lang::Uk, &content);
    assert_eq!(
        (untemplated.text.as_str(), untemplated.ours),
        ("defence.flat.all +4", true)
    );
}

/// The upgrade table (damage research §4.1 step 2; the official Act 10 patch notes for +11 to +13).
#[test]
fn the_upgrade_lead_goes_to_plus_13() {
    use rules::stats::upgrade_bonus_pct;
    let table: Vec<u16> = (0..=13).map(upgrade_bonus_pct).collect();
    assert_eq!(table, [0, 10, 15, 22, 32, 43, 54, 65, 90, 120, 200, 225, 245, 300]);
    assert_eq!((upgrade_bonus_pct(-4), upgrade_bonus_pct(20)), (0, 300));
}

//! `importer game-data` on a client built here (`docs/spec/content/import.md`): rows to named fields, the BCard
//! slots, what is kept in `unknown`, the texts in UTF-8, and the result a content folder the server loads.

use crate::support::{Scratch, changed, snapshot, text_archive};
use content::effects::Scale;
use content::{CardDoc, FamilyUpgradeItem, FamilyUpgradeKind, ItemDoc, MonsterDoc, Name, SkillDoc};
use ids::{CardId, ItemVnum, MonsterVnum, SkillVnum, TextKey, TextTable};
use importer::cli::run;
use importer::gamedata::slots::{Slot, Stored, convert, stored};
use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;

fn synthetic() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../synthetic-content"))
}

/// A row of the client's data: a tab, the key, the values.
fn row(key: &str, values: &[i64]) -> String {
    let mut text = format!("\t{key}");
    for value in values {
        text.push('\t');
        text.push_str(&value.to_string());
    }
    text.push('\n');
    text
}

fn padded(values: &[i64], len: usize) -> Vec<i64> {
    let mut values = values.to_vec();
    values.resize(len, 0);
    values
}

/// An `Item.dat` block.
#[expect(clippy::too_many_arguments, reason = "one argument per row of the block")]
fn item(
    id: i64,
    name: u32,
    index: &[i64],
    kind: &[i64],
    flag: &[i64],
    data: &[i64],
    buff: &[i64],
    desc: Option<u32>,
) -> String {
    let mut text = row("VNUM", &[id, 55]);
    text.push_str(&format!("\tNAME\tzts{name}e\n"));
    text.push_str(&row("INDEX", index));
    text.push_str(&row("TYPE", kind));
    text.push_str(&row("FLAG", &padded(flag, 25)));
    text.push_str(&row("DATA", &padded(data, 20)));
    text.push_str(&row("BUFF", &padded(buff, 25)));
    match desc {
        Some(key) => text.push_str(&format!("\tLINEDESC\t1\nzts{key}e\n")),
        None => text.push_str("\tLINEDESC\t0\n\n"),
    }
    text.push_str("\tEND\n#========================================================\n");
    text
}

fn item_dat() -> String {
    let mut text = String::new();
    // A sword: level 1, damage 14–23, hit 17, crit 3 % / 60 %, upgrade 0; one slot: 3.1 (all attacks) 20 × level
    // (stored 81), cast 1; then an empty slot marked -1, then nothing.
    text.push_str(&item(
        1,
        1,
        &[0, 0, 0, 0, 1, 0],
        &[0, 2],
        &[],
        &[1, 14, 23, 17, 3, 60],
        &[3, 81, 0, 0, 1, -1],
        Some(2),
    ));
    // A potion in tab 9 (the main pocket, kept: no source says what tells 9 from 1), morph -1, an unknown DATA value.
    text.push_str(&item(
        2,
        3,
        &[9, 5, 0, 0, 2, -1],
        &[0, 0],
        &[0, 0, 0, 1],
        &[150, 0, 100, 0, 0, 0, 0, 7],
        &[],
        None,
    ));
    // A fairy (equipment, jewellery, slot 10): fire 50 %; flag 24 (no field) set; an empty slot holding a value.
    text.push_str(&item(
        3,
        4,
        &[0, 3, 0, 10, 3, 0],
        &[0, 0],
        &[
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1,
        ],
        &[1, 50],
        &[-1, 80],
        None,
    ));
    // A speed booster box (equipment pocket, kind 5, sub-type 7): effect 10 of value 2, 3 hours.
    text.push_str(&item(4, 5, &[0, 5, 7, 0, 4, -1], &[0, 0], &[], &[10, 2, 3], &[], None));
    text.push_str("~\n");
    text
}

fn card_dat() -> String {
    let mut text = String::from(
        "#========================================================\n\tEND\n#===\n\tKIT\t0\t0\tzts1e\n#===\n",
    );
    text.push_str(&row("VNUM", &[1]));
    text.push_str("\tNAME\tzts1e\n");
    text.push_str(&row("GROUP", &[-1, 1]));
    text.push_str(&row("STYLE", &[2, 2, 1, 0, 0]));
    text.push_str(&row("EFFECT", &[-1, 7000]));
    text.push_str(&row("TIME", &[600, 0]));
    // 1ST: 3.2 x2 (stored -3: -1 × level), interval 5; then two empty slots marked -1, the second with a chance of 7
    // (a value without an effect: the row is kept).
    text.push_str(&row("1ST", &[3, 1, 0, 5, -3, 0, -1, 0, 0, 0, 0, 0, -1, 0, 7, 0, 0, 0]));
    text.push_str(&row("2ST", &padded(&[], 12)));
    text.push_str(&row("LAST", &[0, 0]));
    text.push_str("\tDESC\tzts2e\n\tEND\n#====\n~\n");
    text
}

fn skill_dat() -> String {
    let mut text = row("VNUM", &[1]);
    text.push_str("\tNAME\tzts1e\n");
    // A player skill (type 1), cast 0, class 0, ranged, secondary weapon, fire.
    text.push_str(&row("TYPE", &[1, 0, 0, 1, 1, 1]));
    // cp cost 1, price 500, special cost 999, then cell 30 at (1, 2) flag 3.
    text.push_str(&row("COST", &padded(&[1, 500, 999, 1, 2, 3], 33)));
    text.push_str(&row("LEVEL", &[5, 0, 0, 0, 0]));
    // Icon 100, no cast effect or animation, hit effect 5 and animation 6; the seventh value has no field.
    text.push_str(&row("EFFECT", &[100, -1, -1, 5, 6, 0, 1, 0, 0]));
    text.push_str(&row("TARGET", &[0, 1, 9, 3, 0]));
    // cast time 4, cooldown 30, mp 12.
    text.push_str(&row("DATA", &padded(&[0, 0, 0, 0, 4, 30, 0, 0, 12], 15)));
    text.push_str(&row("BASIC", &[0, 1, 0, 40, 0, 1]));
    for slot in 1..5 {
        text.push_str(&row("BASIC", &[slot, 0, 0, 0, 0, 0]));
    }
    text.push_str(&row("FCOMBO", &padded(&[1, 1, 2, 3], 16)));
    // Cell 0 at (-1, 0) flag 1; width and height 0; the last value 0.
    text.push_str(&row("CELL", &padded(&[0, 0, -1, 0, 1], 93)));
    text.push_str("\tZ_DESC\t2\nzts2e\nzts3e\n\n#=========================================================\n~\n");
    text
}

fn monster_dat() -> String {
    let mut text = String::from("#========================================================\n");
    text.push_str(&row("VNUM", &[1]));
    text.push_str("\tNAME\tzts1e\n");
    text.push_str(&row("LEVEL", &[3]));
    text.push_str(&row("RACE", &[1, 2, 0]));
    text.push_str(&row("ATTRIB", &[2, 100, -20, 0, 0, 10000]));
    text.push_str(&row("HP/MP", &[-5, 0]));
    text.push_str(&row("EXP", &[-100, 0]));
    text.push_str(&row("PREATT", &[1, 0, 5, 12, 300]));
    text.push_str(&row("SETTING", &[2001, 0, 0, 10, 1, 0]));
    text.push_str(&row("ETC", &padded(&[], 8)));
    text.push_str(&row("PETINFO", &[3, 0, 0, 0, 0]));
    text.push_str(&row("EFF", &[0, 0, 0]));
    text.push_str(&row("ZSKILL", &[0, 1, 0, 0, 30, 0, 0]));
    text.push_str(&row("WINFO", &[0, 1, 2]));
    // Added damage 4 to the least, 0 to the most: not a range.
    text.push_str(&row("WEAPON", &[3, 0, 4, 0, 10, 2, -70]));
    text.push_str(&row("AINFO", &[0, 1]));
    text.push_str(&row("ARMOR", &[3, -5, 0, 0, 2]));
    text.push_str(&row("SKILL", &padded(&[1, 20, 0], 15)));
    text.push_str(&row("PARTNER", &padded(&[], 20)));
    // Slot 2 (when attacked): 3.1 20.
    text.push_str(&row("BASIC", &padded(&[0, 0, 0, 0, 0, 3, 80, 0, 0, 0], 50)));
    text.push_str(&row("CARD", &padded(&[], 20)));
    text.push_str(&row("MODE", &padded(&[], 32)));
    // Two drops of item 1, and a slot of no item that holds a chance (the content cannot take it).
    text.push_str(&row("ITEM", &padded(&[1, 500, 1, 1, 100_000, 3, -1, 300, 1], 60)));
    text.push_str("#========================================================\n~\n");
    text
}

fn bcard_dat() -> String {
    let mut text = String::new();
    for kind in [3_u8, 25] {
        text.push_str("#=============================================================\n");
        text.push_str(&format!(
            "\tVNUM\t{kind}\n\tICON\t-1\n\tNAME\tzts1e\n\tDESC\t1\t1\t1\t1\t1\n"
        ));
        text.push_str("\tLIST1-1\tzts2e\n\tLIST1-2\tzts3e\n\tLIST2-1\tzts2e\n\tEND\n");
    }
    text.push_str("#=============================================================\n\n~\n");
    text
}

/// The language archive and constant strings of a language, each text written in the language's code page.
fn language(code: &str, word: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let table = |prefix: &[u8], keys: u32| {
        let mut rows = Vec::new();
        for key in 1..=keys {
            rows.extend_from_slice(format!("zts{key}e\t").as_bytes());
            rows.extend_from_slice(prefix);
            rows.extend_from_slice(format!(" {key} %s").as_bytes());
            rows.push(b'\n');
        }
        // A row the client skips (no tab).
        rows.extend_from_slice(b"not a row\n");
        rows
    };
    let names = ["Item", "Card", "Skill", "monster", "BCard"];
    let records: Vec<(String, Vec<u8>)> = names
        .iter()
        .map(|name| (format!("_code_{code}_{name}.txt"), table(word, 4)))
        .collect();
    let records: Vec<(&str, &[u8])> = records
        .iter()
        .map(|(name, rows)| (name.as_str(), rows.as_slice()))
        .collect();
    let mut constants = Vec::new();
    for key in 0..=5 {
        constants.extend_from_slice(format!("{key}\x0B").as_bytes());
        constants.extend_from_slice(word);
        constants.push(b'\n');
    }
    (text_archive(&records), text_archive(&[("conststring.dat", &constants)]))
}

/// A client folder: the data archive, and the uk (Windows-1252), fr (1252) and cz (1250) texts.
/// `npctalk.dat` (`docs/spec/content/import.md` §16): three dialogs, invented, of the client's shape: a page turn,
/// runs (one twice, one with the authors' comment), a shopping tab, an action the server never gets, and a run whose
/// argument is not a number.
fn npctalk_dat() -> String {
    [
        "# NosTale NPC Talk List Files",
        "% 1",
        "t zts1e",
        "s 0",
        "c <list>",
        "c <end>",
        "b zts10e  . n_talk 1 0",
        "b zts11e  . shopping 3 0",
        "b zts12e  . n_run 14 0",
        "b zts13e  . n_run 14 0",
        "b zts14e  . n_run 13 0&@(a comment)",
        "% 2",
        "t zts2e",
        "b zts20e  . n_talk 100 0",
        "% 7",
        "b zts70e  . n_run 12 9",
        "b zts71e  . n_run x 0",
        "b zts72e  . guri 4",
        // A line the client's authors commented out: skipped, its text stays in dialog 7.
        "% c",
        "c zts73e",
        "",
    ]
    .join("\n")
}

/// `shoptype.dat`: two signs, invented, of the client's shape: the authors' comments, a service twice, a trailing
/// space, the end mark.
fn shoptype_dat() -> String {
    [
        "#data format",
        "# index service...(up to 6)",
        "#4 upgrade",
        "",
        "#a smith",
        "3 1 2 4 4 ",
        "",
        "#an alchemist",
        "7 11 12 20 45",
        "~",
        "",
    ]
    .join("\n")
}

fn client(scratch: &Scratch) {
    let (item, card, skill, monster, bcard) = (item_dat(), card_dat(), skill_dat(), monster_dat(), bcard_dat());
    scratch.write(
        "client/NSgtdData.NOS",
        text_archive(&[
            ("Item.dat", item.as_bytes()),
            ("Card.dat", card.as_bytes()),
            ("Skill.dat", skill.as_bytes()),
            ("monster.dat", monster.as_bytes()),
            ("BCard.dat", bcard.as_bytes()),
            ("npctalk.dat", npctalk_dat().as_bytes()),
            ("shoptype.dat", shoptype_dat().as_bytes()),
        ]),
    );
    // uk "Caf\xE9" (é in 1252), fr the same, cz "\x9Aaty" (š in 1250).
    for (code, word) in [("UK", b"Caf\xE9".as_slice()), ("FR", b"Caf\xE9"), ("CZ", b"\x9Aaty")] {
        let (lang, cli) = language(&code.to_ascii_lowercase(), word);
        scratch.write(&format!("client/NSlangData_{code}.NOS"), lang);
        scratch.write(&format!("client/NScliData_{code}.NOS"), cli);
    }
}

/// The client, and a content folder the client can be imported into: the synthetic content without what names its
/// items, skills, cards and monsters (the tattoo designs, the carved runes, whose powers name cards, the starting
/// items, the placements, the map drops, the progression's revive item, the specialist and companion tables, the
/// economy data of format 5: shops, recipes, the upgrade rules and the cost tables of the shell and cellon files, the
/// full potions, and the social, family and bazaar rules of format 6).
fn prepared(scratch: &Scratch) {
    client(scratch);
    scratch.copy(synthetic(), "content");
    std::fs::remove_file(scratch.path("content/upgrades/tattoos.toml")).unwrap();
    std::fs::remove_file(scratch.path("content/upgrades/runes.toml")).unwrap();
    std::fs::remove_dir_all(scratch.path("content/spawns")).unwrap();
    std::fs::remove_file(scratch.path("content/drops/maps.toml")).unwrap();
    std::fs::remove_file(scratch.path("content/progression.toml")).unwrap();
    std::fs::remove_file(scratch.path("content/specialists.toml")).unwrap();
    std::fs::remove_file(scratch.path("content/companions.toml")).unwrap();
    std::fs::remove_dir_all(scratch.path("content/shops")).unwrap();
    std::fs::remove_file(scratch.path("content/recipes.toml")).unwrap();
    std::fs::remove_file(scratch.path("content/upgrades/equipment.toml")).unwrap();
    for file in ["social.toml", "families.toml", "bazaar.toml"] {
        std::fs::remove_file(scratch.path(&format!("content/{file}"))).unwrap();
    }
    for (path, from) in [
        ("content/upgrades/shells.toml", "\n# Format 5:"),
        ("content/upgrades/cellons.toml", "\n# Format 5: the cellon item"),
    ] {
        let text = std::fs::read_to_string(scratch.path(path)).unwrap();
        let kept = text[..text.find(from).unwrap()].replace("eraser = 1228\n", "");
        scratch.write(path, kept);
    }
    let world = std::fs::read_to_string(scratch.path("content/world.toml")).unwrap();
    let (start, rest) = world.split_once("[[start.items]]").unwrap();
    let safe = rest.find("[safe]").unwrap();
    let rest = &rest[safe..];
    // The full potions name items too.
    let rest = rest
        .find("\n# The potions that fill a pool")
        .map_or(rest, |at| &rest[..at]);
    scratch.write("content/world.toml", format!("{start}{rest}\n"));
}

/// [`prepared`], then the client imported into the content folder.
fn imported(scratch: &Scratch) -> content::Content {
    prepared(scratch);
    let args: Vec<OsString> = [
        "game-data".into(),
        scratch.path("client").into(),
        scratch.path("content").into(),
    ]
    .into();
    assert_eq!(run(&args), ExitCode::SUCCESS);
    content::load(&scratch.path("content")).unwrap_or_else(|refused| panic!("{refused}"))
}

fn docs<T: serde_like::Doc>(scratch: &Scratch, path: &str) -> Vec<T> {
    T::read(&std::fs::read_to_string(scratch.path(path)).unwrap())
}

/// Reading the written documents back with the content's own types.
mod serde_like {
    pub trait Doc: Sized {
        fn read(text: &str) -> Vec<Self>;
    }
    macro_rules! doc {
        ($ty:ty, $array:literal) => {
            impl Doc for $ty {
                fn read(text: &str) -> Vec<Self> {
                    let table: toml::Table = toml::from_str(text).unwrap();
                    table[$array]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|value| value.clone().try_into().unwrap())
                        .collect()
                }
            }
        };
    }
    doc!(content::ItemDoc, "item");
    doc!(content::CardDoc, "card");
    doc!(content::SkillDoc, "skill");
    doc!(content::MonsterDoc, "monster");
}

#[test]
fn the_imported_client_is_content_the_server_loads() {
    let scratch = Scratch::new("game-data");
    let content = imported(&scratch);
    assert_eq!(
        (
            content.items().len(),
            content.cards().len(),
            content.skills().len(),
            content.monsters().len()
        ),
        (4, 1, 1, 1)
    );
    assert!(content.item(ItemVnum::new(1)).is_some() && content.card(CardId::new(1)).is_some());
    assert!(content.skill(SkillVnum::new(1)).is_some() && content.monster(MonsterVnum::new(1)).is_some());
    // Every slot decodes; the item's 3.1 is level-scaled.
    let sword = content.item(ItemVnum::new(1)).unwrap();
    assert_eq!(sword.stats().effects[0].raw.first_scale, Scale::Level);
    assert_eq!(content.texts().templates().all().len(), 4);
}

#[test]
fn item_rows_become_named_fields_and_what_no_field_holds_is_kept() {
    let scratch = Scratch::new("game-data-items");
    imported(&scratch);
    let items: Vec<ItemDoc> = docs(&scratch, "content/items/00.toml");
    let sword = &items[0];
    assert_eq!((sword.id, sword.name, sword.description), (1, 1, Some(2)));
    assert_eq!((sword.price, sword.icon, sword.level), (55, 1, 1));
    assert_eq!(sword.damage, Some([14, 23]));
    assert_eq!(sword.hit_rate, Some(17));
    assert_eq!((sword.crit.unwrap().chance, sword.crit.unwrap().damage), (3, 60));
    assert_eq!(sword.classes, [Name(ids::Class::Swordsman)]);
    assert_eq!(sword.slot, Some(Name(ids::EquipSlot::MainWeapon)));
    assert_eq!(sword.effects.len(), 1);
    assert_eq!(
        (
            sword.effects[0].bcard.as_str(),
            sword.effects[0].first,
            sword.effects[0].cast
        ),
        ("3.1", 20, 1)
    );
    assert_eq!(sword.effects[0].scale, Some(Name(Scale::Level)));
    // A -1 empty slot is an empty slot: nothing kept.
    assert!(sword.unknown.is_empty(), "{:?}", sword.unknown);
    let potion = &items[1];
    assert_eq!(
        (potion.pocket, potion.kind),
        (Name(ids::Pocket::Main), Name(ids::ItemKind::Potion))
    );
    assert_eq!(potion.heal.map(|heal| (heal.hp, heal.mp)), Some((150, 100)));
    assert_eq!(potion.morph, -1);
    assert_eq!(potion.flags, [content::ItemFlag::CannotSell]);
    // Tab 9 and the eighth DATA value are kept: the whole rows, as stored.
    assert_eq!(potion.unknown["index"], [9, 5, 0, 0, 2, -1]);
    assert_eq!(potion.unknown["data"], padded(&[150, 0, 100, 0, 0, 0, 0, 7], 20));
    assert_eq!(potion.unknown.len(), 2);
    let fairy = &items[2];
    let element = fairy.element.unwrap();
    assert_eq!(
        (element.element, element.rate, element.max_rate),
        (content::Element::Fire, 50, 50)
    );
    assert!(fairy.effects.is_empty());
    assert_eq!(fairy.unknown["flag"][24], 1);
    assert_eq!(fairy.unknown["buff"], padded(&[-1, 80], 25));
    // A speed booster's third value is its level and its hours (reference server: its box reading).
    let booster = &items[3];
    assert_eq!(
        (
            booster.usage.map(|usage| (usage.effect, usage.value)),
            booster.level,
            booster.duration
        ),
        (Some((10, 2)), 3, Some(3 * 3600))
    );
    assert!(booster.unknown.is_empty(), "{:?}", booster.unknown);
}

#[test]
fn card_skill_and_monster_rows_become_named_fields() {
    let scratch = Scratch::new("game-data-others");
    imported(&scratch);
    let card: CardDoc = docs::<CardDoc>(&scratch, "content/cards/00.toml").remove(0);
    assert_eq!((card.group, card.level, card.duration, card.icon), (-1, 1, 600, 7000));
    assert_eq!(
        (card.category, card.disposition),
        (content::Category::Poison, content::Disposition::Bad)
    );
    assert_eq!(card.element, Some(content::Element::Fire));
    assert_eq!(card.effects.len(), 1);
    let slot = &card.effects[0];
    assert_eq!((slot.bcard.as_str(), slot.first, slot.interval), ("3.2", -1, 5));
    assert_eq!(slot.scale, Some(Name(Scale::Level)));
    // The empty slot's chance is no effect's: its row is kept whole.
    assert_eq!(
        card.unknown.get("1st").map(Vec::as_slice),
        Some([3, 1, 0, 5, -3, 0, -1, 0, 0, 0, 0, 0, -1, 0, 7, 0, 0, 0].as_slice()),
        "{:?}",
        card.unknown
    );

    let skill: SkillDoc = docs::<SkillDoc>(&scratch, "content/skills/00.toml").remove(0);
    assert_eq!(skill.kind, content::SkillKind::Player);
    assert_eq!(
        (skill.attack, skill.element),
        (content::SkillAttack::Ranged, content::Element::Fire)
    );
    assert!(skill.secondary_weapon);
    assert_eq!(
        (skill.cp_cost, skill.price, skill.level, skill.mp_cost),
        (1, 500, 5, 12)
    );
    assert_eq!(
        (skill.range, skill.area, skill.cast_time, skill.cooldown),
        (9, 3, 4, 30)
    );
    assert_eq!(skill.hit, content::SkillHit::EnemiesInArea);
    assert_eq!(skill.description, [2, 3]);
    assert_eq!(skill.combos.len(), 1);
    assert_eq!(
        (skill.combos[0].hit, skill.combos[0].animation, skill.combos[0].effect),
        (1, 2, 3)
    );
    // Cell 0 from CELL, cells 1–29 empty, cell 30 from COST.
    assert_eq!(skill.cells.len(), 31);
    assert_eq!((skill.cells[0].x, skill.cells[0].y, skill.cells[0].flag), (-1, 0, 1));
    assert_eq!((skill.cells[30].x, skill.cells[30].y, skill.cells[30].flag), (1, 2, 3));
    assert_eq!((skill.effects[0].bcard.as_str(), skill.effects[0].first), ("1.1", 10));
    assert_eq!(
        (skill.special_cost, skill.icon, skill.cast_effect, skill.hit_animation),
        (999, 100, -1, 6)
    );
    // EFFECT's seventh value has no field: the row is kept whole.
    assert_eq!(skill.unknown["effect"], [100, -1, -1, 5, 6, 0, 1, 0, 0]);

    let monster: MonsterDoc = docs::<MonsterDoc>(&scratch, "content/monsters/00.toml").remove(0);
    assert_eq!((monster.level, monster.race.race, monster.race.sub), (3, 1, 2));
    assert_eq!((monster.hp, monster.xp, monster.speed), (-5, -100, 12));
    let resistances = monster.resistances.unwrap();
    assert_eq!((resistances.fire, resistances.dark), (-20, 10000));
    assert_eq!(monster.attack.damage, [4, 0]);
    assert_eq!((monster.attack.crit.chance, monster.attack.crit.damage), (2, -70));
    assert_eq!(
        (
            monster.defence.level,
            monster.defence.upgrade,
            monster.defence.added.melee
        ),
        (3, 1, -5)
    );
    assert_eq!(monster.ai["notice_range"], 5);
    assert_eq!(monster.ai["respawn_time"], 300);
    assert_eq!(monster.ai["hp_factor"], 3);
    assert_eq!(monster.skills.len(), 1);
    assert_eq!((monster.basic_effects[0].slot, monster.basic_effects[0].first), (2, 20));
    // The drops (owner, 2026-12-06: the client's lists): every slot the content takes, in `drops/monsters/`, its unit
    // 100,000; the slot of no item with a chance keeps the whole row.
    let drops = std::fs::read_to_string(scratch.path("content/drops/monsters/00.toml")).unwrap();
    assert!(drops.contains("chance_in = 100000\n"), "{drops}");
    let loaded = content::load(&scratch.path("content")).unwrap_or_else(|refused| panic!("{refused}"));
    let list = loaded.drops().get(MonsterVnum::new(monster.id)).unwrap();
    let written: Vec<_> = list
        .drops
        .iter()
        .map(|drop| (drop.item.get(), drop.chance, drop.amount))
        .collect();
    assert_eq!(written, [(1, 500, 1), (1, 100_000, 3)]);
    assert_eq!(
        monster.unknown["item"],
        padded(&[1, 500, 1, 1, 100_000, 3, -1, 300, 1], 60)
    );
}

#[test]
fn texts_are_utf8_from_each_languages_code_page() {
    let scratch = Scratch::new("game-data-texts");
    let content = imported(&scratch);
    let item = TextKey::new(TextTable::Item, 1);
    assert_eq!(content.texts().get(content::Lang::Uk, item), Some("Café 1 %s"));
    assert_eq!(content.texts().get(content::Lang::Fr, item), Some("Café 1 %s"));
    assert_eq!(content.texts().get(content::Lang::Cz, item), Some("šaty 1 %s"));
    let constant = TextKey::new(TextTable::Client, 4);
    assert_eq!(content.texts().get(content::Lang::Cz, constant), Some("šaty"));
    // A language without archives keeps the texts the content had (the synthetic German ones).
    assert_eq!(content.texts().get(content::Lang::De, item), Some("Übungsschwert"));
    let file = std::fs::read_to_string(scratch.path("content/texts/cz/item.txt")).unwrap();
    assert_eq!(file.lines().next(), Some("1\tšaty 1 %s"));
}

#[test]
fn bcard_templates_take_the_text_and_the_negative_text_of_each_sub_type() {
    let scratch = Scratch::new("game-data-templates");
    imported(&scratch);
    let text = std::fs::read_to_string(scratch.path("content/bcards.toml")).unwrap();
    let doc: content::TemplatesDoc = toml::from_str(&text).unwrap();
    let ids: Vec<(&str, u32, u32, u8)> = doc
        .bcard
        .iter()
        .map(|template| (template.id.as_str(), template.text, template.negative, template.format))
        .collect();
    // 3.2 has no negative row: its negative text is its text.
    assert_eq!(
        ids,
        [("3.1", 2, 3, 1), ("3.2", 2, 2, 1), ("25.1", 2, 3, 1), ("25.2", 2, 2, 1)]
    );
}

#[test]
fn a_stored_value_splits_into_its_value_and_scale_and_writes_back() {
    let slot = |first, second| Stored {
        kind: 3,
        sub: 0,
        first,
        second,
        cast: 0,
    };
    for (first, value, scale) in [
        (80, 20, Scale::Flat),
        (81, 20, Scale::Level),
        (82, 20, Scale::LevelDiv),
        (-4, -1, Scale::Flat),
        (-3, -1, Scale::Level),
        (-6, -2, Scale::LevelDiv),
    ] {
        let Slot::Effect { written, exact } = convert(slot(first, 0)) else {
            panic!("{first} is a slot");
        };
        assert!(exact, "{first}");
        assert_eq!(
            (written.first, written.scale.map_or(Scale::Flat, |Name(scale)| scale)),
            (value, scale)
        );
        assert_eq!(stored(&written).first, first);
    }
    // -1 reads as -1 × level (as -3 does) but does not write back as -1: not exact, its row is kept.
    assert!(matches!(convert(slot(-1, 0)), Slot::Effect { exact: false, .. }));
    // A positive remainder of 3 has no scale; a type outside the table cannot be written.
    assert_eq!(convert(slot(83, 0)), Slot::Unwritable);
    assert_eq!(
        convert(Stored {
            kind: 133,
            ..slot(4, 0)
        }),
        Slot::Unwritable
    );
    assert_eq!(convert(Stored { sub: 5, ..slot(4, 0) }), Slot::Unwritable);
    // Empty: type 0 or -1 with nothing else; either with a value is kept.
    assert_eq!(convert(Stored::default()), Slot::Empty);
    assert_eq!(
        convert(Stored {
            sub: 2,
            second: 8,
            ..Stored::default()
        }),
        Slot::Unwritable
    );
    assert_eq!(
        convert(Stored {
            cast: 1,
            ..Stored::default()
        }),
        Slot::Unwritable
    );
    assert_eq!(
        convert(Stored {
            kind: -1,
            ..Stored::default()
        }),
        Slot::Empty
    );
    assert_eq!(
        convert(Stored {
            kind: -1,
            first: 80,
            ..Stored::default()
        }),
        Slot::Unwritable
    );
}

#[test]
fn a_missing_archive_or_a_bad_row_writes_nothing() {
    let scratch = Scratch::new("game-data-bad");
    scratch.copy(synthetic(), "content");
    let args = |client: &str| -> Vec<OsString> {
        vec![
            "game-data".into(),
            scratch.path(client).into(),
            scratch.path("content").into(),
        ]
    };
    std::fs::create_dir_all(scratch.path("empty")).unwrap();
    assert_eq!(run(&args("empty")), ExitCode::FAILURE);
    let bad = item_dat().replace("\tVNUM\t2\t55", "\tVNUM\ttwo\t55");
    scratch.write(
        "client/NSgtdData.NOS",
        text_archive(&[
            ("Item.dat", bad.as_bytes()),
            ("Card.dat", card_dat().as_bytes()),
            ("Skill.dat", skill_dat().as_bytes()),
            ("monster.dat", monster_dat().as_bytes()),
            ("BCard.dat", bcard_dat().as_bytes()),
            ("npctalk.dat", npctalk_dat().as_bytes()),
            ("shoptype.dat", shoptype_dat().as_bytes()),
        ]),
    );
    assert_eq!(run(&args("client")), ExitCode::FAILURE);
    // The synthetic content is untouched.
    assert!(content::load(&scratch.path("content")).is_ok());
    let synthetic_items = content::load(synthetic()).unwrap().items().len();
    assert_eq!(
        content::load(&scratch.path("content")).unwrap().items().len(),
        synthetic_items
    );
}

/// A language's two archives are imported each on its own, and a re-import never deletes texts it does not replace:
/// with French's constant strings missing, its other texts are written and its `client` table stays; German, without
/// either archive, keeps all its texts (council P4A).
#[test]
fn a_missing_language_archive_keeps_its_texts() {
    let scratch = Scratch::new("game-data-one-archive");
    imported(&scratch);
    scratch.write("content/texts/fr/client.txt", "1\tTexte gardé\n");
    std::fs::remove_file(scratch.path("client/NScliData_FR.NOS")).unwrap();
    let german = std::fs::read(scratch.path("content/texts/de/item.txt")).unwrap();
    let args: Vec<OsString> = vec![
        "game-data".into(),
        scratch.path("client").into(),
        scratch.path("content").into(),
    ];
    assert_eq!(run(&args), ExitCode::SUCCESS);
    let content = content::load(&scratch.path("content")).unwrap();
    assert_eq!(
        std::fs::read_to_string(scratch.path("content/texts/fr/client.txt")).unwrap(),
        "1\tTexte gardé\n"
    );
    assert!(
        content
            .texts()
            .get(content::Lang::Fr, TextKey::new(TextTable::Item, 1))
            .is_some()
    );
    assert_eq!(
        std::fs::read(scratch.path("content/texts/de/item.txt")).unwrap(),
        german
    );
}

/// A re-import is assembled and checked beside the content first: one the content refuses (here the tattoo designs
/// name skills the client lacks) replaces nothing, and leaves no staging folder (council P4A).
#[test]
fn a_refused_import_replaces_nothing() {
    let scratch = Scratch::new("game-data-refused");
    client(&scratch);
    scratch.copy(synthetic(), "content");
    let items = std::fs::read(scratch.path("content/items/00.toml")).unwrap();
    let args: Vec<OsString> = vec![
        "game-data".into(),
        scratch.path("client").into(),
        scratch.path("content").into(),
    ];
    assert_eq!(run(&args), ExitCode::FAILURE);
    assert_eq!(std::fs::read(scratch.path("content/items/00.toml")).unwrap(), items);
    assert_eq!(content::load(&scratch.path("content")).unwrap().items().len(), 105);
    assert!(!scratch.path("content/.import-staging").exists());
}

/// Review of PR #11 (B2): a definition record (or `BCard.dat`) without a single `VNUM` block gave no file of its kind,
/// so the re-import removed that whole folder and succeeded. Each such record is refused, and nothing is replaced.
#[test]
fn a_record_without_definitions_replaces_nothing() {
    let scratch = Scratch::new("game-data-empty-record");
    imported(&scratch);
    let before = snapshot(&scratch.path("content"));
    let records = [
        ("Item.dat", item_dat()),
        ("Card.dat", card_dat()),
        ("Skill.dat", skill_dat()),
        ("monster.dat", monster_dat()),
        ("BCard.dat", bcard_dat()),
        ("npctalk.dat", npctalk_dat()),
        ("shoptype.dat", shoptype_dat()),
    ];
    for empty in 0..records.len() {
        let texts: Vec<(&str, &[u8])> = records
            .iter()
            .enumerate()
            .map(|(index, (name, text))| {
                let text: &[u8] = if index == empty {
                    b"#========================================================\n~\n"
                } else {
                    text.as_bytes()
                };
                (*name, text)
            })
            .collect();
        scratch.write("client/NSgtdData.NOS", text_archive(&texts));
        let args: Vec<OsString> = vec![
            "game-data".into(),
            scratch.path("client").into(),
            scratch.path("content").into(),
        ];
        assert_eq!(run(&args), ExitCode::FAILURE, "{} empty", records[empty].0);
        assert_eq!(
            changed(&before, &snapshot(&scratch.path("content"))),
            Vec::<String>::new(),
            "{} empty",
            records[empty].0
        );
    }
}

/// Review of PR #11 (B1): the replacement was published file by file, so a write refused part-way (here a language
/// folder that cannot be written) left the folders before it replaced and the texts overwritten. Every step is undone
/// in reverse: the old definitions and the old texts are all there, and no staging or backup folder is left.
#[cfg(unix)]
#[test]
fn a_write_refused_part_way_puts_everything_back() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch::new("game-data-late-failure");
    prepared(&scratch);
    // A French text the import replaces before it reaches the folder it cannot write (texts/uk, after texts/fr).
    scratch.write("content/texts/fr/item.txt", "1\tAncien\n");
    let before = snapshot(&scratch.path("content"));
    let uk = scratch.path("content/texts/uk");
    std::fs::set_permissions(&uk, std::fs::Permissions::from_mode(0o555)).unwrap();
    // Root writes into any folder: the failure cannot be made then.
    let probe = uk.join("probe");
    let writable = std::fs::write(&probe, "").is_ok();
    let _ = std::fs::remove_file(&probe);
    let args: Vec<OsString> = vec![
        "game-data".into(),
        scratch.path("client").into(),
        scratch.path("content").into(),
    ];
    let code = run(&args);
    std::fs::set_permissions(&uk, std::fs::Permissions::from_mode(0o755)).unwrap();
    if writable {
        eprintln!("skipped: the folder stays writable for this user (root)");
        return;
    }
    assert_eq!(code, ExitCode::FAILURE);
    assert_eq!(
        changed(&before, &snapshot(&scratch.path("content"))),
        Vec::<String>::new()
    );
    let synthetic_items = content::load(synthetic()).unwrap().items().len();
    assert_eq!(
        content::load(&scratch.path("content")).unwrap().items().len(),
        synthetic_items
    );
    // A backup an earlier import could not put back is never overwritten: the next import stops until it is dealt with.
    scratch.write("content/.import-backup/items/00.toml", "kept");
    let before = snapshot(&scratch.path("content"));
    assert_eq!(run(&args), ExitCode::FAILURE);
    assert_eq!(
        changed(&before, &snapshot(&scratch.path("content"))),
        Vec::<String>::new()
    );
}

/// A `BASIC` row's positions past the sixth (what a slot reads) are kept: a non-zero one keeps the rows in
/// `unknown.basic`, each as wide as the widest (council P4A).
#[test]
fn basic_positions_past_the_slot_are_kept() {
    let scratch = Scratch::new("game-data-basic");
    imported(&scratch);
    let skill = skill_dat().replace("\tBASIC\t0\t1\t0\t40\t0\t1\n", "\tBASIC\t0\t1\t0\t40\t0\t1\t0\t9\n");
    scratch.write(
        "client/NSgtdData.NOS",
        text_archive(&[
            ("Item.dat", item_dat().as_bytes()),
            ("Card.dat", card_dat().as_bytes()),
            ("Skill.dat", skill.as_bytes()),
            ("monster.dat", monster_dat().as_bytes()),
            ("BCard.dat", bcard_dat().as_bytes()),
            ("npctalk.dat", npctalk_dat().as_bytes()),
            ("shoptype.dat", shoptype_dat().as_bytes()),
        ]),
    );
    let args: Vec<OsString> = vec![
        "game-data".into(),
        scratch.path("client").into(),
        scratch.path("content").into(),
    ];
    assert_eq!(run(&args), ExitCode::SUCCESS);
    let skill: SkillDoc = docs::<SkillDoc>(&scratch, "content/skills/00.toml").remove(0);
    assert_eq!(skill.effects.len(), 1);
    let mut rows = vec![0, 1, 0, 40, 0, 1, 0, 9];
    for slot in 1..5 {
        rows.extend([slot, 0, 0, 0, 0, 0, 0, 0]);
    }
    assert_eq!(skill.unknown.get("basic"), Some(&rows));
}

/// What has no field keeps its row (council P4A): `FLAG` 19 and 20 other than 0 or 1, and a special item's morph from
/// `DATA` (effect 305) that replaces another morph in `INDEX`.
#[test]
fn flag_values_and_a_replaced_morph_are_kept() {
    let scratch = Scratch::new("game-data-flags");
    imported(&scratch);
    let mut flags = vec![0; 21];
    flags[19] = 2;
    let special = item(5, 6, &[1, 4, 0, 0, 6, 7], &[0, 0], &flags, &[305, 0, 9, 0], &[], None);
    let items = item_dat().replace("~\n", &format!("{special}~\n"));
    scratch.write(
        "client/NSgtdData.NOS",
        text_archive(&[
            ("Item.dat", items.as_bytes()),
            ("Card.dat", card_dat().as_bytes()),
            ("Skill.dat", skill_dat().as_bytes()),
            ("monster.dat", monster_dat().as_bytes()),
            ("BCard.dat", bcard_dat().as_bytes()),
            ("npctalk.dat", npctalk_dat().as_bytes()),
            ("shoptype.dat", shoptype_dat().as_bytes()),
        ]),
    );
    let args: Vec<OsString> = vec![
        "game-data".into(),
        scratch.path("client").into(),
        scratch.path("content").into(),
    ];
    assert_eq!(run(&args), ExitCode::SUCCESS);
    let items: Vec<ItemDoc> = docs(&scratch, "content/items/00.toml");
    let special = items.iter().find(|item| item.id == 5).unwrap();
    assert_eq!(special.morph, 9);
    assert_eq!(special.unknown.get("index"), Some(&vec![1, 4, 0, 0, 6, 7]));
    assert_eq!(special.unknown.get("flag").map(|row| row[19]), Some(2));
    assert!(!special.flags.contains(&content::ItemFlag::PriceInReputation));
}

/// A miniland object's stored side of 0 is one cell (the reference server reads 0 as 1).
#[test]
fn a_miniland_side_of_zero_is_one_cell() {
    let scratch = Scratch::new("game-data-miniland");
    imported(&scratch);
    let object = item(
        6,
        7,
        &[3, 0, 0, 0, 8, -1],
        &[0, 0],
        &[],
        &[40, 0, 0, 0, 0, 0, 0, 0, 2],
        &[],
        None,
    );
    let items = item_dat().replace("~\n", &format!("{object}~\n"));
    scratch.write(
        "client/NSgtdData.NOS",
        text_archive(&[
            ("Item.dat", items.as_bytes()),
            ("Card.dat", card_dat().as_bytes()),
            ("Skill.dat", skill_dat().as_bytes()),
            ("monster.dat", monster_dat().as_bytes()),
            ("BCard.dat", bcard_dat().as_bytes()),
            ("npctalk.dat", npctalk_dat().as_bytes()),
            ("shoptype.dat", shoptype_dat().as_bytes()),
        ]),
    );
    let args: Vec<OsString> = vec![
        "game-data".into(),
        scratch.path("client").into(),
        scratch.path("content").into(),
    ];
    assert_eq!(run(&args), ExitCode::SUCCESS);
    let items: Vec<ItemDoc> = docs(&scratch, "content/items/00.toml");
    let object = items.iter().find(|item| item.id == 6).unwrap().miniland.unwrap();
    assert_eq!((object.points, object.width, object.height), (40, 1, 2));
}

/// `npctalk.dat` becomes `dialogs.toml`: per dialog its `n_run` and `shopping` buttons, each once and sorted; page
/// turns, other actions and the authors' comments are not kept; a dialog without a server action is still written
/// (`docs/spec/content/import.md` §16).
#[test]
fn the_dialogs_keep_only_what_their_buttons_send_the_server() {
    let scratch = Scratch::new("game-data-dialogs");
    let content = imported(&scratch);
    let text = std::fs::read_to_string(scratch.path("content/dialogs.toml")).unwrap();
    assert!(
        text.ends_with(
            "\n[[dialog]]\nid = 1\nrun = [[13, 0], [14, 0]]\nshopping = [3]\n\n[[dialog]]\nid = 2\n\n[[dialog]]\nid = \
             7\nrun = [[12, 9]]\n\n[[sign]]\nid = 3\nservices = [1, 2, 4]\n\n[[sign]]\nid = 7\nservices = [11, 12, 20, \
             45]\n"
        ),
        "{text}"
    );
    let dialogs = content.dialogs();
    assert!(dialogs.get(1).unwrap().offers_run(13, 0));
    assert!(dialogs.get(2).unwrap().runs.is_empty());
    // The signs' services open the service windows without a dialog button (council P7A N1): 4 the upgrade
    // (`n_run 2`, any argument), 12 the sum (`n_run 12 8` only), 20 the specialist upgrade (`n_run 12 9`).
    let smith = dialogs.sign(3).unwrap();
    assert!(smith.offers_run(2, 0) && smith.offers_run(2, 5));
    assert!(!smith.offers_run(12, 8) && !smith.offers_run(14, 0));
    let alchemist = dialogs.sign(7).unwrap();
    assert!(alchemist.offers_run(12, 8) && alchemist.offers_run(12, 9) && alchemist.offers_run(12, 41));
    assert!(!alchemist.offers_run(12, 7) && !alchemist.offers_run(2, 0));
    assert!(dialogs.sign(4).is_none());
    assert!(
        importer::gamedata::dialogs::signs("3 1\n3 2\n")
            .unwrap_err()
            .contains("sign 3 again")
    );
    assert!(
        importer::gamedata::dialogs::signs("3 x\n")
            .unwrap_err()
            .contains("not a sign")
    );
    let (_, report) = importer::gamedata::dialogs::dialogs(&npctalk_dat()).unwrap();
    assert_eq!(report.dialogs, (3, 2));
    assert_eq!((report.runs, report.shopping, report.page_turns), (3, 1, 2));
    assert_eq!(report.other.get("guri"), Some(&1));
    assert_eq!(report.unread, [(17, "n_run x 0".to_owned())]);
    assert_eq!(report.commented, 1);
    // A dialog twice, or a number that is none, refuses the file.
    let twice = npctalk_dat().replace("% 7", "% 2");
    assert!(
        importer::gamedata::dialogs::dialogs(&twice)
            .unwrap_err()
            .contains("dialog 2 again")
    );
    // A `%` line without a number is a line commented out, not a dialog: its buttons stay in the dialog before.
    let commented = npctalk_dat().replace("% 7", "% seven");
    let (doc, report) = importer::gamedata::dialogs::dialogs(&commented).unwrap();
    assert_eq!((doc.dialog.len(), report.commented), (2, 2));
    assert_eq!(doc.dialog[1].run, [[12, 9]]);
}

/// A family upgrade's `DATA` (the client's items 9679–9697) is its `family_upgrade`: the family level, the upgrade
/// bought before it (0: none), its kind and its level from 0 (reference servers: the family upgrade buy handler);
/// another special item's `DATA` stays its usage.
#[test]
fn a_family_upgrades_data_is_its_family_upgrade() {
    let scratch = Scratch::new("game-data-family-upgrade");
    imported(&scratch);
    let special = |id, data: &[i64]| item(id, 7, &[1, 4, 0, 0, 2501, -1], &[0, 0], &[], data, &[], None);
    let rows = [
        special(9679, &[3]),
        special(9680, &[6, 9679, 0, 1]),
        special(9695, &[7, 9694, 4, 1]),
        special(9696, &[5, 0, 9, 0]),
        special(9700, &[6, 9679, 0, 1]),
    ]
    .concat();
    let items = item_dat().replace("~\n", &format!("{rows}~\n"));
    scratch.write(
        "client/NSgtdData.NOS",
        text_archive(&[
            ("Item.dat", items.as_bytes()),
            ("Card.dat", card_dat().as_bytes()),
            ("Skill.dat", skill_dat().as_bytes()),
            ("monster.dat", monster_dat().as_bytes()),
            ("BCard.dat", bcard_dat().as_bytes()),
            ("npctalk.dat", npctalk_dat().as_bytes()),
            ("shoptype.dat", shoptype_dat().as_bytes()),
        ]),
    );
    let args: Vec<OsString> = vec![
        "game-data".into(),
        scratch.path("client").into(),
        scratch.path("content").into(),
    ];
    // 9695 names 9694, which the client does not hold: the content refuses it, nothing is replaced.
    assert_eq!(run(&args), ExitCode::FAILURE);
    let rows = [
        special(9679, &[3]),
        special(9680, &[6, 9679, 0, 1]),
        special(9696, &[5, 0, 9, 0]),
        special(9700, &[6, 9679, 0, 1]),
    ]
    .concat();
    let items = item_dat().replace("~\n", &format!("{rows}~\n"));
    scratch.write(
        "client/NSgtdData.NOS",
        text_archive(&[
            ("Item.dat", items.as_bytes()),
            ("Card.dat", card_dat().as_bytes()),
            ("Skill.dat", skill_dat().as_bytes()),
            ("monster.dat", monster_dat().as_bytes()),
            ("BCard.dat", bcard_dat().as_bytes()),
            ("npctalk.dat", npctalk_dat().as_bytes()),
            ("shoptype.dat", shoptype_dat().as_bytes()),
        ]),
    );
    assert_eq!(run(&args), ExitCode::SUCCESS);
    let items: Vec<ItemDoc> = docs(&scratch, "content/items/09.toml");
    let of = |id| items.iter().find(|item| item.id == id).unwrap();
    let first = of(9679);
    assert_eq!(
        first.family_upgrade,
        Some(FamilyUpgradeItem {
            min_family_level: 3,
            requires: None,
            kind: FamilyUpgradeKind::AttackDefence,
            level: 1
        })
    );
    assert!(first.usage.is_none() && first.unknown.is_empty(), "{first:?}");
    let second = of(9680).family_upgrade.unwrap();
    assert_eq!((second.requires, second.level), (Some(9679), 2));
    // A kind no code names: no upgrade, the row kept.
    let unknown = of(9696);
    assert!(unknown.family_upgrade.is_none());
    assert_eq!(unknown.unknown.get("data").map(|data| data[2]), Some(9));
    // Outside the client's range: a special item's usage.
    let other = of(9700);
    assert!(other.family_upgrade.is_none());
    assert_eq!(other.usage.map(|usage| usage.effect), Some(6));
}

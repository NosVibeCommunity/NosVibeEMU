//! The game-data kinds of format 2 (`docs/spec/content/format.md` §2–§3, `docs/plan/phase-4.md`): the synthetic
//! content of every kind, files read into chunks (D58), every validation rule, the texts and their report, the diff
//! of each new part, the views.

use crate::support::{problems, synthetic, synthetic_root};
use content::effects::{BCardId, Reference, Sign, Verification};
use content::reload::{ContentKind, ContentPart};
use content::{ChangeSet, Content, Lang, Reason, ShellGrade};
use ids::{
    CardId, CellonOptionId, Class, ItemKind, ItemVnum, MonsterVnum, RuneId, ShellOptionId, SkillVnum, TextKey,
    TextTable,
};

/// The synthetic content with these files written over it, prepared.
fn with(content: &Content, files: &[(&str, &str)]) -> Result<content::Prepared, content::Refused> {
    let mut changes = ChangeSet::new();
    for (path, text) in files {
        changes.write(*path, text.as_bytes().to_vec());
    }
    content::prepare(content, changes)
}

/// The text of a synthetic file.
fn file(content: &Content, path: &str) -> String {
    String::from_utf8(content.source().file(path).unwrap().to_vec()).unwrap()
}

/// The synthetic file `path` with `from` replaced by `to` (which it must hold), prepared over the synthetic content.
fn edited(content: &Content, path: &str, from: &str, to: &str) -> Result<content::Prepared, content::Refused> {
    let text = file(content, path);
    assert!(text.contains(from), "{path} holds {from:?}");
    with(content, &[(path, &text.replacen(from, to, 1))])
}

/// The problems of a refused edit.
fn refused(
    content: &Content,
    path: &str,
    from: &str,
    to: &str,
) -> Vec<(String, Option<usize>, Option<&'static str>, Reason)> {
    match edited(content, path, from, to) {
        Ok(_) => panic!("{path}: {from:?} -> {to:?} is accepted"),
        Err(refused) => problems(&refused),
    }
}

#[test]
fn the_synthetic_content_holds_every_kind() {
    let content = synthetic();
    assert_eq!(content.items().len(), 105);
    assert_eq!(content.items().thousands().collect::<Vec<_>>(), [0, 1]);
    assert_eq!(content.cards().len(), 20);
    assert_eq!(content.skills().len(), 36);
    assert_eq!(content.monsters().len(), 8);
    assert_eq!(content.shells().options().len(), 4);
    assert_eq!(content.runes().runes().len(), 4);
    assert_eq!(content.cellons().options().len(), 3);
    assert_eq!(content.tattoos().designs().len(), 2);
    assert_eq!(content.classes().all().len(), 5);
    assert_eq!(content.texts().templates().all().len(), 12);
    let sword = content.item(ItemVnum::new(1)).unwrap();
    assert_eq!(sword.stats().kind, ItemKind::Weapon);
    assert_eq!(sword.stats().damage, Some([14, 23]));
    assert_eq!(sword.attributes().price, 55);
    // A stackable item's default stack is the reference server's 9,999; a wearable's is 1.
    assert_eq!(
        content.item(ItemVnum::new(1001)).unwrap().attributes().stack,
        content::DEFAULT_STACK
    );
    assert_eq!(sword.attributes().stack, 1);
    assert_eq!(
        content.items().iter().map(content::ItemDef::id).next_back(),
        Some(ItemVnum::new(1284))
    );
}

/// 4.1's request: every effect slot of the synthetic content decodes, and none to an unknown meaning.
#[test]
fn every_effect_slot_of_the_synthetic_content_decodes() {
    let content = synthetic();
    let mut slots: Vec<&content::Slot> = Vec::new();
    slots.extend(content.items().iter().flat_map(|item| item.stats().effects.iter()));
    slots.extend(
        content
            .cards()
            .iter()
            .flat_map(|card| card.slots().map(|slot| &slot.effect)),
    );
    slots.extend(content.skills().iter().flat_map(|skill| skill.effects.iter()));
    slots.extend(
        content
            .monsters()
            .iter()
            .flat_map(|monster| monster.effects.iter().map(|effect| &effect.effect)),
    );
    slots.extend(content.runes().runes().iter().flat_map(|rune| rune.tiers.iter()));
    assert_eq!(slots.len(), 59);
    for slot in &slots {
        assert_ne!(slot.decoded.status(), Verification::Unknown, "{slot:?}");
    }
    // The sword's 25.1 proc names card 1: the decode table types its second value as a card.
    let sword = content.item(ItemVnum::new(1)).unwrap();
    let named: Vec<Reference> = sword
        .stats()
        .effects
        .iter()
        .flat_map(content::Slot::references)
        .collect();
    assert_eq!(named, [Reference::Card(CardId::new(1))]);
    // The coverage report counts each slot once per server id; a rune counts once, whatever its tiers.
    let coverage = content.coverage();
    let proc = content::effects::ServerId::new(BCardId::new(25, 1).unwrap(), Sign::X1);
    assert_eq!(coverage.uses(proc), 11);
    // 51 slots, and the three tattoo skills' slots again as tattoos.
    assert_eq!(coverage.entries().map(|entry| entry.uses).sum::<u32>(), 54);
    // A tattoo skill's slots as a tattoo are passive while held, not the skill's per-cast effects (effects.md §3.2).
    let skill = content.skill(SkillVnum::new(700)).unwrap();
    assert_eq!(
        skill.effects[0].decoded.effect().when,
        content::effects::Activation::Cast(content::effects::CastTarget::Caster)
    );
    let tattoo = content.tattoo_effects().get(SkillVnum::new(700)).unwrap();
    assert_eq!(tattoo[0].raw, skill.effects[0].raw);
    assert_eq!(tattoo[0].decoded.effect().when, content::effects::Activation::Passive);
    assert_eq!(content.tattoo_effects().iter().count(), 3);
    assert!(content.tattoo_effects().get(SkillVnum::new(1)).is_none());
    // A reload of the skill decodes it again; a reload of anything else keeps the index.
    let changed = edited(&content, "skills/00.toml", "first = 10 }", "first = 11 }").unwrap();
    let slots = changed.content().tattoo_effects().get(SkillVnum::new(700)).unwrap();
    assert_eq!(slots[0].raw.first, 11);
    let other = edited(&content, "items/01.toml", "price = 25", "price = 26").unwrap();
    assert!(core::ptr::eq(
        other.content().tattoo_effects(),
        content.tattoo_effects()
    ));
}

/// D58: a one-item change reads one file; every other chunk and table is the version's own, and the digest names the
/// definitions, so the change and its undoing give the first digest back.
#[test]
fn a_one_item_change_reads_one_file_and_shares_every_other_chunk() {
    let content = synthetic();
    let next = edited(&content, "items/01.toml", "price = 25", "price = 26").unwrap();
    assert_eq!(next.changes().len(), 1);
    let new = next.content();
    assert!(new.items().shares_chunk(content.items(), 0));
    assert!(!new.items().shares_chunk(content.items(), 1));
    for kind in [
        ContentKind::Card,
        ContentKind::Skill,
        ContentKind::Monster,
        ContentKind::Text,
        ContentKind::Map,
    ] {
        assert!(new.shares_table_with(&content, kind), "{kind:?}");
    }
    assert!(!new.shares_table_with(&content, ContentKind::Item));
    assert_ne!(new.digest(), content.digest());
    assert_eq!(next.diff().parts().collect::<Vec<_>>(), [ContentPart::ItemAttributes]);
    assert_eq!(next.diff().item_attributes().changed(), [ItemVnum::new(1001)]);
    // What keeping the new version costs beside the old: its one chunk and the item table's list, not the items.
    let unshared = new.unshared_bytes(&content);
    assert!(
        unshared < content.heap_bytes() / 4,
        "{unshared} of {}",
        content.heap_bytes()
    );
    let back = content::prepare(new, content::ChangeSet::between(new.source(), content.source())).unwrap();
    assert_eq!(back.content().digest(), content.digest());
    // A rewrite of the same items in other words keeps the table: equality, not bytes, decides (D35).
    let reworded = edited(&content, "items/01.toml", "price = 25\n", "price = 25 # the same\n").unwrap();
    assert!(reworded.content().shares_table_with(&content, ContentKind::Item));
    assert!(reworded.diff().is_empty());
}

#[test]
fn each_new_part_has_its_diff() {
    let content = synthetic();
    let parts = |prepared: &content::Prepared| prepared.diff().parts().collect::<Vec<_>>();
    let stats = edited(&content, "items/00.toml", "damage = [14, 23]", "damage = [14, 25]").unwrap();
    assert_eq!(parts(&stats), [ContentPart::ItemStats]);
    assert_eq!(stats.diff().item_stats().changed(), [ItemVnum::new(1)]);
    let card = edited(&content, "cards/00.toml", "duration = 50", "duration = 60").unwrap();
    assert_eq!(parts(&card), [ContentPart::Cards]);
    assert_eq!(card.diff().cards().changed(), [CardId::new(1)]);
    let skill = edited(&content, "skills/00.toml", "cooldown = 10", "cooldown = 12").unwrap();
    assert_eq!(skill.diff().skills().changed(), [SkillVnum::new(1)]);
    let monster = edited(&content, "monsters/00.toml", "level = 3", "level = 4").unwrap();
    assert_eq!(monster.diff().monsters().changed(), [MonsterVnum::new(1)]);
    let shells = edited(&content, "upgrades/shells.toml", "weights = [3, 1]", "weights = [2, 1]").unwrap();
    assert_eq!(parts(&shells), [ContentPart::Shells]);
    assert!(shells.diff().shell_draws() && shells.diff().shells().is_empty());
    let option = edited(&content, "upgrades/shells.toml", "c = [11, 17]", "c = [11, 18]").unwrap();
    assert_eq!(option.diff().shells().changed(), [ShellOptionId::new(1)]);
    let rune = edited(
        &content,
        "upgrades/runes.toml",
        "first = [7, 13, 21]",
        "first = [7, 13, 22]",
    )
    .unwrap();
    assert_eq!(rune.diff().runes().changed(), [RuneId::new(1)]);
    let levels = edited(
        &content,
        "upgrades/runes.toml",
        "level = 3\npower = true",
        "level = 3\npower = false",
    )
    .unwrap();
    assert!(levels.diff().rune_levels() && levels.diff().runes().is_empty());
    let limits = edited(
        &content,
        "upgrades/runes.toml",
        "lines = 2, powers = 1",
        "lines = 3, powers = 1",
    )
    .unwrap();
    assert!(limits.diff().rune_levels() && limits.diff().runes().is_empty());
    let cellon = edited(&content, "upgrades/cellons.toml", "[[12, 40]", "[[12, 41]").unwrap();
    assert_eq!(cellon.diff().cellons().changed(), [CellonOptionId::new(0)]);
    let tattoo = edited(
        &content,
        "upgrades/tattoos.toml",
        "skills = [700, 701]",
        "skills = [701, 700]",
    )
    .unwrap();
    assert_eq!(tattoo.diff().tattoos().changed(), [ItemVnum::new(900)]);
    let class = edited(&content, "classes.toml", "hp = 6", "hp = 5").unwrap();
    assert_eq!(class.diff().base_stats(), [Class::Swordsman]);
    let text = edited(&content, "texts/de/item.txt", "Strohhut", "Sonnenhut").unwrap();
    assert_eq!(parts(&text), [ContentPart::Texts]);
    assert_eq!(text.diff().texts().changed(), [TextKey::new(TextTable::Item, 5)]);
    let template = edited(&content, "bcards.toml", "format = 4", "format = 5").unwrap();
    assert_eq!(template.diff().templates().changed(), [BCardId::new(25, 1).unwrap()]);
    for prepared in [&stats, &card, &shells, &text] {
        for part in prepared.diff().parts() {
            assert_eq!(prepared.diff().maps(part), content::Touched::All);
        }
    }
    assert_eq!(
        stats.diff().to_string(),
        "item stats: added none; removed none; changed 1"
    );
}

/// The texts are shared by value (D35): a comment in `bcards.toml`, or a text file written again with the same bytes in
/// a new allocation, keeps the version's texts; a rollback to equal texts takes the older version's.
#[test]
fn texts_are_shared_by_value() {
    let content = synthetic();
    let templates = file(&content, "bcards.toml");
    let commented = with(&content, &[("bcards.toml", &format!("# a comment\n{templates}"))]).unwrap();
    assert!(commented.content().shares_table_with(&content, ContentKind::Text));
    assert!(commented.diff().parts().next().is_none(), "{}", commented.diff());
    // A text changed, then a rollback to the first version: its texts are the first's, compared by value.
    let mut versions = content::Versions::new(synthetic(), content::Origin::Start, 0, 8);
    let first = std::sync::Arc::clone(versions.current());
    let text = file(&first, "texts/de/item.txt").replace("Strohhut", "Sonnenhut");
    let mut changes = ChangeSet::new();
    changes.write("texts/de/item.txt", text.into_bytes());
    let prepared = versions.prepare(changes).unwrap();
    versions
        .commit(prepared, content::Origin::Apply, 1, ChangeSet::new())
        .unwrap();
    assert!(!versions.current().shares_table_with(&first, ContentKind::Text));
    let rollback = versions.prepare_rollback(content::ContentVersion::FIRST).unwrap();
    assert!(rollback.content().shares_table_with(&first, ContentKind::Text));
}

/// `format.md` §2 and `reload.md` §2: where an item goes and how it is used (pocket, stack, use, duration, heal, uses)
/// are `ItemAttributes`; a change of only those is no `ItemStats` change, so no worn item's sheet is recomputed.
#[test]
fn an_items_storage_and_use_are_attributes() {
    let content = synthetic();
    let parts = |prepared: &content::Prepared| prepared.diff().parts().collect::<Vec<_>>();
    for (from, to) in [
        ("price = 25", "price = 25\nstack = 20"),
        ("price = 25", "price = 25\nduration = 3600"),
        ("price = 25", "price = 25\nuses = 3"),
        ("heal = { hp = 50, mp = 20 }", "heal = { hp = 60, mp = 20 }"),
    ] {
        let prepared = edited(&content, "items/01.toml", from, to).unwrap();
        assert_eq!(parts(&prepared), [ContentPart::ItemAttributes], "{to}");
        assert_eq!(prepared.diff().item_attributes().changed(), [ItemVnum::new(1001)]);
        assert!(prepared.diff().item_stats().is_empty(), "{to}");
    }
    let stacked = edited(&content, "items/01.toml", "price = 25", "price = 25\nstack = 20").unwrap();
    assert_eq!(
        stacked.content().item(ItemVnum::new(1001)).unwrap().attributes().stack,
        20
    );
}

/// `format.md` §3, IDs: an ID twice in a kind, a row in the wrong thousands file; a file named otherwise.
#[test]
fn ids_are_once_and_in_their_thousands_file() {
    let content = synthetic();
    let mut twice = refused(&content, "items/01.toml", "id = 1002", "id = 1001");
    // What named item 1002 (a starting item) is refused too; the file's own problem is the duplicate.
    twice.retain(|problem| problem.0 == "items/01.toml");
    assert_eq!(twice.len(), 1);
    assert_eq!((twice[0].0.as_str(), twice[0].2), ("items/01.toml", Some("id")));
    assert_eq!(
        twice[0].3,
        Reason::Duplicate {
            kind: ContentKind::Item,
            id: 1001
        }
    );
    // A first definition refused by its own check still holds its ID: a second one of that ID is a duplicate too.
    let text = file(&content, "items/01.toml")
        .replacen("price = 25", "price = 25\nstack = 0", 1)
        .replacen("id = 1002", "id = 1001", 1);
    let both = problems(&with(&content, &[("items/01.toml", &text)]).map(|_| ()).unwrap_err());
    assert!(
        both.iter().any(|problem| problem.3
            == Reason::Duplicate {
                kind: ContentKind::Item,
                id: 1001
            }),
        "{both:?}"
    );
    let wrong = refused(&content, "items/01.toml", "id = 1002", "id = 2002");
    assert_eq!(
        wrong[0].3,
        Reason::WrongFile {
            id: 2002,
            file: "items/02.toml".into()
        }
    );
    // Each entry's problem is on its own line, however many entries come before it.
    let text = file(&content, "items/00.toml")
        .replacen("id = 12\n", "id = 1012\n", 1)
        .replacen("id = 20\n", "id = 1020\n", 1);
    let lines: Vec<Option<usize>> = problems(&with(&content, &[("items/00.toml", &text)]).unwrap_err())
        .into_iter()
        .filter(|problem| problem.0 == "items/00.toml")
        .map(|problem| problem.1)
        .collect();
    assert_eq!(lines, [Some(34), Some(45)]);
    for path in [
        "items/1.toml",
        "items/001.toml",
        "items/a.toml",
        "cards/00.txt",
        "texts/xx/item.txt",
        "upgrades/x.toml",
    ] {
        let refusal = with(&content, &[(path, "")]).map(|_| ()).unwrap_err();
        assert_eq!(problems(&refusal)[0].3, Reason::UnexpectedFile, "{path}");
    }
    // A file of the thousands 100 and up: three digits.
    assert!(with(&content, &[("items/100.toml", "")]).is_ok());
}

/// `format.md` §3, BCards: a `bcard` outside the client's table, a scale it does not have, a value the decode table
/// types as an ID that is not one, a reference to a definition that does not exist.
#[test]
fn bcards_are_the_clients_and_name_what_exists() {
    let content = synthetic();
    for bcard in ["133.1", "3.6", "132.2", "3.0", "0.1", "03.1", "3", "x.1"] {
        let found = refused(
            &content,
            "items/00.toml",
            "bcard = \"3.1\"",
            &format!("bcard = \"{bcard}\""),
        );
        assert_eq!(found[0].3, Reason::BCard(bcard.into()), "{bcard}");
        assert_eq!(found[0].2, Some("effects"));
    }
    // Type 85 has a sixth sub-type in the client's table (`effects::BCardId`), type 132 one.
    assert!(edited(&content, "items/00.toml", "bcard = \"3.1\"", "bcard = \"85.6\"").is_ok());
    assert!(edited(&content, "items/00.toml", "bcard = \"3.1\"", "bcard = \"132.1\"").is_ok());
    let scale = refused(
        &content,
        "items/00.toml",
        "first = 5 }",
        "first = 5, scale = \"half\" }",
    );
    assert!(
        matches!(&scale[0].3, Reason::Syntax(message) if message.contains("scale")),
        "{scale:?}"
    );
    assert!(content.gaps().is_empty());
    let bad = refused(
        &content,
        "items/00.toml",
        "second = 1, cast = 1",
        "second = 1, second_scale = \"level\", cast = 1",
    );
    assert!(
        matches!(&bad[0].3, Reason::Decode(message) if message.contains("25.11")),
        "{bad:?}"
    );
}

/// `format.md` §3, "Gaps" (D67): a slot naming a definition the content lacks is a gap only when the version it is
/// made from had it already; a change that adds such a slot, or removes a definition a slot names, is refused.
#[test]
fn a_change_cannot_open_a_gap_but_the_clients_own_gaps_load() {
    let content = synthetic();
    let added = refused(
        &content,
        "items/00.toml",
        "second = 1, cast = 1",
        "second = 9, cast = 1",
    );
    assert_eq!(
        added[0].3,
        Reason::Unknown {
            kind: ContentKind::Card,
            id: 9
        }
    );
    assert_eq!((added[0].0.as_str(), added[0].2), ("items/00.toml", Some("effects")));
    // Card 1 is named by the sword's proc: removing it is refused at the slot that names it.
    let cards = file(&content, "cards/00.toml");
    let without_one = cards.replacen("id = 1\n", "id = 3\n", 1);
    let removed = match with(&content, &[("cards/00.toml", &without_one)]) {
        Ok(_) => panic!("removing a card a slot names is accepted"),
        Err(refused) => problems(&refused),
    };
    assert!(
        removed.iter().any(|problem| problem.3
            == Reason::Unknown {
                kind: ContentKind::Card,
                id: 1
            }
            && problem.0 == "items/00.toml"),
        "{removed:?}"
    );
    // Content read from scratch keeps the client's own gaps as reported gaps, and a change that keeps them is taken.
    let scratch = crate::support::Scratch::new("own-gap");
    copy_folder(&synthetic_root(), scratch.root());
    let items = file(&content, "items/00.toml").replacen("second = 1, cast = 1", "second = 9, cast = 1", 1);
    scratch.write("items/00.toml", &items);
    let loaded = content::load(scratch.root()).unwrap();
    assert_eq!(*loaded.gaps().definitions, [(ContentKind::Card, 9, 1)]);
    let kept = edited(&loaded, "items/01.toml", "price = 25", "price = 26").unwrap();
    assert_eq!(*kept.content().gaps().definitions, [(ContentKind::Card, 9, 1)]);
    // A rollback to a version with a gap brings it back: that version was accepted with it.
    let mut versions = content::Versions::new(loaded, content::Origin::Start, 0, 8);
    let cards = file(versions.current(), "cards/00.toml");
    let mut changes = ChangeSet::new();
    changes.write(
        "cards/00.toml",
        format!("{cards}\n[[card]]\nid = 9\nname = 1\nlevel = 1\ngroup = 9\n").into_bytes(),
    );
    let prepared = versions.prepare(changes).unwrap();
    assert!(prepared.content().gaps().definitions.is_empty());
    versions
        .commit(prepared, content::Origin::Apply, 1, ChangeSet::new())
        .unwrap();
    let rollback = versions.prepare_rollback(content::ContentVersion::FIRST).unwrap();
    assert_eq!(*rollback.content().gaps().definitions, [(ContentKind::Card, 9, 1)]);
    let loaded = versions.get(content::ContentVersion::FIRST).unwrap();
    // The gap may close, but not grow: a second slot naming card 9 is refused.
    let closed = edited(&loaded, "items/00.toml", "second = 9, cast = 1", "second = 1, cast = 1").unwrap();
    assert!(closed.content().gaps().definitions.is_empty());
    let grown = refused(
        &loaded,
        "items/00.toml",
        "{ bcard = \"25.1\", first = 4, second = 9, cast = 1 }",
        "{ bcard = \"25.1\", first = 4, second = 9, cast = 1 }, { bcard = \"25.1\", first = 2, second = 9, cast = 1 }",
    );
    assert_eq!(
        grown[0].3,
        Reason::Unknown {
            kind: ContentKind::Card,
            id: 9
        }
    );
}

/// Copies a folder and everything under it.
pub(crate) fn copy_folder(from: &std::path::Path, to: &std::path::Path) {
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            std::fs::create_dir_all(&target).unwrap();
            copy_folder(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// `format.md` §3, items.
#[test]
fn items_have_the_slots_and_fields_of_their_kind() {
    let content = synthetic();
    let shell = refused(
        &content,
        "items/01.toml",
        "min_level = 1, max_level = 99",
        "min_level = 99, max_level = 1",
    );
    assert_eq!(shell[0].3, Reason::Inverted { min: 99, max: 1 });
    assert_eq!(shell[0].2, Some("shell"));
    let cases: [(&str, &str, &str, Reason); 7] = [
        ("slot = \"armor\"\n", "", "slot", Reason::MissingSlot(ItemKind::Armor)),
        (
            "slot = \"armor\"",
            "slot = \"ring\"",
            "slot",
            Reason::SlotNotForKind {
                kind: ItemKind::Armor,
                slot: ids::EquipSlot::Ring,
            },
        ),
        (
            "damage = [14, 23]",
            "damage = [24, 23]",
            "damage",
            Reason::Inverted { min: 24, max: 23 },
        ),
        (
            "stack = 10\n\n[[item]]\nid = 901",
            "stack = 0\n\n[[item]]\nid = 901",
            "stack",
            Reason::Zero,
        ),
        (
            "specialist = { morph = 1, points = 5, speed = 2 }",
            "",
            "specialist",
            Reason::Missing,
        ),
        (
            "defence = { melee = 12",
            "hit_rate = 3\ndefence = { melee = 12",
            "hit_rate",
            Reason::NotForKind(ItemKind::Armor),
        ),
        (
            "kind = \"special\"\nstack = 10\n",
            "kind = \"special\"\nslot = \"hat\"\nstack = 10\n",
            "slot",
            Reason::SlotNotForKind {
                kind: ItemKind::Special,
                slot: ids::EquipSlot::Hat,
            },
        ),
    ];
    for (from, to, field, reason) in cases {
        let found = refused(&content, "items/00.toml", from, to);
        assert_eq!((found[0].2, &found[0].3), (Some(field), &reason), "{from:?}");
    }
    let five = "effects = [{ bcard = \"3.1\", first = 5 }]";
    let six = format!("effects = [{}]", ["{ bcard = \"3.1\", first = 5 }"; 6].join(", "));
    assert_eq!(
        refused(&content, "items/00.toml", five, &six)[0].3,
        Reason::TooMany { most: 5 }
    );
}

/// `format.md` §3, monsters and skills.
#[test]
fn monsters_and_skills_name_what_exists() {
    let content = synthetic();
    let skill = refused(&content, "monsters/00.toml", "skill = 1,", "skill = 99,");
    assert_eq!(
        skill[0].3,
        Reason::Unknown {
            kind: ContentKind::Skill,
            id: 99
        }
    );
    assert_eq!(skill[0].2, Some("skills"));
    let slot = refused(&content, "monsters/00.toml", "{ slot = 1,", "{ slot = 11,");
    assert_eq!(
        (slot[0].2, &slot[0].3),
        (Some("basic_effects"), &Reason::Slot { slot: 11, most: 10 })
    );
    let upgrade = refused(&content, "skills/00.toml", "upgrade_of = 1", "upgrade_of = 3");
    assert_eq!(
        upgrade[0].3,
        Reason::Unknown {
            kind: ContentKind::Skill,
            id: 3
        }
    );
    let not_upgrade = refused(
        &content,
        "skills/00.toml",
        "kind = \"upgrade\"\n",
        "kind = \"player\"\n",
    );
    assert_eq!(not_upgrade[0].3, Reason::NotForSkill);
    let expiry = refused(&content, "cards/00.toml", "card = 1, chance", "card = 70, chance");
    assert_eq!(
        expiry[0].3,
        Reason::Unknown {
            kind: ContentKind::Card,
            id: 70
        }
    );
    // A card a definition names cannot be removed: validation refuses the removal.
    let cards = file(&content, "cards/00.toml");
    let only_second = &cards[cards.find("[[card]]\nid = 2").unwrap()..];
    let removal = with(&content, &[("cards/00.toml", only_second)])
        .map(|_| ())
        .unwrap_err();
    assert!(problems(&removal).iter().any(|problem| problem.3
        == Reason::Unknown {
            kind: ContentKind::Card,
            id: 1
        }));
}

/// `format.md` §3, upgrades and class stats.
#[test]
fn upgrades_and_classes_are_whole() {
    let content = synthetic();
    let item = refused(&content, "upgrades/tattoos.toml", "item = 901", "item = 902");
    assert_eq!(
        item[0].3,
        Reason::Unknown {
            kind: ContentKind::Item,
            id: 902
        }
    );
    let skill = refused(&content, "upgrades/tattoos.toml", "skills = [702]", "skills = [703]");
    assert_eq!(
        skill[0].3,
        Reason::Unknown {
            kind: ContentKind::Skill,
            id: 703
        }
    );
    let text = refused(&content, "upgrades/cellons.toml", "text = 5", "text = 50");
    assert_eq!(text[0].3, Reason::MissingText(TextKey::new(TextTable::Client, 50)));
    let range = refused(&content, "upgrades/shells.toml", "c = [11, 17]", "c = [17, 11]");
    assert_eq!(range[0].3, Reason::Inverted { min: 17, max: 11 });
    let draw = refused(&content, "upgrades/shells.toml", "weights = [3, 1]", "weights = [0, 0]");
    assert_eq!(draw[0].3, Reason::NoDraw);
    // A category with no option and no weights cannot draw either.
    let empty = refused(&content, "upgrades/shells.toml", "options = [51]", "options = []");
    assert_eq!(empty[0].3, Reason::NoDraw);
    let code = refused(&content, "upgrades/shells.toml", "id = 51", "id = 99");
    assert!(
        matches!(&code[0].3, Reason::Decode(message) if message.contains("99")),
        "{code:?}"
    );
    let grade = refused(
        &content,
        "upgrades/shells.toml",
        "ranges = { c = [13, 19] }",
        "ranges = { b = [13, 19] }",
    );
    assert_eq!(grade[0].3, Reason::NoRange { option: 51 });
    let category = refused(
        &content,
        "upgrades/shells.toml",
        "lines = [\"c_armor\"]",
        "lines = [\"d_armor\"]",
    );
    assert_eq!(category[0].3, Reason::UnknownName("d_armor".into()));
    // A line's chance is a percent of 1 to 100, one per line.
    let chance = refused(
        &content,
        "upgrades/shells.toml",
        "chances = [100, 50]",
        "chances = [100, 0]",
    );
    assert_eq!(chance[0].3, Reason::Chance(0));
    let chances = refused(
        &content,
        "upgrades/shells.toml",
        "chances = [100, 50]",
        "chances = [100]",
    );
    assert_eq!(chances[0].3, Reason::Weights { weights: 1, options: 2 });
    // One rune of a kind at weight 0 still leaves a draw; every weapon rune at 0 does not.
    assert!(edited(&content, "upgrades/runes.toml", "weight = 2", "weight = 0").is_ok());
    let runes = file(&content, "upgrades/runes.toml")
        .replace("weight = 2", "weight = 0")
        .replacen("first = [7, 13, 21]", "first = [7, 13, 21]\nweight = 0", 1);
    let none = with(&content, &[("upgrades/runes.toml", &runes)])
        .map(|_| ())
        .unwrap_err();
    assert_eq!(problems(&none)[0].3, Reason::NoDraw);
    let tiers = refused(
        &content,
        "upgrades/runes.toml",
        "first = [3, 5, 9]",
        "first = [3, 5, 9]\nsecond = [1, 2]",
    );
    assert_eq!(tiers[0].3, Reason::Tiers { id: 2, tiers: 3 });
    let empty = refused(&content, "upgrades/runes.toml", "first = [3, 5, 9]", "first = []");
    assert_eq!(empty[0].3, Reason::Tiers { id: 2, tiers: 0 });
    // A rune power's second value is the card it applies (`format.md` §2): a missing card is refused.
    let power = refused(
        &content,
        "upgrades/runes.toml",
        "second = [2, 2, 2]",
        "second = [2, 9, 2]",
    );
    assert_eq!(
        power[0].3,
        Reason::Unknown {
            kind: ContentKind::Card,
            id: 9
        }
    );
    let class = refused(&content, "classes.toml", "class = \"mage\"", "class = \"archer\"");
    assert!(
        class
            .iter()
            .any(|problem| problem.3 == Reason::MissingClass(Class::Mage)),
        "{class:?}"
    );
    // Y9: class constants are bounded, so the base-stat formula cannot overflow at any level.
    let attack = refused(
        &content,
        "classes.toml",
        "attack = { ranged = 35 }",
        "attack = { melee = 2147483647 }",
    );
    assert_eq!(
        attack
            .iter()
            .map(|problem| (problem.2, problem.3.clone()))
            .collect::<Vec<_>>(),
        [(
            Some("class.attack.melee"),
            Reason::OutOfRange {
                value: 2_147_483_647,
                least: -10_000,
                most: 10_000
            }
        )]
    );
    let growth = refused(
        &content,
        "classes.toml",
        "growth = { melee = 7, ranged = 3 }",
        "growth = { melee = 101 }",
    );
    assert!(
        growth
            .iter()
            .any(|problem| matches!(problem.3, Reason::OutOfRange { value: 101, .. })),
        "{growth:?}"
    );
    let curve = refused(&content, "classes.toml", "hp = 6", "hp = -1");
    assert!(curve.iter().any(|problem| problem.2 == Some("class.hp")), "{curve:?}");
}

/// `format.md` §3, texts: a definition's text missing in `uk` is refused; another language falls back to `uk` and is
/// counted; a `%s` count that differs from `uk`'s is reported, not refused.
#[test]
fn texts_fall_back_to_uk_and_report_what_differs() {
    let content = synthetic();
    let view = content.view::<Texts>();
    let hat = TextKey::new(TextTable::Item, 5);
    assert_eq!(view.text(Lang::De, hat), Some("Strohhut"));
    let design = TextKey::new(TextTable::Item, 9);
    assert_eq!(view.text(Lang::De, design), Some("Fern Tattoo Design"));
    assert_eq!(view.text(Lang::Fr, hat), Some("Straw Hat"));
    let attack = BCardId::new(3, 1).unwrap();
    let positive = view.template(attack, Sign::X1, Lang::Uk).unwrap();
    assert_eq!((positive.text, positive.format), ("Every attack rises by %s.", 1));
    assert_eq!(
        view.template(attack, Sign::X2, Lang::De).unwrap().text,
        "Alle Angriffe werden um %s verringert."
    );
    let report = content.texts().report();
    assert_eq!(report.fallbacks, [(Lang::De, 4)]);
    assert_eq!(report.absent.len(), 6);
    assert!(report.placeholders.is_empty());
    // The texts' heap holds at least every text file's bytes (`content_text_bytes`).
    let files: u64 = ["uk", "de"]
        .iter()
        .flat_map(|lang| std::fs::read_dir(synthetic_root().join("texts").join(lang)).unwrap())
        .map(|entry| entry.unwrap().metadata().unwrap().len())
        .sum();
    assert!(content.texts().heap_bytes() as u64 > files);

    // A name uk lacks is reported, not refused: the client's own items name texts its language files lack.
    let missing = edited(&content, "texts/uk/item.txt", "5\tStraw Hat\n", "").unwrap();
    assert_eq!(*missing.content().gaps().texts, [(hat, 1)]);
    let placeholders = edited(&content, "texts/de/bcard.txt", "um %s erhöht.", "erhöht.").unwrap();
    assert_eq!(
        placeholders.content().texts().report().placeholders,
        [(Lang::De, TextKey::new(TextTable::BCard, 1))]
    );
    let line = refused(&content, "texts/de/item.txt", "4\tLeinenhemd", "vier\tLeinenhemd");
    assert_eq!((line[0].1, &line[0].3), (Some(4), &Reason::TextLine));
    let twice = refused(&content, "texts/de/item.txt", "4\tLeinenhemd", "3\tLeinenhemd");
    assert_eq!(
        twice[0].3,
        Reason::Duplicate {
            kind: ContentKind::Text,
            id: 3
        }
    );
}

content::declare_reads!(
    /// A reader of every game-data part.
    struct Texts {
        Texts: ReadAtUse,
        ItemStats: ReadAtUse,
        Shells: ReadAtUse,
        Runes: ReadAtUse,
        Tattoos: ReadAtUse,
        BaseStats: ReadAtUse,
        Cellons: ReadAtUse,
    }
);

/// The view accessors and the derived indexes: tattoo designs by skill, shell options by grade and item kind, runes
/// by level.
#[test]
fn the_views_and_indexes_of_the_game_data() {
    let content = synthetic();
    let view = content.view::<Texts>();
    assert_eq!(
        view.item(ItemVnum::new(8)).unwrap().slot,
        Some(ids::EquipSlot::SecondaryWeapon)
    );
    assert_eq!(
        view.tattoo_of_skill(SkillVnum::new(701)).unwrap().item,
        ItemVnum::new(900)
    );
    assert!(view.tattoo_of_skill(SkillVnum::new(1)).is_none());
    let weapon_c: Vec<u8> = view
        .shells()
        .options_for(ShellGrade::C, false)
        .map(|option| option.id.get())
        .collect();
    assert_eq!(weapon_c, [1, 9, 31]);
    let armor_c: Vec<u8> = view
        .shells()
        .options_for(ShellGrade::C, true)
        .map(|option| option.id.get())
        .collect();
    assert_eq!(armor_c, [51]);
    assert_eq!(view.shells().options_for(ShellGrade::B, true).count(), 0);
    assert_eq!(
        view.shell_option(ShellOptionId::new(1)).unwrap().option.name(),
        "enhanced_damage"
    );
    let level = view.runes().level(3).unwrap();
    assert!(level.power && !view.runes().level(2).unwrap().power);
    assert_eq!(view.runes().max_level(), 3);
    assert_eq!(
        (view.runes().limits(false).lines, view.runes().limits(true).lines),
        (2, 1)
    );
    let rune = view.rune(RuneId::new(1)).unwrap();
    assert_eq!(rune.at_tier(2).map(|line| line.raw.first), Some(13));
    assert_eq!(rune.at_tier(4), None);
    assert_eq!(view.cellon_option(CellonOptionId::new(1)).unwrap().ranges[2], [90, 130]);
    // An option from cellon level 2: none at level 1, its first range at 2.
    let mp_cost = view.cellon_option(CellonOptionId::new(4)).unwrap();
    assert_eq!(
        (mp_cost.range(1), mp_cost.range(2), mp_cost.range(4)),
        (None, Some([2, 6]), None)
    );
    let swordsman = view.class_stats(Class::Swordsman).unwrap();
    assert_eq!(
        (swordsman.growth.melee, swordsman.hit_rate.melee, swordsman.hp),
        (7, 12, 6)
    );
}

/// `format.md` §2, `[[start.items]]` (D77): each an item of the content, 1 to its stack of it; a worn one has a slot and
/// is the only one of its class worn there.
#[test]
fn starting_items_are_items_a_class_can_start_with() {
    let content = synthetic();
    let world = content.world();
    let adventurer: Vec<(u32, u16, bool)> = world
        .start_items(Class::Adventurer)
        .map(|item| (item.item.get(), item.amount, item.worn))
        .collect();
    assert_eq!(
        adventurer,
        [(1, 1, true), (12, 1, true), (8, 1, true), (1002, 6, false)]
    );
    assert_eq!(world.start_items(Class::Mage).count(), 0);

    let first = "class = \"adventurer\"\nitem = 1\n";
    let reasons = |to: &str| -> Vec<Reason> {
        refused(&content, "world.toml", first, to)
            .into_iter()
            .map(|problem| problem.3)
            .collect()
    };
    let unknown = Reason::Unknown {
        kind: ContentKind::Item,
        id: 7,
    };
    assert_eq!(reasons("class = \"adventurer\"\nitem = 7\n"), [unknown]);
    assert_eq!(
        reasons("class = \"adventurer\"\nitem = 1\namount = 0\n"),
        [Reason::Zero]
    );
    assert_eq!(
        reasons("class = \"adventurer\"\nitem = 1\namount = 2\n"),
        [Reason::Stack { most: 1 }]
    );
    // A potion has no slot; a second sword in the main weapon slot.
    assert_eq!(
        reasons("class = \"adventurer\"\nitem = 1001\n"),
        [Reason::NotWorn(ItemVnum::new(1001))]
    );
    let twice = "class = \"adventurer\"\nitem = 1\nworn = true\n\n[[start.items]]\nclass = \"adventurer\"\nitem = 1\n";
    assert_eq!(reasons(twice), [Reason::NotWorn(ItemVnum::new(1))]);
    // A worn starting item passes the equip rules for a new character of its class (level 1, job level 1, either
    // sex): the sword is not an archer's; the ring needs level 10 (a jewel's class is not checked); the specialist
    // card needs level 20 first.
    // (The first starting item is worn already.)
    let worn = |class: &str, item: u32| format!("class = \"{class}\"\nitem = {item}\n");
    let cannot = |item: u32, class: Class, rule: &'static str| Reason::CannotStartWorn {
        item: ItemVnum::new(item),
        class,
        rule,
    };
    assert_eq!(reasons(&worn("archer", 1)), [cannot(1, Class::Archer, "class")]);
    assert_eq!(reasons(&worn("archer", 30)), [cannot(30, Class::Archer, "level")]);
    assert_eq!(reasons(&worn("swordsman", 50)), [cannot(50, Class::Swordsman, "level")]);
    let female = refused(
        &content,
        "items/00.toml",
        "slot = \"armor\"",
        "slot = \"armor\"\nsex = \"female\"",
    );
    assert!(
        female
            .iter()
            .any(|problem| problem.3 == cannot(12, Class::Adventurer, "sex")),
        "{female:?}"
    );
    // Y10: a class's carried starting items must fit their pockets (48 slots each, one item a slot): 48 potions more
    // than the one listed are 49 in the etc pocket.
    let crowded: String = (0..48)
        .map(|_| "\n[[start.items]]\nclass = \"adventurer\"\nitem = 1002\n")
        .collect();
    // (The file's `worn = true` after the replaced lines goes to a swordsman's sword, which is allowed.)
    let tail = "\n[[start.items]]\nclass = \"swordsman\"\nitem = 1\n";
    assert_eq!(
        reasons(&format!("{first}worn = true\n{crowded}{tail}")),
        [Reason::TooMany { most: 48 }]
    );
    // Another class may wear the same item in the same slot.
    let other = "class = \"swordsman\"\nitem = 1\nworn = true\n\n[[start.items]]\nclass = \"adventurer\"\nitem = 1\n";
    assert!(edited(&content, "world.toml", first, other).is_ok());
}

/// PR #12 P3 (`reload.md` §2, "Removed items"): a change that removes the definition of a starting item, the items
/// file alone, is refused where the starting item names it: a new character never starts with an item of a removed
/// definition, so creation needs no part in the removal's block.
#[test]
fn removing_a_starting_items_definition_is_refused() {
    let content = synthetic();
    let text = file(&content, "items/01.toml");
    let start = text.find("[[item]]\nid = 1002").unwrap();
    let end = text[start + 1..]
        .find("[[item]]")
        .map_or(text.len(), |at| start + 1 + at);
    let removed = format!("{}{}", &text[..start], &text[end..]);
    let refused = with(&content, &[("items/01.toml", &removed)]).map(|_| ()).unwrap_err();
    let problems = problems(&refused);
    assert_eq!(
        problems
            .iter()
            .map(|problem| (problem.0.as_str(), problem.2, &problem.3))
            .collect::<Vec<_>>(),
        [(
            "world.toml",
            Some("start.items"),
            &Reason::Unknown {
                kind: ContentKind::Item,
                id: 1002
            }
        )],
        "{problems:?}"
    );
}

/// `format.md` §2, `formula.toml`: without the file the pipeline's defaults; a file sets what it names and keeps the
/// defaults for the rest; its own part in the diff; tables bounded and ordered.
#[test]
fn the_formula_has_defaults_and_its_file_changes_them() {
    let content = synthetic();
    assert_eq!(*content.formula(), content::Formula::default());
    assert_eq!(content.formula().base.bonus, 15);
    assert_eq!(content.formula().upgrade_pct(7), 65);
    let written = "[base]\nbonus = 16\n\n[switches]\nplus15 = \"inside_s_pct\"\n";
    let changed = with(&content, &[("formula.toml", written)]).unwrap();
    assert_eq!(changed.diff().parts().collect::<Vec<_>>(), [ContentPart::Formula]);
    assert!(changed.diff().formula());
    let formula = changed.content().formula();
    assert_eq!(formula.base.bonus, 16);
    assert_eq!(formula.switches.plus15, content::Plus15::InsideSPct);
    assert_eq!(
        formula.hidden_defence,
        content::Formula::default().hidden_defence,
        "the rest stays"
    );
    assert!(changed.content().shares_table_with(&content, ContentKind::Item));
    // The defaults written out read back the same: no change.
    let defaults = content::Formula::default().to_text();
    let same = with(&content, &[("formula.toml", &defaults)]).unwrap();
    assert!(!same.diff().formula());
    assert!(same.content().shares_table_with(&content, ContentKind::Formula));

    let refused = |text: &str| match with(&content, &[("formula.toml", text)]) {
        Ok(_) => panic!("{text:?} is accepted"),
        Err(refused) => problems(&refused),
    };
    // A higher upgrade lead never gives less.
    let falling = refused("[upgrade]\npct = [0, 10, 15, 22, 32, 43, 54, 65, 90, 120, 200, 225, 245, 240]\n");
    assert_eq!(falling[0].2, Some("upgrade.pct"));
    // Bands rise strictly.
    let bands = refused("[[hidden_defence]]\nfrom = 56\nfactor = 2\n\n[[hidden_defence]]\nfrom = 45\nfactor = 1\n");
    assert_eq!(bands[0].2, Some("hidden_defence.from"));
    let low = refused("[low_damage]\nmin = 5\nmax = 1\n");
    assert_eq!(low[0].3, Reason::Inverted { min: 5, max: 1 });
    let unknown = refused("[switches]\nplus15 = \"somewhere\"\n");
    assert!(matches!(unknown[0].3, Reason::Syntax(_)), "{unknown:?}");
}

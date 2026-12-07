//! The server data of format 3 (`docs/spec/content/format.md` §2–§3, `docs/plan/phase-5.md` D80): placements, drop
//! lists and the progression tables on the synthetic content, every validation rule, the diff of each new part and the
//! sharing of a one-map edit, the views.

use crate::support::{problems, synthetic};
use content::reload::{ContentKind, ContentPart};
use content::{CellPos, ChangeSet, Content, Reason, Touched};
use ids::{Class, ItemVnum, MapId, MonsterVnum, SpawnId};

content::declare_reads!(
    /// Everything the server data offers.
    struct Reads {
        Spawns: Reconcile,
        Drops: ReadAtUse,
        Progression: ReadAtUse,
    }
);

/// The synthetic file `path` with `from` replaced by `to` (which it must hold), prepared over the synthetic content.
fn edited(content: &Content, path: &str, from: &str, to: &str) -> Result<content::Prepared, content::Refused> {
    let text = String::from_utf8(content.source().file(path).unwrap().to_vec()).unwrap();
    assert!(text.contains(from), "{path} holds {from:?}");
    let mut changes = ChangeSet::new();
    changes.write(path, text.replacen(from, to, 1).into_bytes());
    content::prepare(content, changes)
}

/// The problems of a refused edit: file, line, field, reason.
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

/// The problems of a change set of whole files.
fn refused_files(
    content: &Content,
    files: &[(&str, &str)],
) -> Vec<(String, Option<usize>, Option<&'static str>, Reason)> {
    let mut changes = ChangeSet::new();
    for (path, text) in files {
        changes.write(*path, text.as_bytes().to_vec());
    }
    match content::prepare(content, changes) {
        Ok(_) => panic!("{files:?} is accepted"),
        Err(refused) => problems(&refused),
    }
}

#[test]
fn the_views_give_placements_drops_and_progression() {
    let content = synthetic();
    let view = content.view::<Reads>();
    let field = view.spawns(MapId::new(2)).unwrap();
    assert_eq!(field.monsters().len(), 3);
    assert_eq!(field.npcs().len(), 1);
    // The defaults: a monster faces 2 and moves, an NPC faces 0 and stands (the reference data's).
    let first = &field.monsters()[0];
    assert_eq!(
        (first.id, first.vnum, first.cell, first.dir, first.moves, first.respawn),
        (
            SpawnId::monster(1),
            MonsterVnum::new(1),
            CellPos::new(15, 8),
            2,
            true,
            None
        )
    );
    let still = &field.monsters()[2];
    assert_eq!((still.moves, still.respawn), (false, Some(50)));
    let npc = &field.npcs()[0];
    assert_eq!(
        (npc.id, npc.dir, npc.moves, npc.npc.dialog),
        (SpawnId::npc(2), 0, true, Some(7))
    );
    // Monster and NPC numbers are separate: NPC 1 is the town's.
    let (map, town_npc) = view.spawn(SpawnId::npc(1)).unwrap();
    assert_eq!((map, town_npc.dir), (MapId::new(1), 6));
    assert_eq!(view.spawn(SpawnId::monster(2)).map(|(map, _)| map), Some(MapId::new(2)));
    assert!(view.spawn(SpawnId::monster(9)).is_none());
    assert!(view.spawns(MapId::new(3)).is_none());
    assert_eq!(content.spawns().len(), 8);

    let drops = view.drops(MonsterVnum::new(1)).unwrap();
    let firsts: Vec<_> = drops
        .drops
        .iter()
        .map(|drop| (drop.item, drop.chance, drop.chance_in, drop.amount))
        .collect();
    assert_eq!(
        firsts,
        [
            (ItemVnum::new(30), 30_000, 100_000, 2),
            (ItemVnum::new(20), 5_000, 100_000, 1)
        ]
    );
    assert!(view.drops(MonsterVnum::new(2)).is_none());
    let on = |map: u16| view.map_drops(MapId::new(map)).map(|drop| drop.id).collect::<Vec<_>>();
    assert_eq!((on(2), on(4), on(1)), (vec![1, 2], vec![2], vec![]));
    let map_drop = view.map_drops(MapId::new(4)).next().unwrap();
    assert_eq!((map_drop.drop.chance_in, map_drop.drop.amount), (10_000, 3));

    let progression = view.progression();
    assert!(progression.is_present());
    // Level n needs table[n - 1]; none at the highest level and none below level 1.
    assert_eq!(progression.level_xp(1), Some(100));
    assert_eq!(progression.level_xp(9), Some(7_500));
    assert_eq!((progression.level_xp(10), progression.level_xp(0)), (None, None));
    assert_eq!(progression.job_xp(4, true), Some(250));
    assert_eq!(progression.job_xp(5, true), None);
    assert_eq!(progression.job_xp(5, false), Some(800));
    assert_eq!(progression.hero_xp(2), Some(15_000));
    // The penalty: free up to 3 levels above, then the steps, then `beyond`; below the monster, none.
    let penalty: Vec<u8> = (-2..=8).map(|above| progression.penalty_percent(above)).collect();
    assert_eq!(penalty, [100, 100, 100, 100, 100, 100, 80, 50, 20, 5, 5]);
    // The standing bands: up to 3, up to 6, the rest.
    let bands: Vec<u8> = [1, 3, 4, 6, 7, 200]
        .map(|level| progression.standing_percent(level))
        .into();
    assert_eq!(bands, [60, 60, 40, 40, 25, 25]);
    assert_eq!(
        progression.class_regen(Class::Mage).map(|regen| (regen.hp, regen.mp)),
        Some((25, 50))
    );
    assert_eq!(progression.rates().xp, 1);
    assert_eq!(progression.ai().wander_radius, 3);
}

/// A content without the server data loads: no placements, no drops, an empty progression.
#[test]
fn the_server_data_is_optional() {
    let content = synthetic();
    let mut changes = ChangeSet::new();
    for path in [
        "spawns/1.toml",
        "spawns/2.toml",
        "spawns/7.toml",
        "drops/maps.toml",
        "drops/monsters/00.toml",
        "progression.toml",
        "shops/1.toml",
        "shops/2.toml",
        "shops/7.toml",
        "recipes.toml",
    ] {
        changes.remove(path);
    }
    let bare = content::prepare(&content, changes).unwrap();
    let diff = bare.diff();
    assert_eq!(
        diff.parts().collect::<Vec<_>>(),
        [
            ContentPart::Spawns,
            ContentPart::Drops,
            ContentPart::Progression,
            ContentPart::Shops,
            ContentPart::Recipes
        ]
    );
    let bare = bare.content();
    assert!(bare.spawns().is_empty() && bare.drops().is_empty() && bare.map_drops().all().is_empty());
    assert!(!bare.progression().is_present());
    assert_eq!(bare.progression().level_xp(1), None);
}

/// D80's validation: the map, the cell and the vnum of each placement, its ID once per kind across every file; each
/// refusal names the file, the line and the field.
#[test]
fn placements_stand_on_walkable_cells_of_maps_that_exist() {
    let content = synthetic();
    let at = |path: &str, line, field, reason| (path.to_owned(), Some(line), Some(field), reason);
    // A wall of the field (the drawing's row 3 from x 6 to 11).
    assert_eq!(
        refused(&content, "spawns/2.toml", "x = 12\ny = 3", "x = 8\ny = 3"),
        [at(
            "spawns/2.toml",
            17,
            "x",
            Reason::NotWalkable {
                map: MapId::new(2),
                cell: CellPos::new(8, 3)
            }
        )]
    );
    assert_eq!(
        refused(&content, "spawns/2.toml", "x = 15\ny = 8", "x = 32\ny = 8"),
        [at(
            "spawns/2.toml",
            4,
            "x",
            Reason::OutsideGrid {
                map: MapId::new(2),
                cell: CellPos::new(32, 8)
            }
        )]
    );
    assert_eq!(
        refused(&content, "spawns/2.toml", "vnum = 1\nx = 15", "vnum = 77\nx = 15"),
        [at(
            "spawns/2.toml",
            4,
            "vnum",
            Reason::Unknown {
                kind: ContentKind::Monster,
                id: 77
            }
        )]
    );
    assert_eq!(
        refused(&content, "spawns/2.toml", "id = 2\nvnum = 1", "id = 1\nvnum = 1"),
        [at(
            "spawns/2.toml",
            10,
            "id",
            Reason::DuplicateSpawn(SpawnId::monster(1))
        )]
    );
    // An NPC's number may be a monster's; another file's NPC's may not.
    // (The field's shop names its NPC: it moves with it.)
    let mut changes = ChangeSet::new();
    for (path, from, to) in [
        ("spawns/2.toml", "[[npc]]\nid = 2", "[[npc]]\nid = 3"),
        ("shops/2.toml", "npc = 2", "npc = 3"),
    ] {
        let text = String::from_utf8(content.source().file(path).unwrap().to_vec()).unwrap();
        changes.write(path, text.replacen(from, to, 1).into_bytes());
    }
    assert!(content::prepare(&content, changes).is_ok());
    assert_eq!(
        refused(&content, "spawns/2.toml", "[[npc]]\nid = 2", "[[npc]]\nid = 3"),
        [(
            "shops/2.toml".to_owned(),
            None,
            Some("shop.npc"),
            Reason::Unknown {
                kind: ContentKind::Spawn,
                id: 2
            }
        )]
    );
    assert_eq!(
        refused(&content, "spawns/2.toml", "[[npc]]\nid = 2", "[[npc]]\nid = 1"),
        [at("spawns/2.toml", 25, "id", Reason::DuplicateSpawn(SpawnId::npc(1)))]
    );
    assert_eq!(
        refused(&content, "spawns/2.toml", "dir = 4", "dir = 8"),
        [at(
            "spawns/2.toml",
            10,
            "dir",
            Reason::OutOfRange {
                value: 8,
                least: 0,
                most: 7
            }
        )]
    );
    assert_eq!(
        refused(&content, "spawns/2.toml", "respawn = 50", "respawn = 0"),
        [at("spawns/2.toml", 17, "respawn", Reason::Zero)]
    );
    // A monster has no dialog; an NPC no respawn.
    let field = refused(&content, "spawns/2.toml", "respawn = 50", "dialog = 50");
    assert!(
        matches!(&field[..], [(_, Some(_), None, Reason::Syntax(_))]),
        "{field:?}"
    );
    // A file of a map that does not exist, and a file name that is not a map's number.
    let file = "[[npc]]\nid = 9\nvnum = 2\nx = 1\ny = 1\n";
    assert_eq!(
        refused_files(&content, &[("spawns/9.toml", file)]),
        [(
            "spawns/9.toml".to_owned(),
            None,
            None,
            Reason::UnknownMap(MapId::new(9))
        )]
    );
    assert_eq!(
        refused_files(&content, &[("spawns/02.toml", file)]),
        [("spawns/02.toml".to_owned(), None, None, Reason::UnexpectedFile)]
    );
}

#[test]
fn drops_name_monsters_and_items_and_keep_their_unit() {
    let content = synthetic();
    let path = "drops/monsters/00.toml";
    let line = |field, reason| (path.to_owned(), Some(4), Some(field), reason);
    assert_eq!(
        refused(&content, path, "chance = 30000", "chance = 100001"),
        [line(
            "drops.chance",
            Reason::OutOfRange {
                value: 100_001,
                least: 1,
                most: 100_000
            }
        )]
    );
    assert_eq!(
        refused(&content, path, "amount = 2", "amount = 0"),
        [line("drops.amount", Reason::Zero)]
    );
    assert_eq!(
        refused(&content, path, "item = 20,", "item = 21,"),
        [line(
            "drops",
            Reason::Unknown {
                kind: ContentKind::Item,
                id: 21
            }
        )]
    );
    assert_eq!(
        refused(&content, path, "id = 1", "id = 3"),
        [line(
            "id",
            Reason::Unknown {
                kind: ContentKind::Monster,
                id: 3
            }
        )]
    );
    assert_eq!(
        refused(&content, path, "id = 1", "id = 1003"),
        [line(
            "id",
            Reason::WrongFile {
                id: 1003,
                file: "drops/monsters/01.toml".into()
            }
        )]
    );
    assert_eq!(
        refused(&content, path, "chance_in = 100000", "chance_in = 0"),
        [(path.to_owned(), None, Some("chance_in"), Reason::Zero)]
    );
    // A larger unit takes the same chance as a smaller share.
    let finer = edited(&content, path, "chance_in = 100000", "chance_in = 1000000").unwrap();
    assert_eq!(
        finer.content().drops().get(MonsterVnum::new(1)).unwrap().drops[0].chance_in,
        1_000_000
    );

    let maps = "drops/maps.toml";
    let at = |field, reason| (maps.to_owned(), None, Some(field), reason);
    assert_eq!(
        refused(&content, maps, "maps = [2, 4]", "maps = [2, 13]"),
        [at("drop.maps", Reason::UnknownMap(MapId::new(13)))]
    );
    assert_eq!(
        refused(&content, maps, "maps = [2, 4]", "maps = [4, 4]"),
        [at("drop.maps", Reason::MapList(2))]
    );
    assert_eq!(
        refused(&content, maps, "maps = [2]", "maps = []"),
        [at("drop.maps", Reason::MapList(1))]
    );
    assert_eq!(
        refused(&content, maps, "id = 2", "id = 1"),
        [at(
            "drop.id",
            Reason::Duplicate {
                kind: ContentKind::Drop,
                id: 1
            }
        )]
    );
    assert_eq!(
        refused(&content, maps, "item = 20", "item = 21"),
        [at(
            "drop.item",
            Reason::Unknown {
                kind: ContentKind::Item,
                id: 21
            }
        )]
    );
    // A folder other than `monsters/` in `drops/` is not content.
    assert_eq!(
        refused_files(&content, &[("drops/other/00.toml", "chance_in = 1\n")]),
        [("drops/other/00.toml".to_owned(), None, None, Reason::UnexpectedFile)]
    );
}

#[test]
fn progression_is_whole_and_in_range() {
    let content = synthetic();
    let path = "progression.toml";
    let at = |field, reason| (path.to_owned(), None, Some(field), reason);
    // A table shorter than its highest level needs.
    assert_eq!(
        refused(&content, path, "max_hero_level = 3", "max_hero_level = 4"),
        [at(
            "experience.hero",
            Reason::OutOfRange {
                value: 2,
                least: 3,
                most: 255
            }
        )]
    );
    assert_eq!(
        refused(&content, path, "steps = [80, 50, 20]", "steps = [80, 90, 20]"),
        [at(
            "experience.penalty.steps",
            Reason::OutOfRange {
                value: 90,
                least: 0,
                most: 80
            }
        )]
    );
    assert_eq!(
        refused(&content, path, "min_per_level = 4", "min_per_level = 10"),
        [at(
            "gold.min_per_level",
            Reason::OutOfRange {
                value: 10,
                least: 0,
                most: 9
            }
        )]
    );
    assert_eq!(
        refused(&content, path, "[rates]", "[rates]\ngold = 0"),
        [at(
            "rates.gold",
            Reason::OutOfRange {
                value: 0,
                least: 1,
                most: 65_535
            }
        )]
    );
    assert_eq!(
        refused(&content, path, "interval_ms = 2000", "interval_ms = 0"),
        [at("regeneration.interval_ms", Reason::Zero)]
    );
    assert_eq!(
        refused(&content, path, "class = \"mage\"", "class = \"archer\""),
        [
            at(
                "regeneration.class",
                Reason::Duplicate {
                    kind: ContentKind::Progression,
                    id: u32::from(Class::Archer.code())
                }
            ),
            at("regeneration.class", Reason::MissingClass(Class::Mage))
        ]
    );
    assert_eq!(
        refused(
            &content,
            path,
            "{ up_to_level = 6, percent = 40 }",
            "{ up_to_level = 2, percent = 40 }"
        ),
        [at(
            "regeneration.standing",
            Reason::OutOfRange {
                value: 2,
                least: 4,
                most: 255
            }
        )]
    );
    assert_eq!(
        refused(&content, path, "item = 1003", "item = 1004"),
        [at(
            "revive.item",
            Reason::Unknown {
                kind: ContentKind::Item,
                id: 1004
            }
        )]
    );
    assert_eq!(
        refused(&content, path, "owner_ms = 10000", "owner_ms = 70000"),
        [at(
            "ground.owner_ms",
            Reason::OutOfRange {
                value: 70_000,
                least: 0,
                most: 60_000
            }
        )]
    );
}

/// `format.md` §5: every AI value the server reads is checked to a range it supports, so the AI's timing arithmetic
/// never meets a value it cannot hold: `[ai]`'s timings are above 0 (`attention_ms` too) and below their limits, and a
/// monster's `ai` rows the AI reads are within theirs.
#[test]
fn ai_values_are_in_the_range_the_server_supports() {
    let content = synthetic();
    let path = "progression.toml";
    let at = |field, reason| (path.to_owned(), None, Some(field), reason);
    assert_eq!(
        refused(&content, path, "attention_ms = 10000", "attention_ms = 0"),
        [at("ai.attention_ms", Reason::Zero)]
    );
    assert_eq!(
        refused(&content, path, "idle_think_ms = 800", "idle_think_ms = 4000000000"),
        [at(
            "ai.idle_think_ms",
            Reason::OutOfRange {
                value: 4_000_000_000,
                least: 1,
                most: 60_000
            }
        )]
    );
    assert_eq!(
        refused(&content, path, "step_batch_percent = 50", "step_batch_percent = 101"),
        [at(
            "ai.step_batch_percent",
            Reason::OutOfRange {
                value: 101,
                least: 1,
                most: 100
            }
        )]
    );
    // A refused monster file takes its monsters out of the candidate: the placements and drops naming them are
    // refused too. Only the monster file's own problem is compared.
    let monsters = "monsters/00.toml";
    let row = |field, value, least, most| {
        vec![(
            monsters.to_owned(),
            Some(3),
            Some(field),
            Reason::OutOfRange { value, least, most },
        )]
    };
    let refused = |from: &str, to: &str| {
        let mut found = refused(&content, monsters, from, to);
        found.retain(|(file, ..)| file == monsters);
        found
    };
    assert_eq!(
        refused("basic_cast_time = 2", &format!("basic_cast_time = {}", i64::MAX)),
        row("ai.basic_cast_time", i64::MAX, 0, 600)
    );
    assert_eq!(
        refused("basic_hit_chance = 5", "basic_hit_chance = 6"),
        row("ai.basic_hit_chance", 6, 0, 5)
    );
    assert_eq!(
        refused("notice_range = 5", "notice_range = -1"),
        row("ai.notice_range", -1, 0, 1_000)
    );
    assert_eq!(
        refused("hostility = 1", "respawn_time = -5, hostility = 1"),
        row("ai.respawn_time", -5, 0, 864_000)
    );
}

/// An absent `drops/maps.toml` and an explicitly empty one hold the same (no map drop) and have one digest: a reload
/// that shares the absent table with the empty file's and a fresh load of the same files (a replay's) agree on the
/// content's digest, so a recording's content stamp is accepted.
#[test]
fn an_absent_and_an_empty_map_drops_file_have_one_digest() {
    let base = synthetic();
    let empty = "chance_in = 10000\n";
    let mut remove = ChangeSet::new();
    remove.remove("drops/maps.toml");
    let absent = content::prepare(&base, remove).unwrap();
    let mut write = ChangeSet::new();
    write.write("drops/maps.toml", empty.as_bytes().to_vec());
    // Live: the empty file over the absent one keeps the absent table (they are the same).
    let live = content::prepare(absent.content(), write.clone()).unwrap();
    // Fresh: the same files from a version that had map drops, so the empty table is built anew.
    let fresh = content::prepare(&base, write).unwrap();
    assert!(live.content().map_drops().all().is_empty() && fresh.content().map_drops().all().is_empty());
    assert_eq!(live.content().digest(), fresh.content().digest());
}

/// A placements file rewritten in other words holds the same placements: every file is the base's again, so the
/// table is the base's own (`shares`), and keeping the new version costs nothing for it.
#[test]
fn a_reworded_placements_file_keeps_the_base_table() {
    let content = synthetic();
    let reworded = edited(&content, "spawns/2.toml", "x = 15\ny = 8", "x = 15 # the same\ny = 8").unwrap();
    assert!(reworded.diff().is_empty());
    assert!(reworded.content().shares_table_with(&content, ContentKind::Spawn));
}

/// A one-map edit reads one file and shares every other map's placements (D58); the diff keys placements by ID across
/// files and touches the maps of the changed files.
#[test]
fn a_one_map_edit_changes_its_placements_and_shares_the_others() {
    let content = synthetic();
    let moved = edited(&content, "spawns/2.toml", "x = 15\ny = 8", "x = 16\ny = 8").unwrap();
    let diff = moved.diff();
    assert_eq!(diff.parts().collect::<Vec<_>>(), [ContentPart::Spawns]);
    assert_eq!(diff.spawns().changed(), [SpawnId::monster(1)]);
    assert_eq!(diff.maps(ContentPart::Spawns), Touched::Maps(&[MapId::new(2)]));
    assert_eq!(
        diff.to_string(),
        "spawns: added none; removed none; changed monster 1; on maps 2"
    );
    let (before, after) = (content.spawns(), moved.content().spawns());
    assert!(core::ptr::eq(
        before.on(MapId::new(1)).unwrap(),
        after.on(MapId::new(1)).unwrap()
    ));
    assert!(!core::ptr::eq(
        before.on(MapId::new(2)).unwrap(),
        after.on(MapId::new(2)).unwrap()
    ));

    // The town's NPC moved to the field's file: changed, on both maps (its shop, which names it on its own map, goes).
    let mut changes = ChangeSet::new();
    changes.remove("spawns/1.toml");
    changes.remove("shops/1.toml");
    let field = String::from_utf8(content.source().file("spawns/2.toml").unwrap().to_vec()).unwrap();
    changes.write(
        "spawns/2.toml",
        format!("{field}\n[[npc]]\nid = 1\nvnum = 2\nx = 3\ny = 3\ndir = 6\n").into_bytes(),
    );
    let across = content::prepare(&content, changes).unwrap();
    let diff = across.diff();
    assert_eq!(
        (diff.spawns().added(), diff.spawns().removed(), diff.spawns().changed()),
        (&[][..], &[][..], &[SpawnId::npc(1)][..])
    );
    assert_eq!(
        diff.maps(ContentPart::Spawns),
        Touched::Maps(&[MapId::new(1), MapId::new(2)])
    );

    // Drops and progression: their own parts.
    let chance = edited(&content, "drops/maps.toml", "chance = 50", "chance = 60").unwrap();
    assert_eq!(chance.diff().parts().collect::<Vec<_>>(), [ContentPart::Drops]);
    assert_eq!(chance.diff().map_drops().changed(), [2]);
    let list = edited(&content, "drops/monsters/00.toml", "chance = 5000", "chance = 6000").unwrap();
    assert_eq!(list.diff().drops().changed(), [MonsterVnum::new(1)]);
    let table = edited(&content, "progression.toml", "wander_radius = 3", "wander_radius = 4").unwrap();
    assert_eq!(table.diff().parts().collect::<Vec<_>>(), [ContentPart::Progression]);
    assert_eq!(table.diff().to_string(), "progression: changed");
    // A comment changes the file, not the definitions: the version shares the table.
    let comment = edited(&content, "progression.toml", "[ai]", "# timings\n[ai]").unwrap();
    assert!(comment.diff().is_empty());
    assert!(comment.content().shares_table_with(&content, ContentKind::Progression));
}

/// A placements file left as it was is not checked again (a one-portal reload checks no placement), but a change of
/// what it stands on is: its map's grid blocking its cell, or its monster removed, refuses the candidate.
#[test]
fn an_unchanged_placements_file_is_checked_again_when_its_grid_or_monsters_change() {
    let content = synthetic();
    // Monster 1's first placement stands on (15, 8) of the field (client map 2, 32 cells wide).
    let mut grid = content.source().file("grids/2.bin").unwrap().to_vec();
    grid[content::Grid::HEADER_LEN + 8 * 32 + 15] |= content::CellFlags::NOT_WALKABLE;
    let mut changes = ChangeSet::new();
    changes.write("grids/2.bin", grid);
    let refused = problems(&content::prepare(&content, changes).unwrap_err());
    assert_eq!(
        refused,
        [(
            "spawns/2.toml".to_owned(),
            Some(4),
            Some("x"),
            Reason::NotWalkable {
                map: MapId::new(2),
                cell: CellPos::new(15, 8)
            }
        )]
    );
    // Monster 2 (the NPC) removed: both placements of it are refused, in each map's file.
    let monsters = String::from_utf8(content.source().file("monsters/00.toml").unwrap().to_vec()).unwrap();
    let cut = monsters.rfind("[[monster]]").unwrap();
    let mut changes = ChangeSet::new();
    changes.write("monsters/00.toml", monsters.as_bytes()[..cut].to_vec());
    let refused = problems(&content::prepare(&content, changes).unwrap_err());
    let vnums: Vec<_> = refused
        .iter()
        .filter(|problem| {
            problem.3
                == Reason::Unknown {
                    kind: ContentKind::Monster,
                    id: 2,
                }
        })
        .map(|problem| problem.0.as_str())
        .collect();
    assert_eq!(
        vnums,
        [
            "spawns/1.toml",
            "spawns/2.toml",
            "spawns/7.toml",
            "spawns/7.toml",
            "spawns/7.toml"
        ]
    );
}

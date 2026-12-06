//! `importer reference-data` on reference data written here (`docs/spec/content/import.md` §15): placements and map
//! drops into the synthetic content, what is left out and why, and the comparison of the monsters' drop lists.

use crate::support::{Scratch, changed, snapshot};
use ids::{MapId, SpawnId};
use importer::cli::run;
use importer::reference::{self, Files};
use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;

fn synthetic() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../synthetic-content"))
}

/// A reference folder: placements on the town (1) and the field (2), one on a map the content lacks (9); two monster
/// definitions with drops; the map drops.
fn reference(scratch: &Scratch) {
    // Map 1 comes first: its placement 10 keeps its number; the field's 10 gets the next above the highest.
    scratch.write(
        "ref/systems/map_monster_placement/map_1_monsters.yaml",
        "map_id: 1\nmonsters:\n- map_monster_id: 10\n  vnum: 1\n  map_x: 5\n  map_y: 1\n",
    );
    scratch.write(
        "ref/systems/map_monster_placement/map_2_monsters.yaml",
        "map_id: 2\nmonsters:\n- map_monster_id: 10\n  vnum: 1\n  map_x: 15\n  map_y: 8\n- map_monster_id: 11\n  vnum: \
         1\n  map_x: 20\n  map_y: 15\n  position: 4\n  can_move: false\n- map_monster_id: 12\n  vnum: 1\n  map_x: 8\n  \
         map_y: 3\n- map_monster_id: 13\n  vnum: 77\n  map_x: 16\n  map_y: 8\n- map_monster_id: 14\n  map_x: 16\n  \
         map_y: 9\n",
    );
    scratch.write(
        "ref/systems/map_monster_placement/map_9_monsters.yaml",
        "map_id: 9\nmonsters:\n- map_monster_id: 20\n  vnum: 1\n  map_x: 1\n  map_y: 1\n",
    );
    scratch.write(
        "ref/systems/map_npc_placement/map_1_npc.yaml",
        "# shops are converted later\nmap_id: 1\nnpcs:\n- map_npc_id: 1\n  vnum: 2\n  pos_x: 20\n  pos_y: 2\n  \
         direction_facing: 6\n  dialog_id: 0\n  effect_vnum: 5\n  can_attack: true\n  item_shop:\n    shop_type: 3\n",
    );
    scratch.write(
        "ref/definitions/monsters/1.yaml",
        "id: 1\nname_key: zts1e\nbehaviour:\n  - can_be_caught\ndrops:\n  - item: 30\n    chance: 30000\n    amount: \
         2\n  - {}\n  - item: 20\n    chance: 6000\n    amount: 1\nweapon_level: 3\n",
    );
    scratch.write(
        "ref/definitions/monsters/2.yaml",
        "id: 2\ndrops:\n  - item: 1001\n    chance: 100\n    amount: 1\n",
    );
    tables(scratch);
    scratch.write(
        "ref/systems/global_drops/global_drops.yaml",
        "##\n# How map drops work\n##\n\ndrops:\n- chance: 1500  # 15%\n  item_vnum: 30\n  quantity: 1\n  map_ids:\n    \
         [2, 4,  # field, safe room\n     13]  # not in the content\n\n- chance: 50\n  item_vnum: 9999\n  quantity: \
         1\n  map_ids: [2]\n",
    );
}

/// The reference data's specialist and companion lists (`importer::tables`): wings 1 (cards 21 and 99, which the
/// content lacks) and 3 (card 99 only); pet 40 (card 21) and pet 77 (no monster); partner morph 5 (buff 4, attack
/// 4010) and morph 6 (a name only); the seven ranks; the mate savers 1082 and 9999 (the content lacks it).
fn tables(scratch: &Scratch) {
    scratch.write(
        "ref/systems/game_min_max_configuration.yaml",
        "max_level: 110\nmax_mate_level: 9\nmax_sp_level: 9\nmax_sp_base_points: 2000\nmax_sp_additional_points: \
         9000\nmax_mate_loyalty: 900\n",
    );
    scratch.write(
        "ref/systems/sp_wing_info.yaml",
        "# wings\n1: # Angel\n  buffs:\n  - buff_id: 21\n    is_permanent: true\n  - buff_id: 99\n    is_permanent: \
         true\n3:\n  buffs:\n  - buff_id: 99\n    is_permanent: true\n",
    );
    scratch.write(
        "ref/systems/mates_buffs.yaml",
        "- pet_vnum: 40 # a pet\n  buff_ids:\n  - 21\n- pet_vnum: 77\n  buff_ids:\n  - 21\n",
    );
    scratch.write(
        "ref/systems/sp_partner.yaml",
        "- morph_id: 5\n  name: PSP_ONE\n  buff_id: 4\n- morph_id: 6\n  name: PSP_TWO\n",
    );
    scratch.write(
        "ref/systems/partner_specialist_basic_configuration.yaml",
        "- morph_id: 5\n  attack: 4010\n",
    );
    scratch.write(
        "ref/systems/partner_specialist_skill_roll_configuration.yaml",
        "- chance: 11\n  skill_rank: 1\n- chance: 15\n  skill_rank: 2\n- chance: 30\n  skill_rank: 3\n- chance: 20\n  \
         skill_rank: 4\n- chance: 10\n  skill_rank: 5\n- chance: 5\n  skill_rank: 6\n- chance: 3\n  skill_rank: 7\n",
    );
    scratch.write(
        "ref/systems/game_revival_configuration.yaml",
        "player_revival_configuration:\n  revival_dialog_delay: 00:00:02\nmate_revival_configuration:\n  \
         mate_instant_revival_penalization_saver:\n  - 9999\n  - 1082\n  mate_instant_revival_penalization_saver_amount: \
         1\n  partner_instant_revival_penalization_saver:\n  - 1082\n  partner_instant_revival_penalization_saver_amount: \
         1\n  delayed_revival_delay: 00:03:00\n  delayed_revival_penalization_saver: 1083\n  \
         delayed_revival_penalization_saver_amount: 5\n  loyalty_death_penalization_amount: 50\n",
    );
}

/// The synthetic content in `content/`, without its shops: they stand on NPC placements the conversion replaces.
fn synthetic_content(scratch: &Scratch) {
    scratch.copy(synthetic(), "content");
    std::fs::remove_dir_all(scratch.path("content/shops")).unwrap();
}

/// The reference folder of a scratch directory.
struct Folder<'a>(&'a Scratch);

impl Files for Folder<'_> {
    fn list(&self, folder: &str) -> Result<Vec<String>, String> {
        let Ok(entries) = std::fs::read_dir(self.0.path(&format!("ref/{folder}"))) else {
            return Ok(Vec::new());
        };
        let mut names: Vec<String> = entries
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        Ok(names)
    }

    fn read(&self, relative: &str) -> Result<String, String> {
        std::fs::read_to_string(self.0.path(&format!("ref/{relative}"))).map_err(|error| error.to_string())
    }
}

#[test]
fn placements_and_map_drops_become_content_the_server_loads() {
    let scratch = Scratch::new("reference-data");
    reference(&scratch);
    synthetic_content(&scratch);
    let before = snapshot(&scratch.path("content"));
    let args: Vec<OsString> = vec![
        "reference-data".into(),
        scratch.path("ref").into(),
        scratch.path("content").into(),
    ];
    assert_eq!(run(&args), ExitCode::SUCCESS);
    let content = content::load(&scratch.path("content")).unwrap_or_else(|refused| panic!("{refused}"));
    // Only the placements, the map drops and the two tables are replaced: the monsters' own drop lists are the
    // client's.
    assert_eq!(
        changed(&before, &snapshot(&scratch.path("content"))),
        [
            "companions.toml",
            "drops/maps.toml",
            "spawns/1.toml",
            "spawns/2.toml",
            "specialists.toml"
        ]
    );

    let town = content.spawns().on(MapId::new(1)).unwrap();
    let monster = &town.monsters()[0];
    // No position or can_move written: the reference's defaults, direction 2, moving.
    assert_eq!(
        (monster.id, monster.dir, monster.moves),
        (SpawnId::monster(10), 2, true)
    );
    let npc = &town.npcs()[0];
    assert_eq!((npc.id, npc.dir, npc.moves), (SpawnId::npc(1), 6, false));
    // A dialog of 0 is none.
    assert_eq!((npc.npc.dialog, npc.npc.effect), (None, Some(5)));
    let field = content.spawns().on(MapId::new(2)).unwrap();
    let ids: Vec<_> = field.monsters().iter().map(|spawn| spawn.id).collect();
    assert_eq!(ids, [SpawnId::monster(11), SpawnId::monster(12)]);
    let renumbered = content.spawns().get(SpawnId::monster(12)).unwrap().1;
    assert_eq!((renumbered.cell.x, renumbered.cell.y), (15, 8));
    let still = content.spawns().get(SpawnId::monster(11)).unwrap().1;
    assert_eq!((still.dir, still.moves), (4, false));
    assert!(field.npcs().is_empty(), "the folder is replaced whole");

    let drops = content.map_drops().all();
    assert_eq!(drops.len(), 1);
    assert_eq!(
        (
            drops[0].id,
            drops[0].drop.chance,
            drops[0].drop.chance_in,
            &drops[0].maps[..]
        ),
        (1, 1500, 10_000, &[MapId::new(2), MapId::new(4)][..])
    );
}

#[test]
fn the_report_lists_what_is_left_out_and_compares_the_drop_lists() {
    let scratch = Scratch::new("reference-report");
    reference(&scratch);
    let content = content::load(synthetic()).unwrap();
    let converted = reference::convert(&Folder(&scratch), &content).unwrap();
    let report = converted.report;
    let lines: Vec<&str> = report.lines().collect();
    assert_eq!(lines[0], "placements: 3 monsters and 1 npcs on 2 maps");
    assert_eq!(lines[1], "map drops: 1 (chance in 10000)");
    // Monster 1: the ring the same, the hat at another chance; monster 2's list is the reference's only.
    assert_eq!(
        lines[2],
        "the reference's monster drop lists against the client's (information: the client's are the content's): \
         monsters with a list in both 1, only the reference 1, only the client 0, equal lists 0; drops the same 1, \
         only in the reference 1, only in the client 0, another chance 1, another amount 0"
    );
    for expected in [
        "left out, map drop maps: the map is not in the content (1)",
        "  drop 1: map 13",
        "left out, map drops: the item is not in the content (1)",
        "left out, monster placements: a field is missing (1)",
        "left out, monster placements: the map is not in the content (1)",
        "left out, monster placements: the vnum is not a monster of the content (1)",
        "left out, monster placements: the cell is blocked (1)",
        "  map_2_monsters.yaml: id 12, vnum 1, at 8, 3",
        "renumbered, monster placements: the number was an earlier map's placement's (1)",
        "  map_2_monsters.yaml: id 10, vnum 1, at 15, 8: now 12",
        "not converted, npc placements: can_attack (1)",
        "not converted, npc placements: item_shop (1)",
    ] {
        assert!(lines.contains(&expected), "{expected:?} in\n{report}");
    }
}

/// A file the reader refuses names its line, and nothing is written.
#[test]
fn a_file_the_reader_refuses_writes_nothing() {
    let scratch = Scratch::new("reference-refused");
    reference(&scratch);
    scratch.write(
        "ref/systems/global_drops/global_drops.yaml",
        "drops:\n- chance: 1\n  map_ids: [2,\n",
    );
    let content = content::load(synthetic()).unwrap();
    let errors = reference::convert(&Folder(&scratch), &content).unwrap_err();
    assert_eq!(
        errors,
        ["systems/global_drops/global_drops.yaml: line 3: a flow sequence without its `]`"]
    );
}

/// A source folder that is missing, mistyped or lacks a required input is refused before anything is staged: the
/// command fails and the content is left as it was (an empty import would replace `spawns/` and empty the map drops).
#[test]
fn a_missing_or_incomplete_source_replaces_nothing() {
    let scratch = Scratch::new("reference-missing");
    synthetic_content(&scratch);
    let before = snapshot(&scratch.path("content"));
    let run_on = |source: &str| {
        let args: Vec<OsString> = vec![
            "reference-data".into(),
            scratch.path(source).into(),
            scratch.path("content").into(),
        ];
        run(&args)
    };
    assert_eq!(run_on("no-such-folder"), ExitCode::FAILURE);
    assert!(changed(&before, &snapshot(&scratch.path("content"))).is_empty());

    // A folder that exists but lacks the map drops: refused too, naming what is missing.
    reference(&scratch);
    std::fs::remove_dir_all(scratch.path("ref/systems/global_drops")).unwrap();
    assert_eq!(run_on("ref"), ExitCode::FAILURE);
    assert!(changed(&before, &snapshot(&scratch.path("content"))).is_empty());
    let content = content::load(synthetic()).unwrap();
    let errors = reference::convert(&Folder(&scratch), &content).unwrap_err();
    assert_eq!(
        errors,
        ["systems/global_drops: missing or without a .yaml or .yml file (is the folder the reference content's root?)"]
    );
}

/// A source file with a misspelled or missing key, or a list of the wrong shape, is refused with its path and the key:
/// read as empty, it would replace the placements or the map drops with less (PR #13, B1). The command fails and the
/// content is left as it was.
#[test]
fn a_misspelled_key_or_a_wrong_shape_replaces_nothing() {
    const DROPS: &str = "systems/global_drops/global_drops.yaml";
    const FIELD: &str = "systems/map_monster_placement/map_2_monsters.yaml";
    const MONSTER: &str = "definitions/monsters/2.yaml";
    let cases: [(&str, &str, &str); 11] = [
        (DROPS, "drop:\n- chance: 1\n", "unknown key `drop` (expected drops)"),
        (DROPS, "# nothing\n", "no `drops` list"),
        (DROPS, "drops: {}\n", "`drops` is not a list"),
        (DROPS, "drops: []\n", "`drops` is an empty list"),
        (DROPS, "drops:\n- 30\n", "`drops` item 1 is not a mapping"),
        (
            DROPS,
            "drops:\n- chance: 1\n  item_vnum: 30\n  map_id: [2]\n  quantity: 1\n",
            "drop 1 has no `map_ids`",
        ),
        (
            FIELD,
            "map_id: 2\nmonster:\n- map_monster_id: 10\n",
            "unknown key `monster` (expected map_id, monsters)",
        ),
        (FIELD, "map_id: 2\nmonsters: 3\n", "`monsters` is not a list"),
        (FIELD, "map_id: 2\nmonsters:\n", "`monsters` is an empty list"),
        (FIELD, "monsters:\n- map_monster_id: 10\n", "no `map_id`"),
        (MONSTER, "id: 2\ndrops: {}\n", "`drops` is not a list"),
    ];
    let content = content::load(synthetic()).unwrap();
    for (file, text, error) in cases {
        let scratch = Scratch::new("reference-shape");
        reference(&scratch);
        scratch.write(&format!("ref/{file}"), text);
        let errors = reference::convert(&Folder(&scratch), &content).unwrap_err();
        assert_eq!(errors, [format!("{file}: {error}")], "{text:?}");
    }

    let scratch = Scratch::new("reference-shape-cli");
    reference(&scratch);
    synthetic_content(&scratch);
    let before = snapshot(&scratch.path("content"));
    scratch.write(&format!("ref/{DROPS}"), "drops: {}\n");
    let args: Vec<OsString> = vec![
        "reference-data".into(),
        scratch.path("ref").into(),
        scratch.path("content").into(),
    ];
    assert_eq!(run(&args), ExitCode::FAILURE);
    assert!(changed(&before, &snapshot(&scratch.path("content"))).is_empty());
}

/// Every reader takes the extensions the preflight takes, `.yaml` and `.yml` (PR #13, B2): map drops in a `.yml` file
/// are converted, not dropped after the preflight let them through. A folder with no YAML file is refused.
#[test]
fn yml_files_are_read_as_yaml_files_are() {
    let scratch = Scratch::new("reference-yml");
    reference(&scratch);
    for (from, to) in [
        (
            "systems/global_drops/global_drops.yaml",
            "systems/global_drops/global_drops.yml",
        ),
        ("definitions/monsters/2.yaml", "definitions/monsters/2.yml"),
    ] {
        std::fs::rename(scratch.path(&format!("ref/{from}")), scratch.path(&format!("ref/{to}"))).unwrap();
    }
    let content = content::load(synthetic()).unwrap();
    let converted = reference::convert(&Folder(&scratch), &content).unwrap();
    let lines: Vec<&str> = converted.report.lines().collect();
    assert_eq!(lines[1], "map drops: 1 (chance in 10000)");
    assert!(lines[2].contains("only the reference 1"), "{}", lines[2]);

    std::fs::rename(
        scratch.path("ref/systems/global_drops/global_drops.yml"),
        scratch.path("ref/systems/global_drops/global_drops.txt"),
    )
    .unwrap();
    let errors = reference::convert(&Folder(&scratch), &content).unwrap_err();
    assert_eq!(
        errors,
        ["systems/global_drops: missing or without a .yaml or .yml file (is the folder the reference content's root?)"]
    );
}

/// The specialist and companion lists replace their sections of the destination's tables; the hand-written sections
/// stay; what the content lacks is left out and listed (`docs/spec/content/import.md` §17).
#[test]
fn the_specialist_and_companion_lists_fill_their_sections() {
    let scratch = Scratch::new("reference-tables");
    reference(&scratch);
    synthetic_content(&scratch);
    let loaded = content::load(&scratch.path("content")).unwrap();
    let converted = reference::convert(&Folder(&scratch), &loaded).unwrap();
    let report = &converted.report;
    for line in [
        "specialists: pools 2000 and 9000, card level 9, 1 wings designs",
        "companions: level 9, loyalty 900, 7 ranks, 1 partner cards, 1 pets with buffs, savers [1082] and [1082]",
        "left out, wings cards the content lacks (2)",
        "  design 1: card 99",
        "left out, wings designs without a card (1)",
        "left out, pets the content lacks (1)",
        "left out, savers the content lacks (1)",
        "  mate_instant_revival_penalization_saver: item 9999",
    ] {
        assert!(report.lines().any(|row| row == line), "{line:?} in:\n{report}");
    }
    let args: Vec<OsString> = vec![
        "reference-data".into(),
        scratch.path("ref").into(),
        scratch.path("content").into(),
    ];
    assert_eq!(run(&args), ExitCode::SUCCESS);
    let content = content::load(&scratch.path("content")).unwrap();
    let specialists = content.specialists();
    assert_eq!(specialists.points().max_normal, 2_000);
    assert_eq!(specialists.experience().max_level, 9);
    assert_eq!(specialists.wings(1).collect::<Vec<_>>(), [ids::CardId::new(21)]);
    // A hand-written section is kept.
    assert_eq!(specialists.transform().cooldown_ms, 10_000);
    let companions = content.companions();
    assert_eq!(companions.limits().max_loyalty, 900);
    assert_eq!(
        companions
            .rank(1)
            .map(|rank| (rank.chance, rank.scale.ten_thousandths())),
        Some((11, 3_000))
    );
    let card = companions.partner_card(5).unwrap();
    assert_eq!((card.buff, card.attack_effect), (Some(4), Some(4010)));
    assert!(companions.partner_card(6).is_none());
    assert_eq!(companions.revival().delayed_saver_amount, 5);
    assert_eq!(companions.revival().delayed_delay_ms, 180_000);
    assert_eq!(companions.revival().pet_savers, [1082]);
    assert_eq!(companions.regeneration().sitting, 50);
}

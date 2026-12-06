//! `importer upgrades` on a reference configuration written here (`docs/spec/content/import.md` §10), and its YAML
//! reader.

use crate::support::{Scratch, changed, snapshot};
use content::ShellKind;
use ids::{CellonOptionId, ItemVnum, RuneId, ShellOptionId};
use importer::cli::run;
use importer::upgrades::shell_text;
use importer::upgrades::yaml::{Node, parse};
use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;

fn synthetic() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../synthetic-content"))
}

fn scalar(text: &str) -> Node {
    Node::Scalar(text.to_owned())
}

#[test]
fn the_yaml_reader_takes_nested_blocks_items_that_start_mappings_and_flow_lists() {
    let text = "\u{feff}# a comment\nmax: 5  # trailing\noptions:\n- cellon_level: 1\n  price: 700\n  options:\n  - type: \
                Hp\n    range:\n      minimum: 30\n      maximum: 100\nlist: [1, 2, 'three']\nempty: []\nnone:\n";
    let node = parse(text).unwrap();
    assert_eq!(node.get("max"), Some(&scalar("5")));
    let level = &node.get("options").unwrap().items()[0];
    assert_eq!(level.get("price").and_then(Node::int), Some(700));
    let option = &level.get("options").unwrap().items()[0];
    assert_eq!(option.get("type"), Some(&scalar("Hp")));
    assert_eq!(
        option.get("range").unwrap().get("maximum").and_then(Node::int),
        Some(100)
    );
    assert_eq!(
        node.get("list"),
        Some(&Node::Seq(vec![scalar("1"), scalar("2"), scalar("three")]))
    );
    assert_eq!(node.get("empty"), Some(&Node::Seq(Vec::new())));
    assert_eq!(node.get("none"), Some(&scalar("")));
    // A top-level sequence, items of scalars and of nested blocks.
    let node = parse("- a\n-\n  - b\n").unwrap();
    assert_eq!(node, Node::Seq(vec![scalar("a"), Node::Seq(vec![scalar("b")])]));
    // The reference data's map drops: a flow sequence over several lines with comments, on the line after its key, and
    // an empty mapping for an empty drop slot.
    let node = parse("drops:\n- chance: 15 # %\n  map_ids:\n    [3, 4,  # plains\n     5]  # more\n  next: 1\n- {}\n")
        .unwrap();
    let drops = node.get("drops").unwrap().items();
    assert_eq!(
        drops[0].get("map_ids"),
        Some(&Node::Seq(vec![scalar("3"), scalar("4"), scalar("5")]))
    );
    assert_eq!(drops[0].get("next"), Some(&scalar("1")));
    assert_eq!(drops[1], Node::Map(Vec::new()));
}

#[test]
fn the_yaml_reader_refuses_what_it_does_not_read_at_its_line() {
    assert_eq!(parse("a: 1\n\tb: 2\n").unwrap_err().line, 2);
    assert_eq!(parse("a: &anchor 1\n").unwrap_err().line, 1);
    assert_eq!(parse("a: {b: 1}\n").unwrap_err().line, 1);
    assert_eq!(parse("a: [1,\n  2\nb: 3\n").unwrap_err().line, 1);
    assert_eq!(parse("a: 1\na: 2\n").unwrap_err().line, 2);
    assert_eq!(parse("a: 1\nplain words\n").unwrap_err().line, 2);
    assert_eq!(parse("a: |\n  text\n").unwrap_err().line, 1);
}

#[test]
fn shell_option_codes_name_the_clients_constant_strings_in_order() {
    assert_eq!(shell_text(1), Some(2827));
    assert_eq!(shell_text(48), Some(2874));
    assert_eq!(shell_text(51), Some(2875));
    assert_eq!(shell_text(92), Some(2916));
    assert_eq!((shell_text(0), shell_text(49), shell_text(93)), (None, None, None));
}

/// A reference configuration folder: two weapon options and one armour option, their categories (one option without a
/// range at its category's grade), full shells of rarity 1 and 2 (an optional line), weapon and armour runes with a
/// power each, three carving steps, two cellon options (one from level 2), two tattoo designs.
fn reference(scratch: &Scratch) {
    scratch.write(
        "systems/shell_option_type_configuration.yaml",
        "# values for a level-100 shell\n- id: DamageImproved # 1\n  c_range_values: [11, 17]\n  b_range_values: \
         [21, 29]\n  a_range_values: []\n  s_range_values: []\n- id: DamageIncreasedPlant # 9\n  c_range_values: [3, \
         5]\n  b_range_values: []\n  a_range_values: []\n  s_range_values: []\n- id: CloseDefence # 51\n  \
         c_range_values: [13, 19]\n  b_range_values: []\n  a_range_values: []\n  s_range_values: []\n",
    );
    scratch.write(
        "systems/shell_categories_config.yaml",
        "- effect_category: CNormalWeapon\n  possible_effects:\n  - DamageImproved\n  - DamageIncreasedPlant\n- \
         effect_category: BNormalWeapon\n  possible_effects:\n  - DamageImproved\n  - DamageIncreasedPlant\n- \
         effect_category: CNormalArmor\n  possible_effects:\n  - CloseDefence\n",
    );
    scratch.write(
        "systems/shell_level_effect_configuration.yaml",
        "- shell_type: FullShellWeapon\n  rarities:\n  - rarity: 1\n    possible_effects:\n    - effect_category: \
         CNormalWeapon\n      is_random: false\n  - rarity: 2\n    possible_effects:\n    - effect_category: \
         CNormalWeapon\n      is_random: false\n    - effect_category: BNORMALWeapon\n      is_random: true\n- \
         shell_type: FullShellArmor\n  rarities:\n  - rarity: 1\n    possible_effects:\n    - effect_category: \
         CNormalArmor\n      is_random: false\n",
    );
    let rune = |kind: u8, sub: u8, extra: &str, values: &[(i32, Option<i32>)]| {
        let mut text = format!("- bcard_type: {kind}\n  sub_type: {sub}\n{extra}  values:\n");
        for (tier, (value, secondary)) in (1..).zip(values) {
            text.push_str(&format!("  - upgrade: {tier}\n    value: {value}\n"));
            if let Some(secondary) = secondary {
                text.push_str(&format!("    secondary_value: {secondary}\n"));
            }
        }
        text
    };
    scratch.write(
        "systems/carve_rune/carve_rune_weapon_bonus_configuration.yaml",
        format!(
            "max_bonus_count: 5\nmax_buff_count: 2\ncarve_rune_effects:\n{}{}{}",
            rune(3, 0, "", &[(7, None), (13, None)]),
            rune(4, 3, "  exception_type: 2  # OnlyWand\n", &[(1, None), (3, None)]),
            rune(105, 0, "  level_multiplier: 18\n", &[(1, None), (2, None)]),
        ),
    );
    scratch.write(
        "systems/carve_rune/carve_rune_armor_bonus_configuration.yaml",
        format!(
            "max_bonus_count: 3\nmax_buff_count: 2\ncarve_rune_effects:\n{}{}",
            rune(9, 0, "", &[(10, None), (20, None)]),
            rune(116, 0, "", &[(2, Some(1)), (1, Some(2))]),
        ),
    );
    for side in ["weapon", "armor"] {
        scratch.write(
            &format!("systems/carve_rune/carve_rune_{side}_upgrade_configuration.yaml"),
            "item_level_minimum: 80\nupgrades:\n- upgrade: 0\n  gold: 1\n- upgrade: 1\n  gold: 2\n- upgrade: 2\n  gold: \
             3\n",
        );
    }
    scratch.write(
        "systems/cellon_configuration.yaml",
        "options:\n## LEVEL 1\n- cellon_level: 1\n  price: 500\n  options:\n  - type: Hp\n    range:\n      minimum: \
         12\n      maximum: 40\n- cellon_level: 2\n  price: 900\n  options:\n  - type: Hp\n    range:\n      \
         minimum: 44\n      maximum: 70\n  - type: MpConsumption\n    range:\n      minimum: 2\n      maximum: 6\n",
    );
    scratch.write(
        "systems/tattoo/tattoo_books_configuration.yaml",
        "- book_vnum: 900  # Pattern\n  skills: [700, 701]\n- book_vnum: 901\n  skills: [702]\n",
    );
}

#[test]
fn the_reference_configuration_becomes_upgrade_files_the_server_loads() {
    let scratch = Scratch::new("upgrades");
    reference(&scratch);
    scratch.copy(synthetic(), "content");
    let texts = scratch.path("content/texts/uk/client.txt");
    let mut client = std::fs::read_to_string(&texts).unwrap();
    for key in [484, 2315, 2827, 2835, 2875] {
        client.push_str(&format!("{key}\tA text %s\n"));
    }
    std::fs::write(&texts, client).unwrap();
    let args: Vec<OsString> = vec![
        "upgrades".into(),
        scratch.path("systems").into(),
        scratch.path("content").into(),
    ];
    assert_eq!(run(&args), ExitCode::SUCCESS);
    let content = content::load(&scratch.path("content")).unwrap_or_else(|refused| panic!("{refused}"));

    let shells = content.shells();
    assert_eq!(shells.options().len(), 3);
    let damage = shells.option(ShellOptionId::new(1)).unwrap();
    assert_eq!(
        (damage.text, damage.range(content::ShellGrade::B)),
        (2827, Some([21, 29]))
    );
    // The plant option has no B range: left out of the B category.
    let names: Vec<(&str, usize)> = shells
        .categories()
        .iter()
        .map(|category| (&*category.name, category.options.len()))
        .collect();
    assert_eq!(
        names,
        [("c_normal_weapon", 2), ("b_normal_weapon", 1), ("c_normal_armor", 1)]
    );
    let draw = shells.draw(ShellKind::Full, false, 2).unwrap();
    assert_eq!((draw.lines.len(), &*draw.chances), (2, [100, 50].as_slice()));
    assert_eq!(
        &*shells.draw(ShellKind::Full, true, 1).unwrap().chances,
        [100].as_slice()
    );

    let runes = content.runes();
    assert_eq!(
        (
            runes.limits(false).lines,
            runes.limits(true).lines,
            runes.limits(true).powers
        ),
        (5, 3, 2)
    );
    let levels: Vec<(u8, bool)> = runes.levels().iter().map(|level| (level.level, level.power)).collect();
    assert_eq!(levels, [(1, false), (2, false), (3, true)]);
    let attack = runes.rune(RuneId::new(1)).unwrap();
    assert_eq!((attack.armor, attack.power, attack.wand), (false, false, None));
    assert_eq!(attack.at_tier(2).unwrap().raw.first, 13);
    assert_eq!(runes.rune(RuneId::new(2)).unwrap().wand, Some(true));
    // A weapon power: its chance is its tier, its card the stored value.
    let weapon_power = runes.rune(RuneId::new(3)).unwrap();
    assert!(weapon_power.power);
    let tier2 = weapon_power.at_tier(2).unwrap().raw;
    assert_eq!((tier2.first, tier2.second), (2, 2));
    // An armour power: its chance is the secondary value.
    let armor_power = runes.rune(RuneId::new(5)).unwrap();
    assert_eq!(
        (armor_power.armor, armor_power.at_tier(1).unwrap().raw.first),
        (true, 1)
    );

    let cellons = content.cellons();
    let hp = cellons.option(CellonOptionId::new(0)).unwrap();
    assert_eq!((hp.text, hp.range(2)), (484, Some([44, 70])));
    let mp_cost = cellons.option(CellonOptionId::new(4)).unwrap();
    assert_eq!((mp_cost.text, mp_cost.from_level, mp_cost.range(1)), (2315, 2, None));

    let design = content.tattoos().design(ItemVnum::new(900)).unwrap();
    assert_eq!((design.cast, design.skills.len()), (17, 2));
}

#[test]
fn a_configuration_the_converter_cannot_read_writes_nothing() {
    let scratch = Scratch::new("upgrades-bad");
    reference(&scratch);
    scratch.write(
        "systems/shell_option_type_configuration.yaml",
        "- id: DamageImproved\n  c_range_values: [11, 17]\n",
    );
    scratch.copy(synthetic(), "content");
    let before = std::fs::read(scratch.path("content/upgrades/shells.toml")).unwrap();
    let args: Vec<OsString> = vec![
        "upgrades".into(),
        scratch.path("systems").into(),
        scratch.path("content").into(),
    ];
    assert_eq!(run(&args), ExitCode::FAILURE);
    assert_eq!(
        std::fs::read(scratch.path("content/upgrades/shells.toml")).unwrap(),
        before
    );
}

/// Review of PR #11 (B3): the converted files were written without checking the content they make, so a tattoo design
/// naming a skill the destination lacks was written and the next load refused the folder. The four files are checked
/// with the destination's other files first: such a design is refused, and nothing is written.
#[test]
fn a_design_naming_a_skill_the_content_lacks_writes_nothing() {
    let scratch = Scratch::new("upgrades-absent-skill");
    reference(&scratch);
    scratch.write(
        "systems/tattoo/tattoo_books_configuration.yaml",
        "- book_vnum: 900\n  skills: [700, 799]\n",
    );
    scratch.copy(synthetic(), "content");
    let texts = scratch.path("content/texts/uk/client.txt");
    let mut client = std::fs::read_to_string(&texts).unwrap();
    for key in [484, 2315, 2827, 2835, 2875] {
        client.push_str(&format!("{key}\tA text %s\n"));
    }
    std::fs::write(&texts, client).unwrap();
    let before = snapshot(&scratch.path("content"));
    let args: Vec<OsString> = vec![
        "upgrades".into(),
        scratch.path("systems").into(),
        scratch.path("content").into(),
    ];
    assert_eq!(run(&args), ExitCode::FAILURE);
    assert_eq!(
        changed(&before, &snapshot(&scratch.path("content"))),
        Vec::<String>::new()
    );
    // The same configuration without the absent skill is written.
    scratch.write(
        "systems/tattoo/tattoo_books_configuration.yaml",
        "- book_vnum: 900\n  skills: [700]\n",
    );
    assert_eq!(run(&args), ExitCode::SUCCESS);
    let content = content::load(&scratch.path("content")).unwrap_or_else(|refused| panic!("{refused}"));
    assert_eq!(content.tattoos().design(ItemVnum::new(900)).unwrap().skills.len(), 1);
    assert!(!scratch.path("content/.import-staging").exists());
}

/// Review of PR #11: with `upgrades/` a link to another folder, a refused upgrade import must not write through it;
/// the importer refuses links before it stages anything.
#[cfg(unix)]
#[test]
fn a_linked_upgrades_folder_is_refused_and_left_as_it_was() {
    let scratch = Scratch::new("upgrades-linked-folder");
    reference(&scratch);
    scratch.copy(synthetic(), "content");
    let real = scratch.path("real-upgrades");
    std::fs::rename(scratch.path("content/upgrades"), &real).unwrap();
    std::os::unix::fs::symlink(&real, scratch.path("content/upgrades")).unwrap();
    let before = snapshot(&real);
    let args: Vec<OsString> = vec![
        "upgrades".into(),
        scratch.path("systems").into(),
        scratch.path("content").into(),
    ];
    assert_eq!(run(&args), ExitCode::FAILURE);
    assert_eq!(changed(&before, &snapshot(&real)), Vec::<String>::new());
    assert!(!scratch.path("content/.import-staging").exists());
}

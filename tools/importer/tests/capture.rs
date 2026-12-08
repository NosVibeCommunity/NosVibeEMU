//! The capture import (`docs/spec/content/capture.md`): each rule on a hand-written capture snippet, checked against a
//! small made-up world; then the command on the synthetic content.

use importer::capture::names::Names;
use importer::capture::parse::{self, Kind};
use importer::capture::rules::Rules;
use importer::capture::{self, Built, Cell, Known};
use std::collections::{BTreeMap, BTreeSet};

/// A made-up world: maps 1–3 and 20001 of 50 by 50 cells, walkable but for (0, 0); monsters 1–9; items 1–9 priced
/// 100 each; skills 1–9.
struct World;

impl Known for World {
    fn cell(&self, map: u16, x: u16, y: u16) -> Cell {
        if ![1, 2, 3, 20_001].contains(&map) {
            Cell::NoMap
        } else if x >= 50 || y >= 50 {
            Cell::Outside
        } else if (x, y) == (0, 0) {
            Cell::Blocked
        } else {
            Cell::Walkable
        }
    }

    fn monster(&self, vnum: u32) -> bool {
        (1..10).contains(&vnum)
    }

    fn item_price(&self, vnum: u32) -> Option<u64> {
        (1..10).contains(&vnum).then_some(100)
    }

    fn skill(&self, vnum: u32) -> bool {
        (1..10).contains(&vnum)
    }
}

fn rules(files: &[(&str, &str)]) -> Rules {
    Rules::parse(files).unwrap_or_else(|errors| panic!("{errors:?}"))
}

fn run(capture: &str, rules: &Rules) -> Built {
    capture::build(&parse::read(capture), rules, &Names::default(), &World)
}

fn file(built: &Built, path: &str) -> String {
    String::from_utf8(built.files.get(path).unwrap_or_else(|| panic!("no {path}")).clone()).unwrap()
}

fn reasons(built: &Built) -> Vec<(&str, &str)> {
    built
        .refused
        .iter()
        .map(|refusal| (refusal.kind, refusal.reason.as_str()))
        .collect()
}

/// `in` of a monster (3) or NPC (2): vnum, ID, cell, direction, dialog; no owner.
pub fn seen(kind: u8, vnum: u32, id: u32, x: u16, y: u16, dir: u8, dialog: u32) -> String {
    format!("in {kind} {vnum} {id} {x} {y} {dir} 100 100 {dialog} 0 0 -1 1 0 -1 - 0 -1 0 0 0 0 0 0 0 0")
}

#[test]
fn a_portal_leads_to_the_one_portal_back() {
    let capture = "\u{feff}at 1 1 5 5 2 0 0 1 -1\nc_map 0 1 1\ngp 10 10 2 -1 0 0\n\n\
                   at 1 2 20 20 2 0 0 1 -1\nc_map 0 2 1\ngp 20 21 1 -1 0 0\n";
    let built = run(capture, &Rules::default());
    let portals = file(&built, capture::PORTALS_FILE);
    assert!(portals.starts_with(capture::HEADER));
    assert!(
        portals.contains("id = 1\nmap = 1\nx = 10\ny = 10\nto_map = 2\nto_x = 20\nto_y = 21\ntype = -1\n"),
        "{portals}"
    );
    assert!(portals.contains("id = 2\nmap = 2\nx = 20\ny = 21\nto_map = 1\nto_x = 10\nto_y = 10\n"));
    assert_eq!(built.counts.destinations, [2, 0, 0]);
}

#[test]
fn without_one_portal_back_the_players_arrival_after_a_walk_decides() {
    // Map 2 has two portals back to 1: the return rule cannot choose. The player walks onto 1's portal and arrives at
    // (30, 30); a crossing without a walk (the last cell only `at` gave) counts for nothing.
    let capture = "at 1 1 5 5 2 0 0 1 -1\nc_map 0 1 1\ngp 10 10 2 -1 0 0\nwalk 9 10 0 12\n\
                   at 1 2 30 30 2 0 0 1 -1\nc_map 0 2 1\ngp 20 21 1 -1 0 0\ngp 40 41 1 -1 0 0\n\
                   at 1 1 10 10 2 0 0 1 -1\nc_map 0 1 1\n";
    let built = run(capture, &Rules::default());
    let portals = file(&built, capture::PORTALS_FILE);
    assert!(
        portals.contains("map = 1\nx = 10\ny = 10\nto_map = 2\nto_x = 30\nto_y = 30\n"),
        "{portals}"
    );
    assert_eq!(built.counts.destinations, [2, 1, 0]);
    // Each of map 2's portals has the one portal back on map 1.
    assert_eq!(built.counts.portals, 3);
}

#[test]
fn a_portal_without_a_destination_is_reported_unless_written_by_hand() {
    let capture = "at 1 1 5 5 2 0 0 1 -1\nc_map 0 1 1\ngp 10 10 3 -1 0 0\ngp 0 0 2 -1 0 0\n";
    let built = run(capture, &Rules::default());
    assert_eq!(built.counts.portals, 0);
    assert!(
        reasons(&built)
            .iter()
            .filter(|(kind, reason)| *kind == "portal" && reason.starts_with("no destination"))
            .count()
            == 2
    );
    let fixed = rules(&[(
        "portals.toml",
        "[[portal]]\nmap = 1\nx = 10\ny = 10\nto_map = 3\nto_x = 4\nto_y = 5\n\n\
         [[portal]]\nmap = 1\nx = 0\ny = 0\nto_map = 2\nto_x = 6\nto_y = 7\ncell = [1, 1]\n",
    )]);
    let built = run(capture, &fixed);
    let portals = file(&built, capture::PORTALS_FILE);
    assert!(
        portals.contains("map = 1\nx = 1\ny = 1\nto_map = 2\nto_x = 6\nto_y = 7\n"),
        "{portals}"
    );
    assert!(portals.contains("map = 1\nx = 10\ny = 10\nto_map = 3\nto_x = 4\nto_y = 5\n"));
    assert_eq!(built.counts.destinations, [0, 0, 2]);
    assert!(built.refused.is_empty(), "{:?}", built.refused);
}

#[test]
fn a_portal_on_a_blocked_cell_is_refused() {
    let capture =
        "at 1 1 5 5 2 0 0 1 -1\nc_map 0 1 1\ngp 0 0 2 -1 0 0\n\nat 1 2 5 5 2 0 0 1 -1\nc_map 0 2 1\ngp 3 3 1 -1 0 0\n";
    let built = run(capture, &Rules::default());
    assert_eq!(
        reasons(&built),
        [("portal", "cell not walkable"), ("portal", "destination not walkable")]
    );
}

#[test]
fn a_placement_stands_where_it_was_first_seen() {
    let capture = [
        "at 1 1 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 1 1".to_owned(),
        seen(3, 1, 100, 10, 11, 4, 0),
        seen(3, 1, 100, 14, 15, 2, 0),
        seen(2, 2, 200, 20, 21, 6, 33),
        "mv 2 200 22 21 5".to_owned(),
        seen(2, 3, 201, 25, 25, 0, 0),
        // A pet: its owner is a player.
        "in 2 4 300 30 30 2 100 100 0 0 3 777 1 0 -1 Pet 0 -1 0 0 0 0 0 0 0 0".to_owned(),
        "eff 2 201 857".to_owned(),
        "eff 2 201 857".to_owned(),
        "eff 2 201 12".to_owned(),
    ]
    .join("\n");
    let built = run(
        &capture,
        &rules(&[("spawns.toml", "[defaults]\neffect_delay = 4750\n")]),
    );
    let spawns = file(&built, "spawns/1.toml");
    assert!(spawns.starts_with(capture::HEADER));
    assert!(
        spawns.contains("[[monster]]\nid = 100\nvnum = 1\nx = 10\ny = 11\ndir = 4\n\n"),
        "{spawns}"
    );
    assert!(spawns.contains("[[npc]]\nid = 200\nvnum = 2\nx = 20\ny = 21\ndir = 6\nmoves = true\ndialog = 33\n"));
    assert!(spawns.contains("[[npc]]\nid = 201\nvnum = 3\nx = 25\ny = 25\neffect = 857\neffect_delay = 4750\n"));
    assert!(!spawns.contains("id = 300"));
    assert_eq!((built.counts.monsters, built.counts.npcs), (1, 2));
}

#[test]
fn monsters_far_from_the_maps_batch_are_strays() {
    // IDs 100–102 are the map's; 5000 (another monster) came later: an event's. 9000 is far too but one of the map's
    // own monsters: kept.
    let capture = [
        "at 1 1 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 1 1".to_owned(),
        seen(3, 1, 100, 10, 10, 2, 0),
        seen(3, 1, 101, 11, 10, 2, 0),
        seen(3, 2, 102, 12, 10, 2, 0),
        seen(3, 9, 5000, 13, 10, 2, 0),
        seen(3, 2, 9000, 14, 10, 2, 0),
    ]
    .join("\n");
    let built = run(&capture, &Rules::default());
    assert_eq!(built.strays, [(1, 5000, 9)]);
    assert_eq!(built.counts.monsters, 4);
}

#[test]
fn an_id_an_earlier_map_has_is_renumbered() {
    let capture = [
        "at 1 1 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 1 1".to_owned(),
        seen(3, 1, 100, 10, 10, 2, 0),
        seen(3, 1, 101, 10, 11, 2, 0),
        "at 1 2 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 2 1".to_owned(),
        seen(3, 1, 100, 20, 20, 2, 0),
    ]
    .join("\n");
    let built = run(&capture, &Rules::default());
    assert!(file(&built, "spawns/2.toml").contains("id = 102\nvnum = 1\nx = 20\ny = 20\n"));
    assert!(file(&built, "spawns/1.toml").contains("id = 100\nvnum = 1\nx = 10\ny = 10\n"));
}

#[test]
fn excluded_maps_give_no_rows() {
    let capture = [
        "at 1 3 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 3 1".to_owned(),
        seen(3, 1, 100, 10, 10, 2, 0),
        "gp 10 10 1 -1 0 0".to_owned(),
        "at 1 20001 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 20001 1".to_owned(),
        seen(2, 1, 200, 10, 10, 2, 0),
        "at 1 1 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 1 1".to_owned(),
        "gp 12 12 3 -1 0 0".to_owned(),
    ]
    .join("\n");
    let exclude = rules(&[("exclude.toml", "from = 20000\nmaps = [3]\n")]);
    assert!(exclude.excluded(3) && exclude.excluded(20_001) && !exclude.excluded(1));
    let built = run(&capture, &exclude);
    assert_eq!(built.counts.monsters + built.counts.npcs + built.counts.portals, 0);
    assert!(!built.files.keys().any(|path| path.starts_with("spawns/")));
    assert_eq!(built.excluded["monster"], BTreeMap::from([(3, 1)]));
    assert_eq!(built.excluded["npc"], BTreeMap::from([(20_001, 1)]));
    assert_eq!(built.excluded["portal"], BTreeMap::from([(1, 1), (3, 1)]));
    assert!(built.refused.is_empty());
}

#[test]
fn a_shop_tab_is_the_one_the_client_asked_for() {
    let capture = [
        "at 1 1 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 1 1".to_owned(),
        seen(2, 2, 200, 20, 20, 0, 0),
        seen(2, 3, 201, 21, 20, 0, 0),
        "shop 2 200 1 0 3 Armurerie".to_owned(),
        "shop 2 201 1 1 2 Instructeur".to_owned(),
        // Tab 10 asked, then tab 11; the same tab again with every price 110 %.
        "shopping 10 0 2 200".to_owned(),
        "n_inv 2 200 0 100 0.10.1.0.0.100 0.11.2.1.2.150 1.12.3.-1.100".to_owned(),
        "shopping 11 0 2 200".to_owned(),
        "n_inv 2 200 0 100 1.0.4.-1.100".to_owned(),
        "shopping 11 0 2 200".to_owned(),
        "n_inv 2 200 0 110 1.0.4.-1.110".to_owned(),
        // A skill shop: tab 1 lists the asking class's skills; two classes asked.
        "shopping 1 0 2 201".to_owned(),
        "n_inv 2 201 0 1 1 2 3".to_owned(),
        "shopping 1 0 2 201".to_owned(),
        "n_inv 2 201 0 1 4 2".to_owned(),
        // A listing nobody asked for, of an NPC never asked: the window's first tab.
        seen(2, 4, 202, 22, 20, 0, 0),
        "n_inv 2 202 0 100 1.0.5.-1.100".to_owned(),
    ]
    .join("\n");
    let names = rules(&[(
        "shops.toml",
        "[names]\n200 = \"Armor Shop\"\n201 = \"Skill Teacher\"\n202 = \"Stall\"\n",
    )]);
    let built = run(&capture, &names);
    let shops = file(&built, "shops/1.toml");
    assert!(shops.starts_with(capture::HEADER));
    assert!(
        shops.contains(
            "[[shop]]\nnpc = 200\nname = \"Armor Shop\"\nsign = 3\n\n[[shop.tab]]\ntab = 10\nitems = [\n    \
             { item = 1 },\n    { item = 2, rarity = 1, upgrade = 2, price = 150 },\n    { item = 3 },\n]\n\n\
             [[shop.tab]]\ntab = 11\nitems = [\n    { item = 4 },\n]\n"
        ),
        "{shops}"
    );
    assert!(shops.contains(
        "npc = 201\nname = \"Skill Teacher\"\nmenu = 1\nsign = 2\n\n[[shop.tab]]\ntab = 1\nskills = [\n    1, 2, 3, 4,\n]\n"
    ));
    assert!(shops.contains("npc = 202\nname = \"Stall\"\n\n[[shop.tab]]\ntab = 0\nitems = [\n    { item = 5 },\n]\n"));
    assert_eq!(
        (
            built.counts.shops,
            built.counts.tabs,
            built.counts.items,
            built.counts.priced,
            built.counts.skills
        ),
        (3, 4, 5, 1, 4)
    );
}

/// `capture.md` §5, listings by hand: a sign the capture shows without its listing takes the hand-written menu and
/// tabs; an item the content lacks is refused; a listing whose NPC has no shop is unused; a bad listing is refused.
#[test]
fn a_listing_by_hand_fills_a_shop_the_capture_shows_only_the_sign_of() {
    let capture = [
        "at 1 1 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 1 1".to_owned(),
        seen(2, 2, 200, 20, 20, 0, 0),
        "shop 2 200 1 0 48 Gestion".to_owned(),
    ]
    .join("\n");
    let fixes = rules(&[(
        "shops.toml",
        "[names]\n200 = \"Family Manager\"\n\n\
         [[shop]]\nnpc = 200\nmenu = 5\ntab = [{ tab = 0, items = [3, 4, 99] }]\n\n\
         [[shop]]\nnpc = 900\ntab = [{ tab = 0, items = [1] }]\n",
    )]);
    let built = run(&capture, &fixes);
    let shops = file(&built, "shops/1.toml");
    assert!(
        shops.contains("npc = 200\nname = \"Family Manager\"\nmenu = 5\nsign = 48\n"),
        "{shops}"
    );
    assert!(
        shops.contains("tab = 0\nitems = [\n    { item = 3 },\n    { item = 4 },\n]"),
        "{shops}"
    );
    assert!(reasons(&built).contains(&("shop", "item not in the content")));
    assert!(
        built.unused.iter().any(|line| line.contains("listing of npc 900")),
        "{:?}",
        built.unused
    );
    for bad in [
        "[[shop]]\nnpc = 1\n",
        "[[shop]]\nnpc = 1\ntab = [{ tab = 0, items = [] }]\n",
        "[[shop]]\nnpc = 1\ntab = [{ tab = 0, items = [1] }, { tab = 0, items = [2] }]\n",
        "[[shop]]\nnpc = 1\nprice = 2\ntab = [{ tab = 0, items = [1] }]\n",
    ] {
        assert!(Rules::parse(&[("shops.toml", bad)]).is_err(), "{bad}");
    }
}

#[test]
fn a_shop_name_is_english_never_a_captured_one() {
    let capture = [
        "at 1 1 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 1 1".to_owned(),
        seen(2, 2, 200, 20, 20, 0, 0),
        seen(2, 2, 201, 21, 20, 0, 0),
        "shop 2 200 1 0 3 March\u{fffd} de NosVille".to_owned(),
        "shop 2 201 1 0 3 Kiosque".to_owned(),
    ]
    .join("\n");
    // The client's tables: French and English rows of the same keys, in Windows-1252.
    let french = b"zts1e\tMarch\xe9 de NosVille\r\nzts2e\tAutre\r\n".as_slice();
    let english = b"zts1e\tNosVille Market\r\nzts2e\tOther\r\n".as_slice();
    let names = Names::from_tables(&[(french, english)]);
    let built = capture::build(&parse::read(&capture), &Rules::default(), &names, &World);
    let shops = file(&built, "shops/1.toml");
    assert!(shops.contains("npc = 200\nname = \"NosVille Market\"\n"), "{shops}");
    assert!(!shops.contains('\u{fffd}') && !shops.contains("Kiosque"));
    assert!(
        reasons(&built)
            .iter()
            .any(|(kind, reason)| *kind == "shop" && reason.starts_with("no English name"))
    );
}

#[test]
fn recipes_come_from_the_list_an_npc_opened() {
    let capture = [
        "at 1 1 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 1 1".to_owned(),
        seen(2, 2, 200, 20, 20, 0, 0),
        seen(2, 2, 201, 21, 20, 0, 0),
        "n_run 14 17 2 200".to_owned(),
        "m_list 2 1 2 3 -100".to_owned(),
        "pdtse 1 1".to_owned(),
        "m_list 3 1 4 5 -1".to_owned(),
        "pdtse 1 2".to_owned(),
        "m_list 3 10 4 2 5 3 -1".to_owned(),
        // NPC 201 shows a list with item 2: its recipe is the one shown at 200 (shown once only).
        "n_run 14 17 2 201".to_owned(),
        "m_list 2 2 -100".to_owned(),
        // A list opened by an item: no NPC before it.
        "u_i 1 1 1 13 0 0".to_owned(),
        "m_list 2 6 -100".to_owned(),
        "pdtse 1 6".to_owned(),
        "m_list 3 1 7 1 -1".to_owned(),
    ]
    .join("\n");
    let hand = rules(&[(
        "recipes.toml",
        "[[recipe]]\nitem = 8\nproducer_item = 9\nmaterials = [{ item = 9, amount = 1 }]\n",
    )]);
    let built = run(&capture, &hand);
    let recipes = file(&built, "recipes.toml");
    assert_eq!(
        recipes,
        format!(
            "{}\n[[recipe]]\nid = 1\nitem = 1\nnpc = 200\nmaterials = [{{ item = 4, amount = 5 }}]\n\n\
             [[recipe]]\nid = 2\nitem = 2\namount = 10\nnpc = 200\nmaterials = [{{ item = 4, amount = 2 }}, {{ item = 5, amount = 3 }}]\n\n\
             [[recipe]]\nid = 3\nitem = 2\namount = 10\nnpc = 201\nmaterials = [{{ item = 4, amount = 2 }}, {{ item = 5, amount = 3 }}]\n\n\
             [[recipe]]\nid = 4\nitem = 8\nproducer_item = 9\nmaterials = [{{ item = 9, amount = 1 }}]\n",
            capture::HEADER
        )
    );
    assert_eq!((built.counts.recipes, built.counts.hand_recipes), (4, 1));
}

#[test]
fn the_same_inputs_give_the_same_bytes() {
    let capture = [
        "at 1 1 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 1 1".to_owned(),
        "gp 10 10 2 -1 0 0".to_owned(),
        seen(3, 1, 101, 10, 11, 2, 0),
        seen(3, 1, 100, 12, 11, 2, 0),
        seen(2, 2, 200, 20, 20, 0, 0),
        "shop 2 200 1 0 3 Shop".to_owned(),
        "at 1 2 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 2 1".to_owned(),
        "gp 20 20 1 -1 0 0".to_owned(),
    ]
    .join("\n");
    let names = rules(&[("shops.toml", "[names]\n200 = \"Shop\"\n")]);
    let first = run(&capture, &names);
    let second = run(&capture, &names);
    assert_eq!(first, second);
    assert_eq!(first.to_string(), second.to_string());
    // Placements are written in ID order, whatever order they were seen in.
    let spawns = file(&first, "spawns/1.toml");
    assert!(spawns.find("id = 100").unwrap() < spawns.find("id = 101").unwrap());
}

#[test]
fn a_rule_file_with_an_unknown_file_or_key_is_refused() {
    let errors = Rules::parse(&[
        ("exclude.toml", "from = 20000\nmap = [1]\n"),
        ("spawn.toml", ""),
        ("spawns.toml", "[[npc]]\nmap = 1\nid = 2\nwalks = true\n"),
    ])
    .unwrap_err();
    assert_eq!(errors.len(), 3, "{errors:?}");
    let parsed = rules(&[(
        "spawns.toml",
        "[[monster]]\nmap = 1\nid = 5\nrespawn = 300\n\n[[remove]]\nkind = \"npc\"\nmap = 1\nid = 7\n",
    )]);
    assert_eq!(parsed.spawns[&(Kind::Monster, 1, 5)].respawn, Some(300));
    assert_eq!(parsed.removed, BTreeSet::from([(Kind::Npc, 1, 7)]));
}

#[test]
fn spawn_rules_fix_remove_and_add_placements() {
    let capture = [
        "at 1 1 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 1 1".to_owned(),
        seen(3, 1, 100, 10, 10, 2, 0),
        seen(2, 2, 200, 20, 20, 0, 0),
    ]
    .join("\n");
    let fixes = rules(&[(
        "spawns.toml",
        "[[monster]]\nmap = 1\nid = 100\nx = 11\nrespawn = 300\n\n\
         [[npc]]\nmap = 1\nid = 250\nvnum = 3\nx = 30\ny = 30\ndialog = 9\n\n\
         [[remove]]\nkind = \"npc\"\nmap = 1\nid = 200\n",
    )]);
    let built = run(&capture, &fixes);
    let spawns = file(&built, "spawns/1.toml");
    assert!(
        spawns.contains("id = 100\nvnum = 1\nx = 11\ny = 10\nrespawn = 300\n"),
        "{spawns}"
    );
    assert!(spawns.contains("[[npc]]\nid = 250\nvnum = 3\nx = 30\ny = 30\ndialog = 9\n"));
    assert!(!spawns.contains("id = 200"));
    assert_eq!(built.overrides.len(), 3);
}

/// `capture.md` §1, §5: a note line forgets the map, so a listing after it has none; it goes to the only NPC placed
/// with its ID (a monster of that ID does not count), else it is reported.
#[test]
fn a_listing_after_a_note_goes_to_the_only_npc_of_its_id() {
    let capture = [
        "at 1 1 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 1 1".to_owned(),
        seen(2, 2, 200, 20, 20, 0, 0),
        "at 1 2 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 2 1".to_owned(),
        seen(3, 1, 200, 20, 20, 0, 0),
        "// another session".to_owned(),
        "shopping 0 0 2 200".to_owned(),
        "n_inv 2 200 0 0 1 2".to_owned(),
        "shopping 1 0 2 200".to_owned(),
        "n_inv 2 200 0 1 3 4".to_owned(),
        "n_inv 2 900 0 1 5".to_owned(),
    ]
    .join("\n");
    let built = run(&capture, &rules(&[("shops.toml", "[names]\n200 = \"Teacher\"\n")]));
    let shops = file(&built, "shops/1.toml");
    assert!(
        shops.contains("tab = 0\nskills = [\n    1, 2,\n]\n\n[[shop.tab]]\ntab = 1\nskills = [\n    3, 4,\n]\n"),
        "{shops}"
    );
    assert!(
        built
            .refused
            .iter()
            .any(|refusal| refusal.reason == "NPC not placed" && refusal.row.contains("npc 900")),
        "{:?}",
        built.refused
    );
}

/// `capture.md` §5: a skill listing's tab is its fourth field (0 the passive skills, 1 the class's), whatever tab the
/// client asked for.
#[test]
fn a_skill_tab_is_the_listings_own() {
    let capture = [
        "at 1 1 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 1 1".to_owned(),
        seen(2, 2, 200, 20, 20, 0, 0),
        "shopping 1 0 2 200".to_owned(),
        "n_inv 2 200 0 0 1 2".to_owned(),
        "shopping 1 0 2 200".to_owned(),
        "n_inv 2 200 0 1 3".to_owned(),
        "n_inv 2 200 0 1 4".to_owned(),
    ]
    .join("\n");
    let built = run(&capture, &rules(&[("shops.toml", "[names]\n200 = \"Teacher\"\n")]));
    let shops = file(&built, "shops/1.toml");
    assert!(
        shops.contains("tab = 0\nskills = [\n    1, 2,\n]\n\n[[shop.tab]]\ntab = 1\nskills = [\n    3, 4,\n]\n"),
        "{shops}"
    );
    assert!(built.refused.is_empty(), "{:?}", built.refused);
}

/// `capture.md` §3: the player's arrival after walking onto a portal and asking to take it (`preq`) wins over the
/// return portal's cell; the disagreement is noted.
#[test]
fn an_arrival_after_a_portal_request_beats_the_return_portal() {
    let capture = "at 1 1 5 5 2 0 0 1 -1\nc_map 0 1 1\ngp 10 10 2 -1 0 0\nwalk 10 10 0 12\npreq\n\
                   at 1 2 30 30 2 0 0 1 -1\nc_map 0 2 1\ngp 20 21 1 -1 0 0\n";
    let built = run(capture, &Rules::default());
    let portals = file(&built, capture::PORTALS_FILE);
    assert!(
        portals.contains("map = 1\nx = 10\ny = 10\nto_map = 2\nto_x = 30\nto_y = 30\n"),
        "{portals}"
    );
    assert_eq!(built.counts.destinations, [1, 1, 0]);
    assert!(
        built
            .notes
            .iter()
            .any(|note| note.contains("map 1 at 10, 10 to map 2") && note.contains("20, 21")),
        "{:?}",
        built.notes
    );
}

/// `capture.md` §5: a listing at another percent than 100 shows every price at that percent: the row's price is the
/// shown one at 100, written only when it differs from the item's; a price that is no whole one at 100 is refused.
#[test]
fn a_price_shown_at_a_percent_is_taken_back_to_100() {
    let capture = [
        "at 1 1 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 1 1".to_owned(),
        seen(2, 2, 200, 20, 20, 0, 0),
        "n_inv 2 200 0 150 1.0.1.-1.150 1.1.2.-1.300 1.2.3.-1.151".to_owned(),
    ]
    .join("\n");
    let built = run(&capture, &rules(&[("shops.toml", "[names]\n200 = \"Shop\"\n")]));
    let shops = file(&built, "shops/1.toml");
    assert!(
        shops.contains("items = [\n    { item = 1 },\n    { item = 2, price = 200 },\n]\n"),
        "{shops}"
    );
    assert_eq!(reasons(&built), [("shop", "price not a whole one at percent 100")]);
}

/// `capture.md` §2, §5, §6: rows seen on an excluded map are left out before they are tied to a placement elsewhere:
/// a shop window and a production list there, and the recipes shown in that list.
#[test]
fn rows_of_an_excluded_map_reach_no_placement_elsewhere() {
    let capture = [
        "at 1 1 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 1 1".to_owned(),
        seen(2, 2, 200, 20, 20, 0, 0),
        "n_run 14 17 2 200".to_owned(),
        "m_list 2 2 -100".to_owned(),
        "at 1 3 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 3 1".to_owned(),
        "shop 2 200 1 0 3 Boutique".to_owned(),
        "n_inv 2 200 0 100 1.0.1.-1.100".to_owned(),
        "n_run 14 17 2 200".to_owned(),
        "m_list 2 2 -100".to_owned(),
        "pdtse 1 2".to_owned(),
        "m_list 3 1 4 5 -1".to_owned(),
    ]
    .join("\n");
    let built = run(
        &capture,
        &rules(&[
            ("exclude.toml", "maps = [3]\n"),
            ("shops.toml", "[names]\n200 = \"Shop\"\n"),
        ]),
    );
    assert!(!built.files.contains_key("shops/1.toml"));
    assert_eq!(built.counts.recipes, 0);
    assert_eq!(built.excluded["shop"], BTreeMap::from([(3, 2)]));
    assert_eq!(built.excluded["recipe list"], BTreeMap::from([(3, 1)]));
}

/// `capture.md` §5: an item row is read whole: every field a number, the short form with its `-1`.
#[test]
fn an_item_row_not_read_whole_is_refused() {
    let capture = [
        "at 1 1 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 1 1".to_owned(),
        seen(2, 2, 200, 20, 20, 0, 0),
        "n_inv 2 200 0 100 1.0.1.-1.100 1.1.2.0.100 1.2.3.-1.100.x 1.3.x.-1.100 0.4.4.0.0.100".to_owned(),
    ]
    .join("\n");
    let built = run(&capture, &rules(&[("shops.toml", "[names]\n200 = \"Shop\"\n")]));
    let shops = file(&built, "shops/1.toml");
    assert!(
        shops.contains("items = [\n    { item = 1 },\n    { item = 4 },\n]\n"),
        "{shops}"
    );
    assert_eq!(reasons(&built), [("shop", "item row not understood"); 3]);
}

/// `capture.md` §6: a recipe naming one material twice is refused before the content sees it.
#[test]
fn a_recipe_with_a_material_twice_is_refused() {
    let capture = [
        "at 1 1 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 1 1".to_owned(),
        seen(2, 2, 200, 20, 20, 0, 0),
        "n_run 14 17 2 200".to_owned(),
        "m_list 2 1 -100".to_owned(),
        "pdtse 1 1".to_owned(),
        "m_list 3 1 4 5 4 2 -1".to_owned(),
    ]
    .join("\n");
    let built = run(&capture, &Rules::default());
    assert_eq!(built.counts.recipes, 0);
    assert_eq!(reasons(&built), [("recipe", "a material twice")]);
}

/// `capture.md` §5: an empty listing never wins over one with rows.
#[test]
fn an_item_tab_keeps_a_listing_with_rows() {
    let capture = [
        "at 1 1 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 1 1".to_owned(),
        seen(2, 2, 200, 20, 20, 0, 0),
        "shopping 0 0 2 200".to_owned(),
        "n_inv 2 200 0 100".to_owned(),
        "shopping 0 0 2 200".to_owned(),
        "n_inv 2 200 0 110 1.0.1.-1.110".to_owned(),
    ]
    .join("\n");
    let built = run(&capture, &rules(&[("shops.toml", "[names]\n200 = \"Shop\"\n")]));
    let shops = file(&built, "shops/1.toml");
    assert!(shops.contains("tab = 0\nitems = [\n    { item = 1 },\n]\n"), "{shops}");
}

/// `capture.md` §6: only an `m_list 2` answers an NPC's `n_run 14`; another list in between ends it.
#[test]
fn another_list_ends_the_producer_npc() {
    let capture = [
        "at 1 1 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 1 1".to_owned(),
        seen(2, 2, 200, 20, 20, 0, 0),
        "n_run 14 17 2 200".to_owned(),
        "m_list 4 6 7 -100".to_owned(),
        "m_list 2 1 -100".to_owned(),
        "pdtse 1 1".to_owned(),
        "m_list 3 1 4 5 -1".to_owned(),
    ]
    .join("\n");
    let parsed = parse::read(&capture);
    assert_eq!(parsed.lists.len(), 1);
    assert_eq!(parsed.lists[0].npc, None);
    assert_eq!(run(&capture, &Rules::default()).counts.recipes, 0);
}

/// `capture.md` §5: a listing by hand that replaces a captured skill tab leaves an item shop, not a mixed one.
#[test]
fn a_listing_by_hand_over_a_skill_tab_leaves_an_item_shop() {
    let capture = [
        "at 1 1 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 1 1".to_owned(),
        seen(2, 2, 200, 20, 20, 0, 0),
        "shop 2 200 1 0 48 Gestion".to_owned(),
        "n_inv 2 200 0 0 1 2".to_owned(),
    ]
    .join("\n");
    let fixes = rules(&[(
        "shops.toml",
        "[names]\n200 = \"Family Manager\"\n\n[[shop]]\nnpc = 200\nmenu = 5\ntab = [{ tab = 0, items = [3] }]\n",
    )]);
    let built = run(&capture, &fixes);
    let shops = file(&built, "shops/1.toml");
    assert!(shops.contains("tab = 0\nitems = [\n    { item = 3 },\n]\n"), "{shops}");
    assert!(!shops.contains("skills"), "{shops}");
    assert!(built.refused.is_empty(), "{:?}", built.refused);
}

/// `capture.md` §3, §7: a portal whose target is an excluded map (no map of the client) is written only when a
/// hand-written row gives the map and cell it leads to instead.
#[test]
fn a_portal_to_an_excluded_target_leads_where_written_by_hand() {
    let capture = "at 1 1 5 5 2 0 0 1 -1\nc_map 0 1 1\ngp 10 10 4998 -1 0 0\ngp 11 11 4998 8 0 0\n";
    let fixes = rules(&[
        ("exclude.toml", "maps = [4998]\n"),
        (
            "portals.toml",
            "[[portal]]\nmap = 1\nx = 10\ny = 10\nto_map = 4998\nleads_to = 2\nto_x = 30\nto_y = 31\n",
        ),
    ]);
    let built = run(capture, &fixes);
    let portals = file(&built, capture::PORTALS_FILE);
    assert!(
        portals.contains("map = 1\nx = 10\ny = 10\nto_map = 2\nto_x = 30\nto_y = 31\ntype = -1\n"),
        "{portals}"
    );
    assert_eq!(built.counts.portals, 1);
    assert_eq!(built.excluded["portal"], BTreeMap::from([(1, 1)]));
    assert!(
        Rules::parse(&[(
            "portals.toml",
            "[[portal]]\nmap = 1\nx = 10\ny = 10\nto_map = 4998\nleads_to = 2\n"
        )])
        .is_err(),
        "a map without a cell"
    );
}

/// `capture.md` §3: a hand-written row may give the portal's type too, so a raid exit (type 8, refused on a base map)
/// written as an ordinary way out can be taken.
#[test]
fn a_hand_written_portal_may_set_its_type() {
    let capture = "at 1 1 5 5 2 0 0 1 -1\nc_map 0 1 1\ngp 11 11 4996 8 0 0\n";
    let fixes = rules(&[
        ("exclude.toml", "maps = [4996]\n"),
        (
            "portals.toml",
            "[[portal]]\nmap = 1\nx = 11\ny = 11\nto_map = 4996\nleads_to = 2\nto_x = 30\nto_y = 31\ntype = -1\n",
        ),
    ]);
    let built = run(capture, &fixes);
    let portals = file(&built, capture::PORTALS_FILE);
    assert!(
        portals.contains("map = 1\nx = 11\ny = 11\nto_map = 2\nto_x = 30\nto_y = 31\ntype = -1\n"),
        "{portals}"
    );
    assert!(
        Rules::parse(&[(
            "portals.toml",
            "[[portal]]\nmap = 1\nx = 11\ny = 11\nto_map = 4996\nleads_to = 2\nto_x = 30\nto_y = 31\ntype = 300\n"
        )])
        .is_err(),
        "a type out of range"
    );
}

/// `capture.md` §3: a crossing whose leave packet (`c_map 0 <map> 0`) names another map than the one the player
/// walked on is a gap in the capture: not used.
#[test]
fn a_crossing_that_left_another_map_is_not_used() {
    let capture = "at 1 1 5 5 2 0 0 1 -1\nc_map 0 1 1\ngp 10 10 2 -1 0 0\nwalk 10 10 0 12\npreq\nc_map 0 3 0\n\
                   at 1 2 30 30 2 0 0 1 -1\nc_map 0 2 1\ngp 20 21 1 -1 0 0\n";
    let built = run(capture, &Rules::default());
    let portals = file(&built, capture::PORTALS_FILE);
    assert!(
        portals.contains("map = 1\nx = 10\ny = 10\nto_map = 2\nto_x = 20\nto_y = 21\n"),
        "{portals}"
    );
    assert_eq!(built.counts.destinations, [2, 0, 0]);
}

//! The commands end to end, on scratch folders: what they write is content the server loads.

use crate::support::{Entry, Scratch, archive, grid, text_archive};
use importer::cli::{read_at_most, run};
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

fn command(args: &[&dyn AsRef<std::ffi::OsStr>]) -> ExitCode {
    run(&args.iter().map(OsString::from).collect::<Vec<_>>())
}

fn synthetic() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../synthetic-content"))
}

/// `importer unpack` writes each record of a text archive by its name with the prefix, its rows ended by `\r`.
#[test]
fn unpack_writes_each_record_of_a_text_archive() {
    let scratch = Scratch::new("unpack");
    scratch.write(
        "NScliData_UK.NOS",
        text_archive(&[("conststring.dat", b"0\x0BHello\n1\x0BBye\n")]),
    );
    let out = scratch.path("lang");
    assert_eq!(
        command(&[&"unpack", &scratch.path("NScliData_UK.NOS"), &out, &"uk_"]),
        ExitCode::SUCCESS
    );
    assert_eq!(
        fs::read(out.join("uk_conststring.dat")).unwrap(),
        b"0\x0BHello\r1\x0BBye\r"
    );
    let room = grid("###\n#.#\n###");
    scratch.write(
        "NStcData.NOS",
        archive(&[Entry {
            id: 7,
            payload: &room,
            packed: true,
        }]),
    );
    assert_eq!(
        command(&[&"unpack", &scratch.path("NStcData.NOS"), &scratch.path("maps")]),
        ExitCode::SUCCESS
    );
    assert_eq!(fs::read(scratch.path("maps/7")).unwrap(), room);
    assert_eq!(
        command(&[&"unpack", &scratch.path("missing.NOS"), &out]),
        ExitCode::FAILURE
    );
    // A record whose name is a path is refused.
    scratch.write("bad.NOS", text_archive(&[("../escape", b"x\n")]));
    assert_eq!(command(&[&"unpack", &scratch.path("bad.NOS"), &out]), ExitCode::FAILURE);
    assert!(!scratch.path("escape").exists());
}

/// D21: the converter is tested on a sample in the reference server's format; what it writes loads with the
/// synthetic maps.
#[test]
fn portals_writes_a_document_the_content_loads() {
    let scratch = Scratch::new("portals");
    scratch.copy(synthetic(), "content");
    fs::remove_dir_all(scratch.path("content/portals")).unwrap();
    scratch.write(
        "map_portals/town.yaml",
        "portals:\n- {source_map_id: 1, source_map_x: 22, source_map_y: 6, destination_map_id: 2, destination_map_x: 3, destination_map_y: 10, type: -1}\n",
    );
    scratch.write(
        "map_portals/field/field.yml",
        "portals:\n  - source_map_id: 2\n    source_map_x: 30\n    source_map_y: 18\n    destination_map_id: 4\n    destination_map_x: -1\n    destination_map_y: -1\n    type: -1\n",
    );
    scratch.write("map_portals/notes.txt", "not read");
    let content = scratch.path("content");
    assert_eq!(
        command(&[&"portals", &scratch.path("map_portals"), &content]),
        ExitCode::SUCCESS
    );
    let loaded = content::load(&content).unwrap_or_else(|refused| panic!("{refused}"));
    assert_eq!(loaded.portals().len(), 2);
    assert_eq!(command(&[&"check", &content]), ExitCode::SUCCESS);

    // A refused file: nothing is written over the last import.
    let before = fs::read(content.join("portals/imported.toml")).unwrap();
    scratch.write("map_portals/broken.yaml", "portals:\n- {source_map_id: -5}\n");
    assert_eq!(
        command(&[&"portals", &scratch.path("map_portals"), &content]),
        ExitCode::FAILURE
    );
    assert_eq!(fs::read(content.join("portals/imported.toml")).unwrap(), before);
}

#[test]
fn grid_from_text_writes_the_grid_of_a_drawing() {
    let scratch = Scratch::new("draw");
    scratch.write("map.txt", "#.\n..\n");
    assert_eq!(
        command(&[&"grid-from-text", &scratch.path("map.txt"), &scratch.path("map.bin")]),
        ExitCode::SUCCESS
    );
    assert_eq!(fs::read(scratch.path("map.bin")).unwrap(), grid("#.\n.."));
    scratch.write("bad.txt", "#x\n");
    assert_eq!(
        command(&[&"grid-from-text", &scratch.path("bad.txt"), &scratch.path("bad.bin")]),
        ExitCode::FAILURE
    );
}

#[test]
fn check_fails_on_refused_content_and_usage_errors_are_code_2() {
    let scratch = Scratch::new("check");
    scratch.write("content/maps/a.toml", "[[map]]\nid = 1\n");
    assert_eq!(command(&[&"check", &scratch.path("content")]), ExitCode::FAILURE);
    assert_eq!(command(&[&"check", &synthetic()]), ExitCode::SUCCESS);
    let loaded = content::load(synthetic()).unwrap();
    let report = importer::cli::report(synthetic(), &loaded);
    let lines: Vec<&str> = report.lines().skip(1).collect();
    assert_eq!(
        lines.first().copied(),
        Some(
            "items 105, cards 20, skills 36, monsters 8, shell options 4, runes 4, cellon options 3, tattoo designs 2, \
             classes 5, texts 156, bcard templates 12"
        )
    );
    assert!(
        lines.iter().any(|line| line.starts_with("coverage: decoded ")),
        "{report}"
    );
    assert!(
        lines.iter().any(|line| line.starts_with("  25.11: uses 11,")),
        "{report}"
    );
    assert_eq!(
        lines.get(lines.len() - 2).copied(),
        Some("texts: no file for cz es fr it pl tr; fall back to uk: de 4; %s differs from uk: 0")
    );
    assert_eq!(
        lines.last().copied(),
        Some("gaps: 0 texts uk lacks (0 names), 0 definitions effect slots name (0 slots)")
    );
    assert_eq!(command(&[]), ExitCode::from(2));
    assert_eq!(command(&[&"unpack", &"only-one-argument"]), ExitCode::from(2));
    assert_eq!(command(&[&"build", &"--check", &"a", &"b"]), ExitCode::from(2));
    assert_eq!(command(&[&"help"]), ExitCode::SUCCESS);
}

/// `docs/spec/content/format.md` §6: `importer diff` prints the files and the diff per part from one folder to another.
#[test]
fn diff_prints_what_changed_between_two_folders() {
    let scratch = Scratch::new("diff");
    scratch.copy(synthetic(), "new");
    let portals = fs::read_to_string(scratch.path("new/portals/portals.toml")).unwrap();
    // The portals move to another file, one of them edited.
    fs::remove_file(scratch.path("new/portals/portals.toml")).unwrap();
    scratch.write(
        "new/portals/all.toml",
        portals.replace("x = 22\ny = 6", "x = 21\ny = 6"),
    );
    let maps = fs::read_to_string(scratch.path("new/maps/maps.toml")).unwrap();
    scratch.write("new/maps/maps.toml", maps.replace("music = 3\n", "music = 30\n"));
    let text = importer::cli::diff(synthetic(), &scratch.path("new")).unwrap();
    let lines: Vec<&str> = text.lines().skip(1).collect();
    assert_eq!(
        lines,
        [
            "files written: maps/maps.toml, portals/all.toml",
            "files removed: portals/portals.toml",
            "map attributes: changed 3",
            "portals: added none; removed none; changed 1; on maps 1",
        ]
    );
    assert_eq!(
        command(&[&"diff", &synthetic(), &scratch.path("new")]),
        ExitCode::SUCCESS
    );
    // A refused folder: a failure that says why.
    scratch.write("new/content.toml", "format = 7\n");
    let refused = importer::cli::diff(synthetic(), &scratch.path("new")).unwrap_err();
    assert!(refused.contains("format 7"), "{refused}");
    assert_eq!(
        command(&[&"diff", &synthetic(), &scratch.path("new")]),
        ExitCode::FAILURE
    );
    // The game data: an item's damage and price, a monster added, a German text and a template changed.
    let data = Scratch::new("diff-data");
    data.copy(synthetic(), "new");
    let items = fs::read_to_string(data.path("new/items/00.toml")).unwrap();
    data.write(
        "new/items/00.toml",
        items
            .replace("damage = [14, 23]", "damage = [14, 24]")
            .replace("price = 80", "price = 81"),
    );
    let monsters = fs::read_to_string(data.path("new/monsters/00.toml")).unwrap();
    data.write(
        "new/monsters/00.toml",
        format!("{monsters}\n[[monster]]\nid = 3\nname = 2\n"),
    );
    let german = fs::read_to_string(data.path("new/texts/de/item.txt")).unwrap();
    data.write("new/texts/de/item.txt", german.replace("Strohhut", "Sonnenhut"));
    let templates = fs::read_to_string(data.path("new/bcards.toml")).unwrap();
    data.write("new/bcards.toml", templates.replacen("format = 4", "format = 5", 1));
    let text = importer::cli::diff(synthetic(), &data.path("new")).unwrap();
    let lines: Vec<&str> = text.lines().skip(1).collect();
    assert_eq!(
        lines,
        [
            "files written: bcards.toml, items/00.toml, monsters/00.toml, texts/de/item.txt",
            "files removed: none",
            "item stats: added none; removed none; changed 1",
            "item attributes: changed 12",
            "monsters: added 3; removed none; changed none",
            "texts: added none; removed none; changed item:zts5e",
            "bcard templates: added none; removed none; changed 25.1",
        ]
    );
    // The same folder: no change.
    let same = importer::cli::diff(synthetic(), synthetic()).unwrap();
    assert!(
        same.ends_with("files written: none\nfiles removed: none\nno change"),
        "{same}"
    );
}

/// Review of PR #4: the archive was read whole before any check, so a huge file could exhaust memory. Files are read up
/// to their limit and refused beyond it.
#[test]
fn a_file_over_its_limit_is_refused_without_reading_it_whole() {
    let scratch = Scratch::new("limit");
    scratch.write("ten", [7u8; 10]);
    scratch.write("eleven", [7u8; 11]);
    assert_eq!(read_at_most(&scratch.path("ten"), 10).unwrap().len(), 10);
    let refused = read_at_most(&scratch.path("eleven"), 10).unwrap_err();
    assert_eq!(refused.kind(), std::io::ErrorKind::InvalidData);
}

//! `importer build` on a data folder built here (`docs/spec/content/import.md` §0): the client's files and the
//! importer's overrides in, every generated file out, the same bytes on every run, `--check` without writing.

use crate::capture::seen;
use crate::gamedata::{language, prepared, synthetic};
use crate::support::{Scratch, changed, snapshot};
use importer::capture::names;
use importer::cli::run;
use importer::maps::{MapIdRow, map_id_rows, name_id};
use std::ffi::OsString;
use std::fs;
use std::process::ExitCode;

fn build(scratch: &Scratch, check: bool) -> ExitCode {
    let mut args: Vec<OsString> = vec!["build".into()];
    if check {
        args.push("--check".into());
    }
    args.push(scratch.path("data").into());
    run(&args)
}

/// A data folder: the content of [`prepared`] with the client's files in `client/` (every language, the synthetic
/// grids, a `MapIDData.dat`) and a map override in `importer/`.
fn data(scratch: &Scratch) {
    prepared(scratch);
    fs::rename(scratch.path("content"), scratch.path("data")).unwrap();
    fs::rename(scratch.path("client"), scratch.path("data/client")).unwrap();
    // `prepared` wrote three languages into the old client folder; the other five here.
    let moved = Scratch::new("build-languages");
    for code in ["de", "es", "it", "pl", "tr"] {
        language(&moved, code, b"Wort");
    }
    for entry in fs::read_dir(moved.path("client/lang")).unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), scratch.path("data/client/lang").join(entry.file_name())).unwrap();
    }
    for grid in ["1", "2", "3", "4", "6", "7"] {
        scratch.write(
            &format!("data/client/maps/{grid}"),
            fs::read(synthetic().join(format!("grids/{grid}.bin"))).unwrap(),
        );
    }
    scratch.write(
        "data/client/dat/MapIDData.dat",
        "# map names\r\r1 2 1 4 zts10e\rDATA 0\r\r3 3 1 -1 zts11e\rDATA 0\r~\r",
    );
    // The capture: the town (map 1) and the field (map 2), a portal each way, a monster, an NPC with a shop and a
    // production list, a recipe, and a monster the client lacks (refused).
    let capture = [
        "at 1 1 5 5 2 0 0 1 -1".to_owned(),
        "c_map 0 1 1".to_owned(),
        "gp 22 6 2 -1 0 0".to_owned(),
        seen(3, 1, 10, 5, 5, 2, 0),
        seen(3, 999, 11, 6, 5, 2, 0),
        seen(2, 1, 20, 6, 6, 0, 1),
        "shop 2 20 1 0 3 Boutique".to_owned(),
        "shopping 0 0 2 20".to_owned(),
        "n_inv 2 20 0 100 1.0.2.-1.25 1.1.3.-1.7".to_owned(),
        "n_run 14 17 2 20".to_owned(),
        "m_list 2 4 -100".to_owned(),
        "pdtse 1 4".to_owned(),
        "m_list 3 1 1 2 -1".to_owned(),
        "at 1 2 3 10 2 0 7 1 -1".to_owned(),
        "c_map 0 2 1".to_owned(),
        "gp 2 10 1 -1 0 0".to_owned(),
        // The field's music (the seventh field of `at`): 7 twice, 8 once.
        "at 1 2 3 10 2 0 8 1 -1".to_owned(),
        "c_map 0 2 1".to_owned(),
        "at 1 2 3 10 2 0 7 1 -1".to_owned(),
        "c_map 0 2 1".to_owned(),
        // An instance map (excluded): not a base map.
        "at 1 3 3 10 2 0 9 1 -1".to_owned(),
        "c_map 0 3 1".to_owned(),
    ]
    .join("\n");
    scratch.write("data/client/packet.txt", capture);
    for (lang, text) in [("fr", "zts1e\tBoutique\r"), ("uk", "zts1e\tShop\r")] {
        scratch.write(&format!("data/client/lang/{}", names::file(lang, "npctalk")), text);
    }
    scratch.write("data/importer/capture/shops.toml", "[names]\n20 = \"Town Shop\"\n");
    scratch.write("data/importer/capture/exclude.toml", "maps = [3]\n");
    scratch.write(
        "data/importer/maps.toml",
        "[[map]]\nid = 1\nmusic = 1\nlinked = 5\n\n[[map]]\nid = 5\nclient_map = 1\nname_id = 1005\nmusic = 5\nflags = \
         [\"base\"]\nlinked = 1\n",
    );
}

#[test]
fn map_names_come_from_the_first_range_that_holds_the_map() {
    let rows = map_id_rows("#==\n1 2 1 4 zts10e\nDATA 0\n2 9 1 -1 zts11e\n12 12 0 7 zts12e\n");
    assert_eq!(
        rows,
        [
            MapIdRow {
                from: 1,
                to: 2,
                fourth: 4,
                text: 10
            },
            MapIdRow {
                from: 2,
                to: 9,
                fourth: -1,
                text: 11
            },
            MapIdRow {
                from: 12,
                to: 12,
                fourth: 7,
                text: 12
            },
        ]
    );
    // 2 is in two ranges: the first gives its name; a fourth column of -1 names none; no range, none.
    assert_eq!([1, 2, 5, 11, 12].map(|map| name_id(&rows, map)), [10, 10, 0, 0, 12]);
}

#[test]
fn build_writes_every_generated_file_and_check_finds_any_difference() {
    let scratch = Scratch::new("build");
    data(&scratch);
    assert_eq!(build(&scratch, true), ExitCode::FAILURE);
    assert_eq!(build(&scratch, false), ExitCode::SUCCESS);
    let loaded = content::load(&scratch.path("data")).unwrap_or_else(|refused| panic!("{refused}"));
    assert_eq!(loaded.items().len(), 4);
    let maps = fs::read_to_string(scratch.path("data/maps/maps.toml")).unwrap();
    assert!(maps.starts_with("# Generated by `importer build`"), "{maps}");
    // One map per grid, named from MapIDData.dat; the override's keys merged, its map without a grid added.
    assert!(
        maps.contains("[[map]]\nid = 1\nname_id = 10\nmusic = 1\nflags = [\"base\"]\nlinked = 5\n"),
        "{maps}"
    );
    // The music the capture's `at` gave (the most frequent), the override's over it; an excluded map is no base map.
    assert!(
        maps.contains("[[map]]\nid = 2\nname_id = 10\nmusic = 7\nflags = [\"base\"]\n"),
        "{maps}"
    );
    assert!(maps.contains("[[map]]\nid = 3\nname_id = 0\nmusic = 9\n\n"), "{maps}");
    assert!(
        maps.contains("[[map]]\nid = 5\nclient_map = 1\nname_id = 1005\n"),
        "{maps}"
    );
    assert_eq!(loaded.maps().len(), 7);
    let items = fs::read_to_string(scratch.path("data/items/00.toml")).unwrap();
    assert!(items.starts_with("# Generated by `importer build`"), "{items}");
    // The capture's files, checked against the content just generated: the monster the client lacks is left out.
    assert_eq!(loaded.portals().len(), 2);
    assert_eq!(loaded.recipes().all().len(), 1);
    let spawns = fs::read_to_string(scratch.path("data/spawns/1.toml")).unwrap();
    assert!(spawns.starts_with("# Generated by `importer build`"), "{spawns}");
    assert!(
        spawns.contains("id = 10\n") && !spawns.contains("id = 11\n"),
        "{spawns}"
    );
    let shops = fs::read_to_string(scratch.path("data/shops/1.toml")).unwrap();
    assert!(shops.contains("name = \"Town Shop\""), "{shops}");
    assert!(!scratch.path("data/shops/2.toml").exists());

    // The same inputs, the same bytes: a second build changes nothing, and the check passes.
    let before = snapshot(&scratch.path("data"));
    assert_eq!(build(&scratch, false), ExitCode::SUCCESS);
    assert_eq!(changed(&before, &snapshot(&scratch.path("data"))), Vec::<String>::new());
    assert_eq!(build(&scratch, true), ExitCode::SUCCESS);

    // A generated file edited, one missing, extra ones (one in a folder the content would refuse): the check fails
    // and writes nothing.
    scratch.write("data/bcards.toml", "# edited\n");
    fs::remove_file(scratch.path("data/grids/2.bin")).unwrap();
    scratch.write("data/items/99.toml", "");
    scratch.write("data/texts/xx/client.txt", "");
    let tampered = snapshot(&scratch.path("data"));
    assert_eq!(build(&scratch, true), ExitCode::FAILURE);
    assert_eq!(
        changed(&tampered, &snapshot(&scratch.path("data"))),
        Vec::<String>::new()
    );
    let built = importer::build::generate(&scratch.path("data")).unwrap_or_else(|problems| panic!("{problems:?}"));
    let found = importer::build::differences(&built, &scratch.path("data")).unwrap();
    assert!(
        found.contains(&("texts/xx/client.txt".to_owned(), importer::build::Difference::Extra)),
        "{found:?}"
    );
    // The build puts them back.
    assert_eq!(build(&scratch, false), ExitCode::SUCCESS);
    assert_eq!(changed(&before, &snapshot(&scratch.path("data"))), Vec::<String>::new());
}

#[test]
fn a_missing_client_file_or_a_bad_override_writes_nothing() {
    let scratch = Scratch::new("build-refused");
    data(&scratch);
    assert_eq!(build(&scratch, false), ExitCode::SUCCESS);
    let before = snapshot(&scratch.path("data"));
    fs::remove_file(scratch.path("data/client/lang/tr_conststring.dat")).unwrap();
    assert_eq!(build(&scratch, false), ExitCode::FAILURE);
    language(&scratch, "tr", b"Wort");
    fs::rename(
        scratch.path("client/lang/tr_conststring.dat"),
        scratch.path("data/client/lang/tr_conststring.dat"),
    )
    .unwrap();
    scratch.write("data/importer/maps.toml", "[[map]]\nid = 1\nmusic = \"loud\"\n");
    assert_eq!(build(&scratch, false), ExitCode::FAILURE);
    scratch.write("data/importer/maps.toml", "[[map]]\nmusic = 1\n");
    assert_eq!(build(&scratch, false), ExitCode::FAILURE);
    // A capture rule that is not one, or no capture: nothing written either.
    let maps = fs::read(scratch.path("data/importer/maps.toml")).unwrap();
    let exclude = fs::read(scratch.path("data/importer/capture/exclude.toml")).unwrap();
    scratch.write("data/importer/capture/exclude.toml", "maps = \"all\"\n");
    assert_eq!(build(&scratch, false), ExitCode::FAILURE);
    scratch.write("data/importer/capture/exclude.toml", exclude);
    let capture = fs::read(scratch.path("data/client/packet.txt")).unwrap();
    fs::remove_file(scratch.path("data/client/packet.txt")).unwrap();
    assert_eq!(build(&scratch, false), ExitCode::FAILURE);
    scratch.write("data/client/packet.txt", capture);
    scratch.write("data/importer/maps.toml", maps);
    // Only the inputs changed (the constant strings put back as they were).
    assert_eq!(
        changed(&before, &snapshot(&scratch.path("data"))),
        ["importer/maps.toml"]
    );
}

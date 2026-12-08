//! Loading a directory (`docs/spec/content/format.md`, "Layout"): what is read, what is refused, and where each
//! problem is reported.

use crate::support::{ROOM, Scratch, grid, problems, reasons};
use content::reload::ContentKind;
use content::{CellPos, ContentVersion, Grid, GridError, Reason};
use ids::MapId;
use std::io::ErrorKind;

const WORLD: &str = "\
[start]
map = 1
x = 1
y = 1
radius = 0

[safe]
map = 1
x = 2
y = 1

[base_speed]
adventurer = 14
swordsman = 14
archer = 15
mage = 13
martial_artist = 14

[walk]
base_distance = 5
distance_per_10_speed = 4
vehicle_margin = 3
cell_ms_at_speed_1 = 2500

[portals]
cooldown_ms = 2000
reach = 1

[maps]
idle_seconds = 300

[saves]
interval_seconds = 300

[economy]
npc_reach = 5
max_gold = 1000000000
sell_divisor = 20
durable_retry_ms = 10000
";

const ONE_MAP: &str = "\
[[map]]
id = 1
name_id = 7
music = 3
flags = [\"base\"]
";

fn room() -> Vec<u8> {
    Grid::from_text(ROOM).unwrap().to_bytes()
}

/// A directory with the format, the world, one map and its grid.
fn base(name: &str) -> Scratch {
    let scratch = Scratch::new(name);
    scratch
        .write("content.toml", "format = 6\n")
        .write("world.toml", WORLD)
        .write("maps/one.toml", ONE_MAP)
        .write("grids/1.bin", room());
    scratch
}

#[test]
fn a_directory_loads_as_the_first_version() {
    let scratch = base("loads");
    scratch
        .write("README.md", "not read")
        .write("drawings/1.txt", "not read either");
    scratch.write("maps/.hidden", "skipped").write("grids/.gitkeep", "");
    let content = content::load(scratch.root()).unwrap();
    assert_eq!(content.version(), ContentVersion::FIRST);
    let map = content.map(MapId::new(1)).unwrap();
    assert!(map.flags().is_base());
    assert_eq!((map.name_id(), map.music()), (7, 3));
    assert!(grid(&content, 1).is_walkable(CellPos::new(1, 1)));
    assert!(content.portals().is_empty());
    assert_eq!(
        content::load_version(scratch.root(), ContentVersion::new(9))
            .unwrap()
            .version()
            .get(),
        9
    );
}

/// The game data folder (`data/`) holds the importer's inputs beside the content: `client/` (the client's files, even
/// ones named as content files) and `importer/` are never read, so they change neither what loads nor its digest
/// (`docs/spec/content/import.md` §0).
#[test]
fn the_importers_inputs_beside_the_content_are_not_read() {
    let plain = base("inputs-plain");
    let with_inputs = base("inputs-beside");
    with_inputs
        .write("client/maps/1", "not a grid")
        .write("client/dat/Item.dat", "not read")
        .write("client/world.toml", "not = [toml")
        .write("importer/maps.toml", "[[map]]\nid = 1\nmusic = \"loud\"\n");
    let files = content::read_folder(with_inputs.root()).unwrap();
    let paths: Vec<&str> = files.iter().map(|(path, _)| path).collect();
    assert_eq!(paths, ["content.toml", "grids/1.bin", "maps/one.toml", "world.toml"]);
    assert_eq!(
        content::load(plain.root()).unwrap().digest(),
        content::load(with_inputs.root()).unwrap().digest()
    );
}

#[test]
fn a_document_that_does_not_parse_is_reported_at_its_line() {
    let scratch = base("syntax");
    scratch.write(
        "maps/two.toml",
        "# two maps\n[[map]]\nid = 2\nname_id = 1\nmusic = 1\ncolour = 3\n",
    );
    scratch.write("portals/bad.toml", "[[portal]]\nid = \"one\"\n");
    let refused = content::load(scratch.root()).unwrap_err();
    let found = problems(&refused);
    assert_eq!(found.len(), 2, "{refused}");
    assert_eq!((found[0].0.as_str(), found[0].1), ("maps/two.toml", Some(6)));
    assert!(
        matches!(&found[0].3, Reason::Syntax(message) if message.contains("colour")),
        "{refused}"
    );
    assert_eq!((found[1].0.as_str(), found[1].1), ("portals/bad.toml", Some(2)));
}

#[test]
fn a_problem_of_a_definition_names_the_line_of_its_entry() {
    let scratch = base("entry-lines");
    let portals = "\
# Fine.
[[portal]]
id = 1
map = 1
x = 1
y = 1
to_map = 1
to_x = 2
to_y = 1
type = -1

# Leads into the pillar.
[[portal]]
id = 2
map = 1
x = 1
y = 2
to_map = 1
to_x = 3
to_y = 2
type = -1
";
    scratch.write("portals/a.toml", portals);
    let refused = content::load(scratch.root()).unwrap_err();
    let cell = CellPos::new(3, 2);
    assert_eq!(
        problems(&refused),
        [(
            "portals/a.toml".to_owned(),
            Some(13),
            Some("to_x"),
            Reason::NotWalkable {
                map: MapId::new(1),
                cell
            }
        )]
    );
    assert_eq!(
        refused.to_string(),
        "the content is refused (1 problem):\n  portals/a.toml:13 (to_x): cell (3, 2) of map 1 is not walkable"
    );
}

#[test]
fn files_are_read_in_name_order_and_ids_are_unique_across_files() {
    let scratch = base("order");
    scratch.write("maps/b.toml", "[[map]]\nid = 1\nname_id = 2\nmusic = 2\n");
    scratch.write(
        "maps/a.toml",
        "[[map]]\nid = 1\nname_id = 1\nmusic = 1\nflags = [\"base\"]\n",
    );
    let refused = content::load(scratch.root()).unwrap_err();
    // `a.toml` comes first, so `b.toml` and then `one.toml` repeat it.
    assert_eq!(
        problems(&refused)
            .iter()
            .map(|p| (p.0.as_str(), p.1, p.3.clone()))
            .collect::<Vec<_>>(),
        [
            (
                "maps/b.toml",
                Some(1),
                Reason::Duplicate {
                    kind: ContentKind::Map,
                    id: 1
                }
            ),
            (
                "maps/one.toml",
                Some(1),
                Reason::Duplicate {
                    kind: ContentKind::Map,
                    id: 1
                }
            ),
        ]
    );
}

#[test]
fn content_without_world_settings_is_refused() {
    let scratch = Scratch::new("no-world");
    scratch
        .write("content.toml", "format = 6")
        .write("maps/one.toml", ONE_MAP)
        .write("grids/1.bin", room());
    let refused = content::load(scratch.root()).unwrap_err();
    assert_eq!(
        problems(&refused),
        [("world.toml".to_owned(), None, None, Reason::MissingWorld)]
    );
}

#[test]
fn a_file_not_of_its_folders_kind_is_refused() {
    let scratch = base("unexpected");
    scratch
        .write("maps/notes.md", "")
        .write("grids/01.bin", room())
        .write("grids/1.grid", room())
        .write("grids/65536.bin", room())
        .write("grids/town.bin", room());
    let refused = content::load(scratch.root()).unwrap_err();
    let files: Vec<_> = problems(&refused).into_iter().map(|p| (p.0, p.3)).collect();
    let unexpected = |file: &str| (file.to_owned(), Reason::UnexpectedFile);
    // Maps, then grids, each folder in name order.
    assert_eq!(
        files,
        [
            unexpected("maps/notes.md"),
            unexpected("grids/01.bin"),
            unexpected("grids/1.grid"),
            unexpected("grids/65536.bin"),
            unexpected("grids/town.bin"),
        ]
    );
}

/// A subfolder cannot be read as a file: the folder is refused before anything is checked.
#[test]
fn a_subfolder_of_a_content_folder_is_refused_when_read() {
    let scratch = base("subfolder");
    scratch
        .write("portals/nested/x.toml", "")
        .write("maps/broken.toml", "not toml");
    let refused = content::load(scratch.root()).unwrap_err();
    assert_eq!(
        problems(&refused),
        [("portals/nested".to_owned(), None, None, Reason::UnexpectedFile)]
    );
    // Named as a grid no map uses: not read, still refused.
    let scratch = base("grid-folder");
    scratch.write("grids/7.bin/x", "");
    let refused = content::load(scratch.root()).unwrap_err();
    assert_eq!(
        problems(&refused),
        [("grids/7.bin".to_owned(), None, None, Reason::UnexpectedFile)]
    );
}

#[test]
fn only_the_grids_of_defined_maps_are_read() {
    let scratch = base("unused-grids");
    // Not a grid, but no map uses client map 2: never read, not in the version.
    scratch.write("grids/2.bin", b"broken");
    let loaded = content::load(scratch.root()).unwrap();
    assert!(loaded.source().file("grids/2.bin").is_none());
    assert!(loaded.source().file("grids/1.bin").is_some());
    assert!(
        content::read_folder(scratch.root())
            .unwrap()
            .get("grids/2.bin")
            .is_none()
    );
    // A map on client map 2: its grid is read and refused once, without a second problem for the map.
    scratch.write(
        "maps/two.toml",
        "[[map]]\nid = 5\nclient_map = 2\nname_id = 1\nmusic = 1\n",
    );
    let refused = content::load(scratch.root()).unwrap_err();
    assert_eq!(
        problems(&refused),
        [(
            "grids/2.bin".to_owned(),
            None,
            None,
            Reason::Grid(GridError::WrongLength {
                width: 29282,
                height: 27503,
                cells: 2
            })
        )]
    );
}

#[test]
fn a_missing_root_is_one_read_problem() {
    let scratch = Scratch::new("missing-root");
    let refused = content::load(&scratch.root().join("nowhere")).unwrap_err();
    assert_eq!(reasons(&refused), [Reason::Read(ErrorKind::NotFound)]);
}

/// Council round 1 of Phase 2: a `world.toml` that does not parse was reported twice, once for its syntax and once as
/// missing. It is reported once, where it is wrong.
#[test]
fn a_world_file_that_does_not_parse_is_not_also_missing() {
    let scratch = Scratch::new("broken-world");
    scratch
        .write("content.toml", "format = 6")
        .write("maps/one.toml", ONE_MAP)
        .write("grids/1.bin", room())
        .write("world.toml", "[start\nmap = 1\n");
    let refused = content::load(scratch.root()).unwrap_err();
    let found = problems(&refused);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "world.toml");
    assert_ne!(found[0].3, Reason::MissingWorld);
}

/// `docs/spec/content/format.md` §1: a folder of another format, or without one, is one problem, whatever else its
/// files hold.
#[test]
fn content_of_another_format_is_one_problem() {
    let scratch = base("format");
    scratch.write("maps/broken.toml", "not toml");
    let format = |refused: &content::Refused| problems(refused);
    scratch.write("content.toml", "format = 1\nnew_key = true\n");
    let refused = content::load(scratch.root()).unwrap_err();
    assert_eq!(
        format(&refused),
        [(
            "content.toml".to_owned(),
            None,
            Some("format"),
            Reason::Format { found: Some(1) }
        )]
    );
    assert_eq!(
        refused.to_string(),
        "the content is refused (1 problem):\n  content.toml (format): this server reads content format 6; the content \
         says format 1"
    );
    scratch.write("content.toml", "version = 1\n");
    assert_eq!(
        reasons(&content::load(scratch.root()).unwrap_err()),
        [Reason::Format { found: None }]
    );
    std::fs::remove_file(scratch.root().join("content.toml")).unwrap();
    assert_eq!(
        reasons(&content::load(scratch.root()).unwrap_err()),
        [Reason::Format { found: None }]
    );
    // Format 2 with a key it does not have: a syntax problem of the file, alone.
    scratch.write("content.toml", "format = 6\nname = \"x\"\n");
    let refused = content::load(scratch.root()).unwrap_err();
    assert!(
        matches!(&reasons(&refused)[..], [Reason::Syntax(message)] if message.contains("name")),
        "{refused}"
    );
}

/// `read_folder_with` reads the files `read_folder_under` reads, in its order, through the reader it is given, and
/// lists the grids no map uses without reading them; the grids a map draws on are those of the bytes the reader
/// answers, with the overlay on top. The reader's error is the file's problem, and `NotFound` for a root file means
/// the file is not there.
#[test]
fn a_folder_read_with_another_reader_asks_it_for_each_file_in_order() {
    let scratch = base("reader");
    scratch
        .write("portals/a.toml", "")
        .write("README.md", "not content")
        .write("maps/.hidden.toml", "skipped")
        .write("grids/2.bin", room())
        .write("grids/3.bin", room());
    let relative = |path: &std::path::Path| path.strip_prefix(scratch.root()).unwrap().display().to_string();
    let mut asked = Vec::new();
    let mut listed = Vec::new();
    let mut over = content::ChangeSet::new();
    over.write("maps/two.toml", ONE_MAP.replace("id = 1", "id = 2").into_bytes());
    let files = content::read_folder_with(
        scratch.root(),
        &over,
        None,
        &mut |path| {
            asked.push(relative(path));
            if path.ends_with("world.toml") {
                return Err(ErrorKind::NotFound.into());
            }
            std::fs::read(path).map(std::sync::Arc::from)
        },
        &mut |path| listed.push(relative(path)),
    )
    .unwrap();
    assert_eq!(
        asked,
        [
            "content.toml",
            "world.toml",
            "classes.toml",
            "formula.toml",
            "bcards.toml",
            "progression.toml",
            "specialists.toml",
            "companions.toml",
            "dialogs.toml",
            "recipes.toml",
            "social.toml",
            "families.toml",
            "bazaar.toml",
            "maps/one.toml",
            "portals/a.toml",
            "grids/1.bin",
            "grids/2.bin"
        ]
    );
    assert_eq!(listed, ["grids/3.bin"], "a grid no map uses is listed, not read");
    let paths: Vec<_> = files.iter().map(|(path, _)| path).collect();
    assert_eq!(
        paths,
        [
            "content.toml",
            "grids/1.bin",
            "grids/2.bin",
            "maps/one.toml",
            "portals/a.toml"
        ]
    );
    let refused = content::read_folder_with(
        scratch.root(),
        &content::ChangeSet::new(),
        None,
        &mut |path| {
            if path.ends_with("maps/one.toml") {
                Err(ErrorKind::PermissionDenied.into())
            } else {
                std::fs::read(path).map(std::sync::Arc::from)
            }
        },
        &mut |_| {},
    )
    .unwrap_err();
    assert_eq!(
        problems(&refused),
        [(
            "maps/one.toml".to_owned(),
            None,
            None,
            Reason::Read(ErrorKind::PermissionDenied)
        )]
    );
}

/// The grids a map draws on are found in the version's own parsed documents when it holds the same map files (a rescan
/// of an unchanged folder parses no map), and in the folder's when they differ.
#[test]
fn a_known_source_gives_the_grids_of_its_unchanged_maps() {
    let scratch = base("known");
    scratch.write("grids/2.bin", room());
    let known = content::load(scratch.root()).unwrap();
    let read = |known: Option<&content::Source>| {
        let files = content::read_folder_with(
            scratch.root(),
            &content::ChangeSet::new(),
            known,
            &mut |path| {
                // The bytes the version holds, as a rescan shares them.
                let relative = path.strip_prefix(scratch.root()).unwrap().to_str().unwrap().to_owned();
                match known.and_then(|known| known.file(&relative)) {
                    Some(bytes) if **bytes == *std::fs::read(path)? => Ok(std::sync::Arc::clone(bytes)),
                    _ => std::fs::read(path).map(std::sync::Arc::from),
                }
            },
            &mut |_| {},
        )
        .unwrap();
        files.iter().map(|(path, _)| path.to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(read(Some(known.source())), read(None));
    assert!(read(Some(known.source())).contains(&"grids/1.bin".to_owned()));
    // The folder's map moves to grid 2: the folder's bytes count, not the version's.
    scratch.write("maps/one.toml", ONE_MAP.replace("id = 1\n", "id = 1\nclient_map = 2\n"));
    let moved = read(Some(known.source()));
    assert!(
        moved.contains(&"grids/2.bin".to_owned()) && !moved.contains(&"grids/1.bin".to_owned()),
        "{moved:?}"
    );
}

/// `texts/` holds one folder per language: a folder named for no language is refused, even empty; a hidden file in a
/// language folder is no content, whether the folder is loaded or a change set writes it.
#[test]
fn text_folders_are_languages_and_hidden_files_are_skipped_alike() {
    let scratch = base("text-folders");
    std::fs::create_dir_all(scratch.root().join("texts/xx")).unwrap();
    let refused = content::load(scratch.root()).unwrap_err();
    assert_eq!(
        problems(&refused),
        [("texts/xx".to_owned(), None, None, Reason::UnexpectedFile)]
    );
    let scratch = base("hidden-text");
    scratch.write("texts/uk/.notes.txt", "not a text file");
    let loaded = content::load(scratch.root()).unwrap();
    let mut changes = content::ChangeSet::new();
    changes.write("texts/uk/.notes.txt", b"not a text file".to_vec());
    let prepared = content::prepare(&loaded, changes).unwrap();
    assert!(prepared.changes().is_empty());
}

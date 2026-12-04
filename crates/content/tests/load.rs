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
        .write("content.toml", "format = 1\n")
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
        .write("content.toml", "format = 1")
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
}

#[test]
fn only_the_grids_of_defined_maps_are_read() {
    let scratch = base("unused-grids");
    // Not a grid, but no map uses client map 2: never read.
    scratch.write("grids/2.bin", b"broken");
    assert!(content::load(scratch.root()).is_ok());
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
        .write("content.toml", "format = 1")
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
    scratch.write("content.toml", "format = 2\nnew_key = true\n");
    let refused = content::load(scratch.root()).unwrap_err();
    assert_eq!(
        format(&refused),
        [(
            "content.toml".to_owned(),
            None,
            Some("format"),
            Reason::Format { found: Some(2) }
        )]
    );
    assert_eq!(
        refused.to_string(),
        "the content is refused (1 problem):\n  content.toml (format): this server reads content format 1; the content \
         says format 2"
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
    // Format 1 with a key it does not have: a syntax problem of the file, alone.
    scratch.write("content.toml", "format = 1\nname = \"x\"\n");
    let refused = content::load(scratch.root()).unwrap_err();
    assert!(
        matches!(&reasons(&refused)[..], [Reason::Syntax(message)] if message.contains("name")),
        "{refused}"
    );
}

/// `read_folder_with` reads the files `read_folder` reads, in its order, through the reader it is given; the reader's
/// error is the file's problem, and `NotFound` for a root file means the file is not there.
#[test]
fn a_folder_read_with_another_reader_asks_it_for_each_file_in_order() {
    let scratch = base("reader");
    scratch
        .write("portals/a.toml", "")
        .write("README.md", "not content")
        .write("maps/.hidden.toml", "skipped");
    let mut asked = Vec::new();
    let files = content::read_folder_with(scratch.root(), &mut |path| {
        let relative = path.strip_prefix(scratch.root()).unwrap().to_owned();
        asked.push(relative.display().to_string());
        if relative.as_os_str() == "world.toml" {
            return Err(ErrorKind::NotFound.into());
        }
        Ok(std::sync::Arc::from(&b"x"[..]))
    })
    .unwrap();
    assert_eq!(
        asked,
        [
            "content.toml",
            "world.toml",
            "maps/one.toml",
            "portals/a.toml",
            "grids/1.bin"
        ]
    );
    let paths: Vec<_> = files
        .iter()
        .map(|(path, bytes)| (path, bytes.map(|b| b.len())))
        .collect();
    assert_eq!(
        paths,
        [
            ("content.toml", Some(1)),
            ("grids/1.bin", Some(1)),
            ("maps/one.toml", Some(1)),
            ("portals/a.toml", Some(1)),
        ]
    );
    let refused = content::read_folder_with(scratch.root(), &mut |path| {
        if path.ends_with("maps/one.toml") {
            Err(ErrorKind::PermissionDenied.into())
        } else {
            std::fs::read(path).map(std::sync::Arc::from)
        }
    })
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

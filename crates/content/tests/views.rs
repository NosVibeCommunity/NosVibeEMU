//! Views (`docs/spec/content/reload.md` §3, decision D38): a reader sees only the parts it declared, an undeclared read
//! does not compile, and a read log notes who read what at which version.

use crate::support::{synthetic, two_rooms};
use content::reload::{ContentPart, ReadDeclaration, ReloadPolicy, declares, distinct_parts};
use content::{ChangeSet, ContentVersion, Declared, PinnedView, ReadLog, ReadRecord, View};
use ids::{Class, MapId, PortalId};
use std::path::PathBuf;
use std::process::Command;

content::declare_reads!(
    /// A reader of grids and portals now, of base speeds pinned.
    struct Walker {
        MapGrid: ReadAtUse,
        Portals: Reconcile, // keeps something derived
        BaseSpeed: Pin,
    }
);

content::declare_reads!(
    struct Everything {
        MapGrid: ReadAtUse,
        MapAttributes: ReadAtUse,
        Portals: ReadAtUse,
        WorldSettings: ReadAtUse,
        BaseSpeed: ReadAtUse,
    }
);

#[test]
fn a_declaration_lists_its_parts_and_policies() {
    assert_eq!(
        Walker::READS,
        [
            ReadDeclaration {
                part: ContentPart::MapGrid,
                policy: ReloadPolicy::ReadAtUse
            },
            ReadDeclaration {
                part: ContentPart::Portals,
                policy: ReloadPolicy::Reconcile
            },
            ReadDeclaration {
                part: ContentPart::BaseSpeed,
                policy: ReloadPolicy::Pin
            },
        ]
    );
    assert!(declares(Walker::READS, ContentPart::Portals, false));
    assert!(!declares(Walker::READS, ContentPart::Portals, true));
    assert!(declares(Walker::READS, ContentPart::BaseSpeed, true));
    assert!(!declares(Walker::READS, ContentPart::BaseSpeed, false));
    assert!(!declares(Walker::READS, ContentPart::WorldSettings, false));
    assert!(distinct_parts(Everything::READS));
    let twice = [Walker::READS[0], Walker::READS[1], Walker::READS[0]];
    assert!(!distinct_parts(&twice));
}

#[test]
fn a_view_reads_its_version() {
    let content = synthetic();
    let view: View<'_, Everything> = content.view();
    let (town, twin) = (MapId::new(1), MapId::new(5));
    assert_eq!(view.version(), ContentVersion::FIRST);
    assert_eq!(view.client_map(twin), Some(town));
    assert_eq!(view.grid(twin).map(content::Grid::width), Some(24));
    assert_eq!(view.map(twin).and_then(content::MapAttributesRef::linked), Some(town));
    assert_eq!(view.portals_on(town).len(), 2);
    assert_eq!(
        view.portal(PortalId::new(3)).map(content::PortalDef::map),
        Some(MapId::new(2))
    );
    assert_eq!(view.world().portal_reach(), 1);
    assert_eq!(view.base_speed(Class::Archer), 15);
    assert!(view.grid(MapId::new(99)).is_none() && view.map(MapId::new(99)).is_none());
}

/// D47: with a log, every read is noted for its reader, part and version, pinned reads apart; without one, nothing.
#[test]
fn a_read_log_notes_each_read_with_its_version() {
    let first = synthetic();
    let mut changes = ChangeSet::new();
    let world = String::from_utf8(first.source().file("world.toml").unwrap().to_vec()).unwrap();
    changes.write("world.toml", world.replace("mage = 13", "mage = 12").into_bytes());
    let second = content::prepare(&first, changes).unwrap().into_content();

    let declarations = Walker::READS.iter().map(|declaration| ("walker", declaration));
    let log = ReadLog::new(declarations);
    let town = MapId::new(1);
    let _ = View::<Walker>::new(&second).grid(town); // not noted
    let now = View::<Walker>::noted(&second, &log, "walker");
    let _ = now.grid(town);
    let _ = now.portals_on(town);
    let _ = now.portals_on(town);
    let old = View::<Walker>::noted(&first, &log, "walker");
    let _ = old.grid(town);
    let pinned = PinnedView::<Walker>::noted(&first, &log, "walker");
    assert_eq!(pinned.base_speed(Class::Mage), 13);
    let record = |part| log.records().find(|record| record.part == part).unwrap();
    let (one, two) = (Some(ContentVersion::new(1)), Some(ContentVersion::new(2)));
    assert_eq!(
        record(ContentPart::MapGrid),
        ReadRecord {
            reader: "walker",
            part: ContentPart::MapGrid,
            pinned: false,
            reads: 2,
            oldest: one,
            newest: two
        }
    );
    assert_eq!(
        (record(ContentPart::Portals).reads, record(ContentPart::Portals).oldest),
        (2, two)
    );
    let speed = record(ContentPart::BaseSpeed);
    assert_eq!((speed.pinned, speed.reads, speed.newest), (true, 1, one));
    assert_eq!(log.stray(), (0, None));

    // A reader the log does not know: counted apart.
    let _ = View::<Walker>::noted(&second, &log, "stranger").grid(town);
    assert_eq!(log.stray(), (1, Some(("stranger", ContentPart::MapGrid))));
    log.clear();
    assert!(log.records().all(|record| record.reads == 0 && record.oldest.is_none()));
    assert_eq!(log.stray(), (0, None));
    // Old versions stay readable through a view as long as something holds them.
    assert_eq!(View::<Everything>::new(&first).base_speed(Class::Mage), 13);
    assert_eq!(View::<Everything>::new(&second).base_speed(Class::Mage), 12);
}

/// The folders of built libraries of the profile this test binary was built in: `deps/` (cargo's classic layout) and
/// every `build/<crate>/<hash>/out/` (its build-dir layout).
fn library_folders() -> Vec<PathBuf> {
    let exe = std::env::current_exe().unwrap();
    let profile = exe
        .ancestors()
        .find(|folder| folder.join("deps").is_dir() || folder.join("build").is_dir())
        .expect("the test binary is under a cargo profile folder");
    let mut folders = vec![profile.join("deps")];
    if let Ok(crates) = std::fs::read_dir(profile.join("build")) {
        for builds in crates
            .flatten()
            .filter_map(|krate| std::fs::read_dir(krate.path()).ok())
        {
            folders.extend(builds.flatten().map(|build| build.path().join("out")));
        }
    }
    folders.retain(|folder| folder.is_dir());
    folders
}

/// The newest built library `name` among `folders`: the one this test binary links.
fn library(folders: &[PathBuf], name: &str) -> PathBuf {
    let prefix = format!("lib{name}-");
    folders
        .iter()
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flatten()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            let file = path.file_name().unwrap().to_str().unwrap_or_default();
            file.starts_with(&prefix) && file.ends_with(".rlib")
        })
        .max_by_key(|path| path.metadata().unwrap().modified().unwrap())
        .unwrap_or_else(|| panic!("no {prefix}*.rlib was built"))
}

/// Compiles `source` as a library crate against `content` and `ids`, through code generation (a view's check that a
/// part is listed runs when its accessor is instantiated); the compiler's messages when it fails.
fn compile(name: &str, source: &str) -> Result<(), String> {
    let folders = library_folders();
    let dir = std::env::temp_dir().join(format!("nosvibe-views-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("lib.rs");
    std::fs::write(&file, source).unwrap();
    let mut rustc = Command::new("rustc");
    rustc
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "--edition",
            "2024",
            "--crate-type",
            "lib",
            "--crate-name",
            "probe_views",
            "--emit",
            "link",
        ])
        .arg("--out-dir")
        .arg(&dir);
    for folder in &folders {
        rustc.arg("-L").arg(format!("dependency={}", folder.display()));
    }
    let output = rustc
        .arg("--extern")
        .arg(format!("content={}", library(&folders, "content").display()))
        .arg("--extern")
        .arg(format!("ids={}", library(&folders, "ids").display()))
        .arg(&file)
        .output()
        .expect("rustc runs");
    let _ = std::fs::remove_dir_all(&dir);
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into_owned())
    }
}

/// D38, the council's check: a read of a part the reader did not declare does not compile, nor does a read at the
/// wrong policy, a part declared twice, or a view trait implemented by hand without the declaration.
#[test]
fn an_undeclared_read_does_not_compile() {
    const DECLARED: &str = "
        content::declare_reads!(pub struct Reads {
            MapGrid: ReadAtUse, Portals: Reconcile, BaseSpeed: Pin, ItemStats: Reconcile, Texts: ReadAtUse, Cards: Pin
        });
        pub fn reads(view: content::View<'_, Reads>, pinned: content::PinnedView<'_, Reads>) -> usize {
            let _ = view.grid(ids::MapId::new(1));
            let _ = pinned.base_speed(ids::Class::Mage);
            let _ = view.item(ids::ItemVnum::new(1)).map(|item| item.level);
            let _ = view.text(content::Lang::De, ids::TextKey::new(ids::TextTable::Item, 1));
            let _ = pinned.card(ids::CardId::new(1));
            view.portals_on(ids::MapId::new(1)).len()
        }
    ";
    compile("declared", DECLARED).unwrap_or_else(|errors| panic!("the declared reads compile:\n{errors}"));

    let refused = [
        (
            "undeclared",
            "content::declare_reads!(pub struct Reads { MapGrid: ReadAtUse });
             pub fn music(view: content::View<'_, Reads>) -> Option<u32> {
                 view.map(ids::MapId::new(1)).map(content::MapAttributesRef::music)
             }",
            "ReadsNow<content::parts::MapAttributes>` is not satisfied",
        ),
        (
            "undeclared-item-attributes",
            "content::declare_reads!(pub struct Reads { ItemStats: Reconcile });
             pub fn price(view: content::View<'_, Reads>) -> Option<u64> {
                 view.item_attributes(ids::ItemVnum::new(1)).map(|item| item.price)
             }",
            "ReadsNow<content::parts::ItemAttributes>` is not satisfied",
        ),
        (
            "undeclared-template",
            "content::declare_reads!(pub struct Reads { Skills: ReadAtUse });
             pub fn text(view: content::View<'_, Reads>, id: content::effects::BCardId) -> bool {
                 view.template(id, content::effects::Sign::X1, content::Lang::Uk).is_some()
             }",
            "ReadsNow<content::parts::Texts>` is not satisfied",
        ),
        (
            "pinned-read-now",
            "content::declare_reads!(pub struct Reads { BaseSpeed: Pin });
             pub fn speed(view: content::View<'_, Reads>) -> u8 { view.base_speed(ids::Class::Mage) }",
            "ReadsNow<content::parts::BaseSpeed>` is not satisfied",
        ),
        (
            "now-read-pinned",
            "content::declare_reads!(pub struct Reads { MapGrid: ReadAtUse });
             pub fn grid(view: content::PinnedView<'_, Reads>) -> bool { view.grid(ids::MapId::new(1)).is_some() }",
            "ReadsPinned<content::parts::MapGrid>` is not satisfied",
        ),
        (
            "twice",
            "content::declare_reads!(pub struct Reads { MapGrid: ReadAtUse, MapGrid: Pin });",
            "a part is declared twice",
        ),
        (
            "unknown-policy",
            "content::declare_reads!(pub struct Reads { MapGrid: Sometimes });",
            "no rules expected",
        ),
        (
            "whole-map",
            "pub fn same(a: &content::MapDef, b: &content::MapDef) -> bool { a == b }",
            "MapDef` does not implement `PartialEq`",
        ),
        (
            "whole-item",
            "pub fn same(a: &content::ItemDef, b: &content::ItemDef) -> bool { a == b }",
            "ItemDef` does not implement `PartialEq`",
        ),
        (
            "whole-world",
            "pub fn same(a: &content::WorldSettings, b: &content::WorldSettings) -> bool { a == b }",
            "WorldSettings` does not implement `PartialEq`",
        ),
        (
            "by-hand",
            "pub struct Sneaky;
             impl content::Declared for Sneaky { const READS: &'static [content::reload::ReadDeclaration] = &[]; }
             impl content::ReadsNow<content::parts::Portals> for Sneaky {}
             pub fn portal(view: content::View<'_, Sneaky>) -> bool { view.portal(ids::PortalId::new(1)).is_some() }",
            "does not list this part",
        ),
    ];
    for (name, source, expected) in refused {
        let errors = compile(name, source).err().unwrap_or_else(|| panic!("{name} compiles"));
        assert!(errors.contains(expected), "{name}: no {expected:?} in\n{errors}");
    }
}

#[test]
fn a_view_is_free_to_copy_and_names_its_reader() {
    let content = two_rooms().build().unwrap();
    let view: View<'_, Walker> = content.view();
    let copy = view;
    assert_eq!(copy.version(), view.version());
    assert!(format!("{view:?}").contains("Walker"));
}

/// D38, council P3A r2: what a view gives compares as its part alone. A reader of the world settings sees no change of
/// the base speeds, a reader of the attributes none of the grid, even by comparing two versions' values.
#[test]
fn a_views_values_compare_as_their_part_alone() {
    let first = synthetic();
    let edit = |path: &str, from: &str, to: &str| {
        let text = String::from_utf8(first.source().file(path).unwrap().to_vec()).unwrap();
        assert!(text.contains(from), "{path}: {from}");
        let mut changes = ChangeSet::new();
        changes.write(path, text.replacen(from, to, 1).into_bytes());
        content::prepare(&first, changes).unwrap().into_content()
    };
    let faster = edit("world.toml", "mage = 13", "mage = 12");
    let (before, after) = (View::<Everything>::new(&first), View::<Everything>::new(&faster));
    assert_ne!(before.base_speed(Class::Mage), after.base_speed(Class::Mage));
    assert_eq!(
        before.world(),
        after.world(),
        "the base speeds are not part of the world settings"
    );
    assert!(!format!("{:?}", after.world()).contains("base_speed"));

    // The town's grid with its walkable cell (1, 1) blocked: the attributes compare equal, the grid does not.
    let mut grid = first.source().file("grids/1.bin").unwrap().to_vec();
    let width = usize::from(View::<Everything>::new(&first).grid(MapId::new(1)).unwrap().width());
    grid[content::Grid::HEADER_LEN + width + 1] |= content::CellFlags::NOT_WALKABLE;
    let mut changes = ChangeSet::new();
    changes.write("grids/1.bin", grid);
    let blocked = content::prepare(&first, changes).unwrap().into_content();
    let town = MapId::new(1);
    let (before, after) = (View::<Everything>::new(&first), View::<Everything>::new(&blocked));
    assert_ne!(before.grid(town), after.grid(town));
    assert_eq!(
        before.map(town),
        after.map(town),
        "the grid is not part of the attributes"
    );
    // A change of the attributes is seen.
    let louder = edit("maps/maps.toml", "music = 1\n", "music = 7\n");
    assert_ne!(before.map(town), View::<Everything>::new(&louder).map(town));
}

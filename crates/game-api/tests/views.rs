//! Views and pins through the context (`docs/spec/content/reload.md` §3–4, decisions D38 and D51): a system reads
//! through the declaration it registered and no other, and a pin keeps its version for the system that made it.

use content::{CellPos, Content, ContentBuilder, ContentVersion, Grid, MapDoc, MapFlag, ReadLog};
use game_api::{Ctx, CtxParts, Pins, Queue, TimerEdits};
use ids::MapId;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use world::{GameTime, Rng, Timers, World};

content::declare_reads!(
    struct Reads {
        MapGrid: ReadAtUse,
        WorldSettings: Pin,
    }
);
content::declare_reads!(
    struct Other {
        MapGrid: ReadAtUse,
    }
);

const TOWN: MapId = MapId::new(1);

fn content(cells: &str) -> Arc<Content> {
    Arc::new(
        ContentBuilder::new(content::testing::world_doc(1, (0, 0)))
            .grid(1, Grid::from_text(cells).unwrap())
            .map(MapDoc {
                flags: vec![MapFlag::Base],
                ..MapDoc::new(1, 1001, 1)
            })
            .build()
            .unwrap(),
    )
}

/// What the engine lends a context, owned by the test.
struct Lent {
    world: World,
    rng: Rng,
    timers: Timers<game_api::Scheduled>,
    edits: TimerEdits,
    pins: Pins,
    queue: Queue,
    text: String,
    settled: Option<game_api::SettledAnswer>,
    registry: game_api::Registry,
}

impl Lent {
    fn new() -> Self {
        Self {
            world: World::new(),
            rng: Rng::seeded(1),
            timers: Timers::new(),
            edits: TimerEdits::new(),
            pins: Pins::new(),
            queue: Queue::new(),
            text: String::new(),
            settled: None,
            registry: game_api::RegistryBuilder::new().build().unwrap(),
        }
    }

    /// Runs `f` as the code of `system`, which registered `reader`, on `content`.
    fn run<R>(
        &mut self,
        system: &'static str,
        reader: Option<core::any::TypeId>,
        content: &Arc<Content>,
        log: Option<&ReadLog>,
        now: u64,
        f: impl FnOnce(&mut Ctx<'_>) -> R,
    ) -> R {
        let mut ctx = Ctx::new(CtxParts {
            system,
            now: GameTime::ZERO.plus_millis(now),
            content,
            previous: None,
            reader,
            read_log: log,
            world: &mut self.world,
            rng: &mut self.rng,
            timers: &mut self.timers,
            edits: &mut self.edits,
            pins: &mut self.pins,
            queue: &mut self.queue,
            text: &mut self.text,
            settled: &mut self.settled,
            listing: None,
            registry: &self.registry,
        });
        f(&mut ctx)
    }
}

fn reader<R: 'static>() -> Option<core::any::TypeId> {
    Some(core::any::TypeId::of::<R>())
}

#[test]
fn a_system_reads_through_the_declaration_it_registered_and_no_other() {
    let content = content("..\n#.");
    let mut lent = Lent::new();
    let walkable = lent.run("walker", reader::<Reads>(), &content, None, 0, |ctx| {
        ctx.view::<Reads>()
            .grid(TOWN)
            .map(|grid| grid.is_walkable(CellPos::new(0, 1)))
    });
    assert_eq!(walkable, Some(false));

    // Another declaration in the same crate, not registered: refused at once, as a panic the shard contains.
    let refused = catch_unwind(AssertUnwindSafe(|| {
        lent.run("walker", reader::<Reads>(), &content, None, 0, |ctx| {
            ctx.view::<Other>().grid(TOWN).is_some()
        })
    }));
    let message = refused.unwrap_err();
    let message = message.downcast_ref::<String>().unwrap();
    assert!(
        message.contains("system `walker`") && message.contains("Other"),
        "{message}"
    );

    // A system that registered no declaration reads nothing.
    let refused = catch_unwind(AssertUnwindSafe(|| {
        lent.run("mute", None, &content, None, 0, |ctx| ctx.view::<Reads>().version())
    }));
    assert!(refused.is_err());

    // Outside a reconcile there is no previous version.
    let previous = lent.run("walker", reader::<Reads>(), &content, None, 0, |ctx| {
        ctx.previous_view::<Reads>().is_none()
    });
    assert!(previous);
}

#[test]
fn views_note_their_reads_under_the_running_system_when_a_log_is_attached() {
    let content = content("..");
    let reads = [content::reload::ReadDeclaration {
        part: content::reload::ContentPart::MapGrid,
        policy: content::reload::ReloadPolicy::ReadAtUse,
    }];
    let log = ReadLog::new(reads.iter().map(|declaration| ("walker", declaration)));
    let mut lent = Lent::new();
    lent.run("walker", reader::<Reads>(), &content, Some(&log), 0, |ctx| {
        let _ = ctx.view::<Reads>().client_map(TOWN);
    });
    let records: Vec<_> = log.records().map(|r| (r.reader, r.reads, r.newest)).collect();
    assert_eq!(records, [("walker", 1, Some(ContentVersion::FIRST))]);
}

#[test]
fn a_pin_keeps_its_version_for_the_system_that_made_it_until_it_lets_go() {
    let first = content("..");
    let second = content("...");
    let mut lent = Lent::new();
    let key = lent.run("buffs", reader::<Reads>(), &first, None, 5, |ctx| ctx.pin());
    lent.pins.commit();
    // The version moved on: the pin still reads its own.
    let pinned = lent.run("buffs", reader::<Reads>(), &second, None, 9, |ctx| {
        ctx.view_pinned::<Reads>(key).map(|view| view.world().portal_reach())
    });
    assert_eq!(pinned, Some(first.world().portal_reach()));
    let held = lent.pins.get(key).unwrap();
    assert_eq!(
        (held.system(), held.since(), Arc::strong_count(&first)),
        ("buffs", GameTime::ZERO.plus_millis(5), 2)
    );

    // Another system neither reads it nor lets it go.
    let (seen, freed) = lent.run("thief", reader::<Reads>(), &second, None, 9, |ctx| {
        (ctx.view_pinned::<Reads>(key).is_some(), ctx.unpin(key))
    });
    assert_eq!((seen, freed), (false, false));

    assert!(lent.run("buffs", reader::<Reads>(), &second, None, 9, |ctx| ctx.unpin(key)));
    lent.pins.commit();
    assert!(lent.pins.is_empty());
    assert_eq!(
        Arc::strong_count(&first),
        1,
        "the version is released with its last pin"
    );
}

#[test]
fn a_failed_call_undoes_its_pins() {
    let content = content("..");
    let mut lent = Lent::new();
    let kept = lent.run("buffs", reader::<Reads>(), &content, None, 0, |ctx| ctx.pin());
    lent.pins.commit();

    // The call pins one and lets the other go, then fails.
    lent.run("buffs", reader::<Reads>(), &content, None, 0, |ctx| {
        let _ = ctx.pin();
        assert!(ctx.unpin(kept));
    });
    lent.pins.rollback();
    let keys: Vec<_> = lent.pins.iter().map(|(key, _)| key).collect();
    assert_eq!(keys, [kept]);
}

/// A shard restored from a recording's snapshot gets its pins back under their keys, and the next pin the key the
/// recorded shard would have given (`docs/spec/toolkit/recorder.md` §2): keys are never reused.
#[test]
fn restored_pins_keep_their_keys_and_the_next_key_goes_on() {
    let content = content("..");
    let mut lent = Lent::new();
    for _ in 0..3 {
        let key = lent.run("buffs", reader::<Reads>(), &content, None, 0, |ctx| ctx.pin());
        lent.pins.commit();
        if key.get() != 2 {
            lent.run("buffs", reader::<Reads>(), &content, None, 0, |ctx| ctx.unpin(key));
            lent.pins.commit();
        }
    }
    assert_eq!(lent.pins.next_key().get(), 4);

    let mut restored = Pins::new();
    let since = GameTime::ZERO.plus_millis(7);
    restored.restore(
        game_api::PinKey::new(2),
        Arc::clone(&content),
        "buffs",
        since,
        lent.pins.next_key(),
    );
    let held: Vec<_> = restored
        .iter()
        .map(|(key, pin)| (key.get(), pin.system(), pin.since()))
        .collect();
    assert_eq!(held, [(2, "buffs", since)]);
    assert_eq!(restored.next_key().get(), 4);

    // A next key below a held one goes past it; with no pins it is taken as it is.
    restored.resume_at(game_api::PinKey::new(1));
    assert_eq!(restored.next_key().get(), 3);
    let mut empty = Pins::new();
    empty.resume_at(game_api::PinKey::new(9));
    assert_eq!(empty.next_key().get(), 9);
}

#[test]
fn a_pin_made_and_let_go_in_a_failed_call_is_not_brought_back() {
    let content = content("..");
    let mut lent = Lent::new();
    let kept = lent.run("buffs", reader::<Reads>(), &content, None, 0, |ctx| ctx.pin());
    lent.pins.commit();

    // Pinned and let go in one call that fails: nothing to bring back.
    lent.run("buffs", reader::<Reads>(), &content, None, 0, |ctx| {
        let key = ctx.pin();
        assert!(ctx.unpin(key));
    });
    lent.pins.rollback();
    let keys: Vec<_> = lent.pins.iter().map(|(key, _)| key).collect();
    assert_eq!(keys, [kept], "the pin made and let go leaks no version");

    // Pinned in a call that fails: let go.
    lent.run("buffs", reader::<Reads>(), &content, None, 0, |ctx| {
        let _ = ctx.pin();
    });
    lent.pins.rollback();
    let keys: Vec<_> = lent.pins.iter().map(|(key, _)| key).collect();
    assert_eq!(keys, [kept]);
    assert_eq!(
        Arc::strong_count(&content),
        2,
        "the version is held by the kept pin alone"
    );
}

#[test]
fn pins_by_default_number_from_one() {
    assert_eq!(Pins::default().next_key(), Pins::new().next_key());
}

content::declare_reads!(
    struct Settings {
        WorldSettings: ReadAtUse,
    }
);

#[test]
fn debug_text_names_versions_and_never_shows_content() {
    let content = Arc::new(
        ContentBuilder::new({
            let mut world = content::testing::world_doc(1, (0, 0));
            world.base_speed.archer = 97;
            world
        })
        .grid(1, Grid::from_text("..").unwrap())
        .map(MapDoc {
            flags: vec![MapFlag::Base],
            ..MapDoc::new(1, 4242, 1)
        })
        .build()
        .unwrap(),
    );
    let mut lent = Lent::new();
    let _ = lent.run("buffs", reader::<Reads>(), &content, None, 0, |ctx| ctx.pin());
    let (ctx_text, world_text) = lent.run("buffs", reader::<Settings>(), &content, None, 0, |ctx| {
        (format!("{ctx:?}"), format!("{:?}", ctx.view::<Settings>().world()))
    });
    let pins_text = format!("{:?}", lent.pins);
    let content_text = format!("{content:?}");
    for text in [&ctx_text, &pins_text, &content_text] {
        for leak in [
            "Grid",
            "MapDef",
            "WorldSettings",
            "base_speed",
            "source",
            "maps",
            "portals",
        ] {
            assert!(!text.contains(leak), "{leak} in {text}");
        }
    }
    for text in [&ctx_text, &pins_text] {
        for leak in ["4242", "97"] {
            assert!(!text.contains(leak), "{leak} in {text}");
        }
    }
    assert!(ctx_text.contains("version"), "{ctx_text}");
    // A view of the world settings shows no base speed: another part.
    assert!(
        !world_text.contains("base_speed") && !world_text.contains("97"),
        "{world_text}"
    );
    // A map's attributes show no grid.
    let map_text = format!("{:?}", content.map(TOWN).unwrap());
    assert!(map_text.contains("4242") && !map_text.contains("grid"), "{map_text}");
}

content::declare_reads!(
    struct Linker {
        MapAttributes: ReadAtUse,
    }
);

/// Council P3A r2: a system resolves a link through its view: its declaration must list the map attributes (the bound
/// of `Ctx::linked_instance`), must be the one it registered, and the read is noted; a link the engine holds wins.
#[test]
fn a_system_resolves_a_link_through_its_view() {
    let base = |id: u16, linked: u16| MapDoc {
        flags: vec![MapFlag::Base],
        linked: Some(linked),
        ..MapDoc::new(id, 1000 + u32::from(id), 1)
    };
    let content = Arc::new(
        ContentBuilder::new(content::testing::world_doc(1, (0, 0)))
            .grid(1, Grid::from_text("..").unwrap())
            .grid(2, Grid::from_text("..").unwrap())
            .map(base(1, 2))
            .map(base(2, 1))
            .build()
            .unwrap(),
    );
    let reads = [content::reload::ReadDeclaration {
        part: content::reload::ContentPart::MapAttributes,
        policy: content::reload::ReloadPolicy::ReadAtUse,
    }];
    let log = ReadLog::new(reads.iter().map(|declaration| ("linker", declaration)));
    let mut lent = Lent::new();
    let channel = ids::ChannelId::new(1);
    let (town, _) = lent.world.open_base_instance(channel, TOWN, GameTime::ZERO);
    let (twin, _) = lent.world.open_base_instance(channel, MapId::new(2), GameTime::ZERO);
    let linked = lent.run("linker", reader::<Linker>(), &content, Some(&log), 0, |ctx| {
        ctx.linked_instance::<Linker>(town)
    });
    assert_eq!(linked, Some(twin));
    assert_eq!(log.records().map(|r| r.reads).collect::<Vec<_>>(), [1]);

    // Not the declaration the system registered: refused, as a view of it is.
    let refused = catch_unwind(AssertUnwindSafe(|| {
        lent.run("walker", reader::<Reads>(), &content, None, 0, |ctx| {
            ctx.linked_instance::<Linker>(town)
        })
    }));
    assert!(refused.is_err());

    // While the engine holds the links of the version before a commit, those count.
    lent.world.hold_links(vec![(TOWN, None), (MapId::new(2), None)]);
    let held = lent.run("linker", reader::<Linker>(), &content, None, 0, |ctx| {
        ctx.linked_instance::<Linker>(town)
    });
    assert_eq!(held, None);
    lent.world.release_links();
    assert_eq!(lent.world.linked_instance(&content, twin), Some(town));
}

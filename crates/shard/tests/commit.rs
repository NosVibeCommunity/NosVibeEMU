//! The commit and the reconcile queue (`docs/spec/content/reload.md` §4–5, D39–D40, D51): the order of the work, its
//! budget, faults, a commit before the last one's work is done, the dry run's impact, the checkers, pins, and
//! recordings across commits (recording format 5, `docs/spec/toolkit/recorder.md`).

use crate::support::{CHANNEL, FIELD, Harness, SAFE, TOWN, TOWN_GRID, TWIN, cell, content, content_with};
use content::reload::ContentPart;
use content::{Content, ContentVersion, Diff};
use game_api::{Ctx, PacketError, PinKey, PlayerKey, Registrar, Registry, RegistryBuilder};
use ids::MapId;
use shard::record::{Event, FormatErrorKind, RecordError, Recording, ReplayError, SnapshotError, replay};
use shard::{FaultReport, Inbound, Outbound, RECONCILE_BUDGET, ReconcileCount};
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use world::{GameTime, MapInstanceId};

std::thread_local! {
    /// What the reconcilers ran on: the system and the instance's map.
    static LOG: RefCell<Vec<(&'static str, u16)>> = const { RefCell::new(Vec::new()) };
    /// The pin `keeper` holds.
    static KEPT: Cell<Option<PinKey>> = const { Cell::new(None) };
}

fn log() -> Vec<(&'static str, u16)> {
    LOG.with(|log| core::mem::take(&mut *log.borrow_mut()))
}

content::declare_reads!(
    struct Watch {
        WorldSettings: Reconcile,
    }
);

fn note(ctx: &Ctx<'_>, system: &'static str, instance: MapInstanceId) {
    let map = ctx.world().instance(instance).map_or(0, |open| open.map().get());
    LOG.with(|log| log.borrow_mut().push((system, map)));
}

fn first(r: &mut Registrar<'_>) {
    r.reads::<Watch>();
    r.reconcile(
        ContentPart::WorldSettings,
        |ctx, _, instance| note(ctx, "first", instance),
        None,
    );
}

fn second(r: &mut Registrar<'_>) {
    r.reads::<Watch>();
    r.reconcile(
        ContentPart::WorldSettings,
        |ctx, _, instance| note(ctx, "second", instance),
        None,
    );
}

fn many(r: &mut Registrar<'_>) {
    r.reads::<Watch>();
    r.reconcile(
        ContentPart::WorldSettings,
        |ctx, _, instance| note(ctx, "many", instance),
        None,
    );
}

/// Panics on the town; notes the rest.
fn fragile(r: &mut Registrar<'_>) {
    r.reads::<Watch>();
    r.reconcile(
        ContentPart::WorldSettings,
        |ctx, _, instance| {
            let town = ctx.world().instance(instance).is_some_and(|open| open.map() == TOWN);
            assert!(!town, "the town broke the reconciler");
            note(ctx, "fragile", instance);
        },
        None,
    );
}

content::declare_reads!(
    struct Keep {
        WorldSettings: Pin,
    }
);

/// Pins the version (`keep`), reads the pinned cooldown (`read-kept`: `cooldown <ms>`), lets it go (`drop-kept`).
fn keeper(r: &mut Registrar<'_>) {
    r.reads::<Keep>();
    r.packet("keep", |ctx, _, _| {
        KEPT.with(|kept| kept.set(Some(ctx.pin())));
        Ok(())
    });
    r.packet("read-kept", read_kept);
    r.packet("drop-kept", |ctx, _, _| {
        let key = KEPT.with(Cell::get).ok_or(PacketError::NotNow)?;
        ctx.unpin(key).then_some(()).ok_or(PacketError::NotNow)
    });
}

fn read_kept(ctx: &mut Ctx<'_>, player: PlayerKey, _: &str) -> Result<(), PacketError> {
    let key = KEPT.with(Cell::get).ok_or(PacketError::NotNow)?;
    let cooldown = ctx
        .view_pinned::<Keep>(key)
        .ok_or(PacketError::NotNow)?
        .world()
        .portal_cooldown_ms();
    ctx.send_text(player, &format!("cooldown {cooldown}"));
    Ok(())
}

fn with(systems: &[(&'static str, game_api::Register)]) -> Arc<Registry> {
    let mut builder = RegistryBuilder::new();
    builder.add("probe", crate::support::probe);
    for &(name, register) in systems {
        builder.add(name, register);
    }
    Arc::new(builder.build().unwrap())
}

/// The standard content with another portal cooldown: a change of the world settings, which touches every map.
fn cooldown(ms: u32) -> Arc<Content> {
    content_with(SAFE, TOWN_GRID, true, |world| world.portals.cooldown_ms = ms)
}

fn counts(h: &Harness) -> Vec<(&'static str, ContentPart, u64, u64)> {
    h.shard
        .reconcile_report()
        .unwrap()
        .counts
        .iter()
        .map(
            |&ReconcileCount {
                 system,
                 part,
                 queued,
                 ran,
             }| (system, part, queued, ran),
        )
        .collect()
}

fn faults(outbound: Vec<Outbound>) -> Vec<FaultReport> {
    outbound
        .into_iter()
        .filter_map(|message| match message {
            Outbound::Fault(report) => Some(report),
            _ => None,
        })
        .collect()
}

#[test]
fn a_commit_switches_at_once_and_reconciles_each_open_instance_in_registry_then_instance_order() {
    let mut h = Harness::new(content(), with(&[("second", second), ("first", first)]), 7);
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, FIELD, cell(0, 0));
    h.enter(3, SAFE, cell(0, 0));
    log();

    h.commit(&cooldown(5000));
    assert_eq!(h.shard.content().version(), ContentVersion::new(2));
    assert_eq!(h.shard.content().world().portal_cooldown_ms(), 5000);
    assert_eq!(
        log(),
        [
            ("second", 1),
            ("second", 2),
            ("second", 3),
            ("first", 1),
            ("first", 2),
            ("first", 3)
        ]
    );
    let report = h.shard.reconcile_report().unwrap();
    assert_eq!(
        (report.version, report.previous),
        (ContentVersion::new(2), ContentVersion::FIRST)
    );
    assert_eq!(
        counts(&h),
        [
            ("second", ContentPart::WorldSettings, 3, 3),
            ("first", ContentPart::WorldSettings, 3, 3)
        ]
    );
    assert_eq!(h.shard.reconciles_pending(), 0);
}

#[test]
fn reconcile_work_beyond_the_budget_runs_in_the_next_steps_and_keeps_the_shard_awake() {
    let systems: Vec<(&'static str, game_api::Register)> = (0..90)
        .map(|n| {
            (
                &*Box::leak(format!("many{n}").into_boxed_str()),
                many as game_api::Register,
            )
        })
        .collect();
    let mut h = Harness::new(content(), with(&systems), 7);
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, FIELD, cell(0, 0));
    h.enter(3, SAFE, cell(0, 0));
    log();

    h.commit(&cooldown(5000));
    assert_eq!(log().len(), RECONCILE_BUDGET);
    assert_eq!(h.shard.reconciles_pending(), 270 - RECONCILE_BUDGET);
    assert_eq!(
        h.shard.next_deadline(),
        Some(h.now),
        "work waits: the shard does not sleep"
    );
    assert!(!h.shard.reconcile_report().unwrap().settled());

    h.advance_to(h.now.as_millis());
    assert_eq!(log().len(), 270 - RECONCILE_BUDGET);
    assert_eq!(h.shard.reconciles_pending(), 0);
    assert!(h.shard.reconcile_report().unwrap().settled());
    assert_ne!(h.shard.next_deadline(), Some(h.now));
}

#[test]
fn a_commit_before_the_last_ones_work_is_done_finishes_it_first() {
    let systems: Vec<(&'static str, game_api::Register)> = (0..90)
        .map(|n| {
            (
                &*Box::leak(format!("many{n}").into_boxed_str()),
                many as game_api::Register,
            )
        })
        .collect();
    let mut h = Harness::new(content(), with(&systems), 7);
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, FIELD, cell(0, 0));
    h.enter(3, SAFE, cell(0, 0));
    h.commit(&cooldown(5000));
    log();

    h.commit(&cooldown(6000));
    // The 14 left of the first commit, then the budget of the second.
    assert_eq!(log().len(), 270 - RECONCILE_BUDGET + RECONCILE_BUDGET);
    let report = h.shard.reconcile_report().unwrap();
    assert_eq!(report.version, ContentVersion::new(3));
    assert_eq!(h.shard.reconciles_pending(), 270 - RECONCILE_BUDGET);
}

#[test]
fn a_reconciler_that_panics_poisons_its_instance_and_the_reconcile_goes_on() {
    let mut h = Harness::new(content(), with(&[("fragile", fragile), ("first", first)]), 7);
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, TOWN, cell(1, 0));
    h.enter(3, FIELD, cell(0, 0));
    h.take_outbound();
    log();

    h.commit(&cooldown(5000));
    assert_eq!(
        faults(h.take_outbound()),
        [FaultReport {
            system: "fragile",
            during: "reconcile",
            message: "the town broke the reconciler".to_owned(),
            instance: Some((TOWN, CHANNEL)),
            players: 2,
        }]
    );
    assert_eq!(h.location(1).unwrap().0, SAFE);
    assert_eq!(h.location(2).unwrap().0, SAFE);
    // The field still reconciled; the town's instance is gone, so `first` finds it stale.
    assert_eq!(log(), [("fragile", 2), ("first", 2)]);
    let report = h.shard.reconcile_report().unwrap();
    assert_eq!((report.faults, report.stale), (1, 1));
    assert!(report.settled());
    assert_eq!(
        counts(&h),
        [
            ("fragile", ContentPart::WorldSettings, 2, 2),
            ("first", ContentPart::WorldSettings, 2, 1)
        ]
    );
}

#[test]
fn the_dry_run_names_who_a_commit_moves_and_changes_nothing() {
    let mut h = Harness::new(content(), with(&[("keeper", keeper)]), 7);
    h.enter(1, TOWN, cell(0, 0)); // Blocked by the new town grid.
    h.enter(2, TOWN, cell(3, 3)); // Still walkable.
    h.enter(3, FIELD, cell(0, 0)); // The field is removed.
    h.enter(4, TWIN, cell(0, 0)); // Drawn on the town's grid: blocked too.
    h.send(1, &["keep"]);
    let candidate = content_with(SAFE, "#.....\n......\n......\n......", false, |world| {
        world.base_speed.archer = 20;
    });
    let commit = h.prepare(&candidate);

    let impact = h.shard.impact(&commit.content, &commit.diff);
    let characters = |list: &[ids::CharacterId]| list.iter().map(|c| c.get()).collect::<Vec<_>>();
    assert_eq!(characters(&impact.on_removed_maps), [3]);
    assert_eq!(characters(&impact.on_blocked_cells), [1, 4]);
    assert!(impact.on_redrawn_maps.is_empty());
    assert_eq!(characters(&impact.speed_changes), [1, 2, 3, 4], "every archer");
    let instances: Vec<_> = impact
        .instances
        .iter()
        .map(|i| (i.map, i.players, i.parts.clone()))
        .collect();
    assert_eq!(
        instances,
        [
            (TOWN, 2, vec![ContentPart::MapGrid, ContentPart::BaseSpeed]),
            (FIELD, 1, vec![ContentPart::MapGrid, ContentPart::BaseSpeed]),
            (TWIN, 1, vec![ContentPart::MapGrid, ContentPart::BaseSpeed]),
        ]
    );
    let pins: Vec<_> = impact.pins.iter().map(|pin| (pin.system, pin.version)).collect();
    assert_eq!(pins, [("keeper", ContentVersion::FIRST)]);
    // Nothing changed.
    assert_eq!(h.shard.content().version(), ContentVersion::FIRST);
    assert_eq!(h.location(1), Some((TOWN, cell(0, 0))));
}

#[test]
fn the_checkers_see_what_the_reconcile_has_not_repaired_yet() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, FIELD, cell(0, 0));
    assert!(h.shard.check_content().is_empty());
    let candidate = content_with(SAFE, "#.....\n......\n......\n......", false, |world| {
        world.base_speed.archer = 20;
    });
    let commit = h.prepare(&candidate);

    // Taken, not reconciled yet.
    h.shard.handle(Inbound::Commit(commit), h.now, &mut h.queues);
    let violations: Vec<_> = h
        .shard
        .check_content()
        .into_iter()
        .map(|v| (v.system, v.part, v.message))
        .collect();
    assert_eq!(
        violations,
        [
            (
                "engine",
                ContentPart::MapGrid,
                "character 1 stands on (0, 0) of map 1, which is not walkable".to_owned()
            ),
            (
                "engine",
                ContentPart::MapGrid,
                "character 2 stands on map 2, which the version does not define".to_owned()
            ),
            (
                "engine",
                ContentPart::BaseSpeed,
                "character 1 has speed 15, its class's base speed is 20".to_owned()
            ),
            (
                "engine",
                ContentPart::BaseSpeed,
                "character 2 has speed 15, its class's base speed is 20".to_owned()
            ),
        ]
    );

    h.shard.run_reconciles(h.now);
    assert!(h.shard.check_content().is_empty());
    assert_eq!(h.location(1), Some((TOWN, cell(1, 0))));
    assert_eq!(h.location(2), Some((SAFE, cell(1, 1))));
}

#[test]
fn a_pin_keeps_reading_its_version_after_a_commit_until_it_lets_go() {
    let mut h = Harness::new(content(), with(&[("keeper", keeper)]), 7);
    h.enter(1, TOWN, cell(0, 0));
    h.advance_to(50);
    h.send(1, &["keep"]);
    h.commit(&cooldown(5000));
    h.take(1);

    h.send(1, &["read-kept"]);
    assert_eq!(h.take(1), ["cooldown 2000"]);
    let pins: Vec<_> = h.shard.pins().map(|pin| (pin.system, pin.version, pin.since)).collect();
    assert_eq!(pins, [("keeper", ContentVersion::FIRST, GameTime::from_millis(50))]);

    h.send(1, &["drop-kept"]);
    assert_eq!(h.shard.pins().count(), 0);
    h.send(1, &["read-kept"]);
    assert!(h.take(1).is_empty(), "a pin let go reads nothing");
}

/// The recorded content events of a recording: (version, files).
fn content_events(recording: &Recording) -> Vec<(u64, Vec<String>)> {
    recording
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Content { version, changes, .. } => {
                Some((version.get(), changes.iter().map(|(path, _)| path.to_owned()).collect()))
            }
            _ => None,
        })
        .collect()
}

/// D46: a commit is recorded where the shard took it, with its change set, and its reconcile work where the host ran
/// it; the recording goes on across commits and a rollback and replays from the content it started on (the replay
/// prepares each change set again and checks its version and digest).
#[test]
fn a_recording_runs_across_commits_and_a_rollback_and_replays() {
    let registry = with(&[("keeper", keeper)]);
    let mut h = Harness::new(content(), Arc::clone(&registry), 7);
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, FIELD, cell(0, 0));
    h.advance_to(100);
    h.take(1);
    h.shard.start_recording().unwrap();
    h.send(1, &["echo before", "keep"]);
    h.commit(&cooldown(5000));
    h.send(1, &["echo after", "read-kept"]);
    assert_eq!(h.take(1), ["echo before", "echo after", "cooldown 2000"]);
    // A blocked cell under player 1 (the grid reconciler sends `tp`) and the field removed (player 2 goes to safety).
    h.commit(&content_with(SAFE, "#.....\n..#...\n......\n......", false, |_| {}));
    assert_eq!(h.location(1), Some((TOWN, cell(1, 0))));
    assert_eq!(h.location(2), Some((SAFE, cell(1, 1))));
    h.advance_to(200);
    // Back to the first version's files.
    h.commit(&content());
    h.send(2, &["echo back"]);
    h.advance_to(400_000);
    let recording = h.shard.stop_recording().unwrap();
    assert!(!recording.truncated);

    let grid = content::grid_path(MapId::new(1));
    let field_grid = content::grid_path(MapId::new(2));
    let contents = content_events(&recording);
    assert_eq!(contents.len(), 3, "{contents:?}");
    assert_eq!(contents[0].0, 2);
    assert_eq!(contents[1].0, 3);
    assert_eq!(contents[2].0, 4);
    assert!(
        contents[1].1.contains(&grid) && contents[1].1.contains(&field_grid),
        "{contents:?}"
    );
    assert_eq!(
        contents[2].1,
        [grid.as_str(), field_grid.as_str(), "maps/builder.toml"],
        "the rollback changes the map files back"
    );
    assert!(recording.events.iter().any(|e| matches!(e, Event::Reconciles { .. })));

    // Replayed from the first version, in memory and through the file.
    let replayed = replay(&recording, content(), Arc::clone(&registry)).unwrap();
    assert!(replayed.packets > 5);
    let text = recording.to_text();
    assert!(
        text.contains(&format!("\nfile path={grid} bytes=")),
        "the change set is in the file"
    );
    let read = Recording::from_text(&text).unwrap();
    assert_eq!(read, recording);
    replay(&read, content(), registry).unwrap();
}

/// A recording's change set that another build would prepare into another version, or that no longer applies,
/// stops the replay at that event (`recorder.md` §3).
#[test]
fn a_change_set_that_prepares_otherwise_or_not_at_all_is_reported() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.shard.start_recording().unwrap();
    h.commit(&cooldown(5000));
    let recording = h.shard.stop_recording().unwrap();
    let index = recording
        .events
        .iter()
        .position(|e| matches!(e, Event::Content { .. }))
        .unwrap();

    let mut other = recording.clone();
    if let Some(Event::Content { digest, .. }) = other.events.get_mut(index) {
        *digest ^= 1;
    }
    let error = replay(&other, content(), crate::support::registry()).unwrap_err();
    assert!(
        matches!(error, ReplayError::ChangeDiffers { index: i, .. } if i == index),
        "{error}"
    );

    let mut broken = recording.clone();
    if let Some(Event::Content { changes, .. }) = broken.events.get_mut(index) {
        changes.write("world.toml", b"not = [toml".to_vec());
    }
    let error = replay(&broken, content(), crate::support::registry()).unwrap_err();
    assert!(
        matches!(error, ReplayError::ChangeRefused { index: i, .. } if i == index),
        "{error}"
    );
    replay(&recording, content(), crate::support::registry()).unwrap();
}

/// The snapshot cannot hold a commit's reconcile work (the version before it): `record.start` refuses until it is
/// done. It holds the pins of the version the shard runs on, under their keys, and refuses pins of an older one.
#[test]
fn a_recording_waits_for_the_reconcile_and_carries_the_pins_of_its_version() {
    let registry = with(&[("keeper", keeper)]);
    let mut h = Harness::new(content(), Arc::clone(&registry), 7);
    h.enter(1, TOWN, cell(0, 0));
    let commit = h.prepare(&content_with(SAFE, "#.....\n..#...\n......\n......", true, |_| {}));
    let second = Arc::clone(&commit.content);
    h.shard.handle(Inbound::Commit(commit), h.now, &mut h.queues);
    assert_eq!(
        h.shard.start_recording(),
        Err(RecordError::Snapshot(SnapshotError::Reconciling(1)))
    );
    h.advance_to(10);

    // A pin of the version the shard runs on is carried, with the next key.
    h.send(1, &["keep", "keep"]);
    h.shard.start_recording().unwrap();
    h.send(1, &["read-kept", "drop-kept", "keep", "read-kept"]);
    let recording = h.shard.stop_recording().unwrap();
    let pins: Vec<_> = recording
        .snapshot
        .pins
        .iter()
        .map(|pin| (pin.key.get(), &*pin.system))
        .collect();
    assert_eq!(pins, [(1, "keeper"), (2, "keeper")]);
    assert_eq!(recording.snapshot.next_pin.get(), 3);
    let read = Recording::from_text(&recording.to_text()).unwrap();
    assert_eq!(read, recording);
    // `keeper` keeps its key outside the world (a test's shortcut): put it back as it was when the recording started.
    KEPT.with(|kept| kept.set(Some(PinKey::new(2))));
    replay(&read, Arc::clone(&second), Arc::clone(&registry)).unwrap();
    // A build without the pinning system cannot restore them.
    assert!(matches!(
        replay(&read, second, crate::support::registry()),
        Err(ReplayError::Restore(shard::record::RestoreError::UnknownSystem(_)))
    ));

    // A pin of an older version is not.
    h.commit(&cooldown(5000));
    assert_eq!(
        h.shard.start_recording(),
        Err(RecordError::Snapshot(SnapshotError::OlderPins(2)))
    );
}

/// A change set counts against the recording's limit: one that does not fit cuts the recording before it, and the
/// prefix replays.
#[test]
fn a_change_set_counts_against_the_recording_limit() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.shard
        .start_recording_with_limit(16 * size_of::<Event>() + 64)
        .unwrap();
    h.send(1, &["echo before"]);
    h.commit(&cooldown(5000));
    let recording = h.shard.stop_recording().unwrap();
    assert!(recording.truncated);
    assert!(content_events(&recording).is_empty());
    replay(&recording, content(), crate::support::registry()).unwrap();
}

#[test]
fn the_diff_of_a_commit_is_the_one_prepare_gives() {
    let h = Harness::standard();
    let commit = h.prepare(&cooldown(5000));
    assert_eq!(*commit.diff, Diff::between(h.shard.content(), &commit.content));
    assert!(commit.diff.changed(ContentPart::WorldSettings));
    assert_eq!(commit.diff.parts().count(), 1);
}

/// A content event's change set reads back byte for byte (an empty file and a removal included); a damaged one names
/// its line (`recorder.md` §4).
#[test]
fn a_change_set_reads_back_and_a_damaged_one_names_its_line() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.shard.start_recording().unwrap();
    h.commit(&content_with(SAFE, TOWN_GRID, false, |world| {
        world.portals.cooldown_ms = 9
    }));
    let mut recording = h.shard.stop_recording().unwrap();
    // A file with no bytes, and one with every byte value, as a hand-edited recording might hold.
    if let Some(Event::Content { changes, .. }) =
        recording.events.iter_mut().find(|e| matches!(e, Event::Content { .. }))
    {
        changes.write("drawings/empty.txt", Vec::new());
        changes.write("drawings/all.bin", (0..=255).collect::<Vec<u8>>());
    }
    let text = recording.to_text();
    assert!(text.contains("\nremoved path=grids/2.bin\n"), "{text}");
    assert!(text.contains("\nfile path=drawings/empty.txt bytes=-\n"), "{text}");
    assert_eq!(Recording::from_text(&text).unwrap(), recording);

    let line_of = |needle: &str| text.lines().position(|line| line.starts_with(needle)).unwrap() + 1;
    let error = Recording::from_text(&text.replacen("bytes=00", "bytes=0g", 1)).unwrap_err();
    assert_eq!(
        (error.line, error.kind),
        (
            line_of("file path=drawings/all.bin"),
            FormatErrorKind::BadValue("bytes")
        )
    );
    let error = Recording::from_text(&text.replacen("removed path=", "deleted path=", 1)).unwrap_err();
    assert_eq!(
        (error.line, error.kind),
        (line_of("removed path="), FormatErrorKind::UnexpectedLine)
    );
    // A missing change-set line: the next event's line is not a file's (not a missing path).
    let error = Recording::from_text(&text.replacen("removed path=grids/2.bin\n", "", 1)).unwrap_err();
    assert_eq!(error.kind, FormatErrorKind::UnexpectedLine, "{error:?}");
    let error = Recording::from_text(&text.replacen("removed path=grids/2.bin", "removed path=world.toml", 1));
    assert_eq!(
        error.unwrap_err().kind,
        FormatErrorKind::BadValue("files"),
        "two lines for one path"
    );
}

std::thread_local! {
    /// Whether `brittle`'s `LeftMap` subscriber panics.
    static LEAVING_BREAKS: Cell<bool> = const { Cell::new(false) };
    /// Whether a `JoinedMap` subscriber was given the version before a commit.
    static SAW_PREVIOUS: Cell<bool> = const { Cell::new(false) };
}

/// A `LeftMap` subscriber that panics while [`LEAVING_BREAKS`] is set.
fn brittle(r: &mut Registrar<'_>) {
    r.on(game_api::EventKind::LeftMap, |_, _| {
        assert!(!LEAVING_BREAKS.with(Cell::get), "the leave broke");
    });
}

#[test]
fn a_rejoin_whose_instance_a_leave_fault_dropped_puts_the_player_on_its_map_again() {
    let mut h = Harness::new(content(), with(&[("brittle", brittle)]), 7);
    h.enter(1, TWIN, cell(0, 0));
    h.enter(2, TOWN, cell(3, 3));
    h.take_outbound();

    // The twin drawn as client map 5: its player rejoins its map on its instance; the leave's fault drops that.
    LEAVING_BREAKS.with(|breaks| breaks.set(true));
    h.commit(&crate::support::content_with_twin_on(5));
    LEAVING_BREAKS.with(|breaks| breaks.set(false));

    let outbound = h.take_outbound();
    assert!(
        !outbound.iter().any(|m| matches!(m, Outbound::Disconnect { .. })),
        "{outbound:?}"
    );
    assert_eq!(faults(outbound).len(), 1);
    // On the twin's base instance again (a fresh one), not on no map.
    assert_eq!(h.location(1), Some((TWIN, cell(0, 0))));
    let world = h.shard.world();
    let player = world.player_by_character(ids::CharacterId::new(1)).unwrap();
    assert_eq!(
        world.player(player).unwrap().instance(),
        world.base_instance(crate::support::CHANNEL, TWIN)
    );
    let report = h.shard.reconcile_report().unwrap();
    assert!(report.settled());
    assert_eq!(report.faults, 1, "the fault of the rejoin's leave is the reconcile's");
}

#[test]
fn a_map_removed_under_more_players_than_one_settle_runs_moves_every_one() {
    const PLAYERS: u64 = 4097;
    let empty = Arc::new(RegistryBuilder::new().build().unwrap());
    let mut h = Harness::new(content(), empty, 7);
    for n in 1..=PLAYERS {
        h.enter(n, FIELD, cell((n % 8) as u16, 0));
    }
    h.take_outbound();

    h.commit(&crate::support::content_variant(SAFE, TOWN_GRID, false));
    for step in 1..=64 {
        if h.shard.reconciles_pending() == 0 {
            break;
        }
        h.advance_to(h.now.as_millis() + step);
    }
    assert_eq!(h.shard.reconciles_pending(), 0);
    assert!(faults(h.take_outbound()).is_empty());
    assert!((1..=PLAYERS).all(|n| h.location(n).is_some_and(|(map, _)| map == SAFE)));
    let report = h.shard.reconcile_report().unwrap();
    assert!(report.settled());
    assert_eq!((report.faults, report.stale), (0, 0));
    assert_eq!(counts(&h), [("engine", ContentPart::MapGrid, 1, 1)]);
}

/// Asks every touched instance's entities to be drawn again.
fn redraw(r: &mut Registrar<'_>) {
    r.reads::<Watch>();
    r.reconcile(
        ContentPart::WorldSettings,
        |ctx, _, instance| ctx.request(game_api::Request::RefreshEntities { instance }),
        None,
    );
}

#[test]
fn a_fault_of_what_a_reconciler_asked_counts_in_the_report() {
    let mut builder = RegistryBuilder::new();
    builder.add("probe", crate::support::probe);
    builder.add("drawn", crate::support::drawn);
    builder.add("redraw", redraw);
    let mut h = Harness::new(content(), Arc::new(builder.build().unwrap()), 7);
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, FIELD, cell(0, 0));
    h.take_outbound();

    crate::support::ENTITIES_BREAK.with(|broken| broken.set(true));
    h.commit(&cooldown(5000));
    crate::support::ENTITIES_BREAK.with(|broken| broken.set(false));

    assert_eq!(faults(h.take_outbound()).len(), 1, "the town's entity refresh");
    assert_eq!(h.location(1).unwrap().0, SAFE);
    let report = h.shard.reconcile_report().unwrap();
    assert!(report.settled());
    assert_eq!(report.faults, 1);
}

content::declare_reads!(
    struct Look {
        WorldSettings: ReadAtUse,
    }
);

/// Notes whether a `JoinedMap` subscriber gets the version before a commit.
fn witness(r: &mut Registrar<'_>) {
    r.reads::<Look>();
    r.on(game_api::EventKind::JoinedMap, |ctx, _| {
        if ctx.previous_view::<Look>().is_some() {
            SAW_PREVIOUS.with(|saw| saw.set(true));
        }
    });
}

#[test]
fn the_recovery_from_a_reconcilers_fault_does_not_see_the_previous_version() {
    let mut h = Harness::new(content(), with(&[("fragile", fragile), ("witness", witness)]), 7);
    h.enter(1, TOWN, cell(0, 0));
    SAW_PREVIOUS.with(|saw| saw.set(false));

    h.commit(&cooldown(5000));
    assert_eq!(h.location(1).unwrap().0, SAFE, "moved to safety: a map join ran");
    assert_eq!(h.shard.reconcile_report().unwrap().faults, 1);
    assert!(
        !SAW_PREVIOUS.with(Cell::get),
        "only the reconciler's own context sees the previous version"
    );
}

#[test]
fn a_shard_that_stops_drops_its_reconcile_work_and_the_previous_version() {
    let systems: Vec<(&'static str, game_api::Register)> = (0..90)
        .map(|n| {
            (
                &*Box::leak(format!("many{n}").into_boxed_str()),
                many as game_api::Register,
            )
        })
        .collect();
    let first = content();
    let mut h = Harness::new(Arc::clone(&first), with(&systems), 7);
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, FIELD, cell(0, 0));
    h.enter(3, SAFE, cell(0, 0));
    h.commit(&cooldown(5000));
    assert_eq!(h.shard.reconciles_pending(), 270 - RECONCILE_BUDGET);
    assert!(
        Arc::strong_count(&first) > 1,
        "the reconcile holds the previous version"
    );

    h.handle(Inbound::Shutdown);
    assert_eq!(h.shard.reconciles_pending(), 0, "the commit's done does not wait");
    let report = h.shard.reconcile_report().unwrap();
    assert_eq!(report.stale, (270 - RECONCILE_BUDGET) as u64);
    assert!(report.settled());
    assert_eq!(Arc::strong_count(&first), 1, "the previous version is let go");
}

/// A stopped shard ignores a commit, so its recording does not hold it: a replay would take it and run on another
/// version than the shard did (council P3A r2).
#[test]
fn a_stopped_shard_does_not_record_the_commit_it_ignores() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.shard.start_recording().unwrap();
    h.handle(Inbound::Shutdown);
    h.commit(&cooldown(5000));
    assert_eq!(h.shard.content().version(), content::ContentVersion::FIRST);
    h.commit(&cooldown(4000));
    let recording = h.shard.stop_recording().unwrap();
    assert!(
        content_events(&recording).is_empty(),
        "{:?}",
        content_events(&recording)
    );
    replay(&recording, content(), crate::support::registry()).unwrap();
}

/// The `out` lines a session received.
fn outs(lines: &[String]) -> Vec<&str> {
    lines
        .iter()
        .map(String::as_str)
        .filter(|line| line.starts_with("out "))
        .collect()
}

/// Council P3A r2: until the commit's link reconcile runs, a departure is heard across the link the clients still draw.
/// The twin removed (and the town's link with it), then the twin's player exits in the same inbox batch, before any
/// reconcile: the town, which drew it, hears it leave.
#[test]
fn an_exit_before_the_link_reconcile_is_heard_across_the_old_link() {
    for next in [
        crate::support::content_without_twin(),
        crate::support::content_with_twin_unlinked(),
    ] {
        let mut h = Harness::standard();
        h.enter(1, TOWN, cell(0, 0));
        h.enter(2, TWIN, cell(3, 0));
        assert_eq!(
            h.take(1).last().map(String::as_str),
            Some("in 2"),
            "linked: the town sees the twin's player"
        );
        h.take(2);
        let commit = h.prepare(&next);
        h.shard.handle(Inbound::Commit(commit), h.now, &mut h.queues);
        h.shard.handle(
            Inbound::Exit {
                session: world::SessionId::new(2),
            },
            h.now,
            &mut h.queues,
        );
        h.finish_step();
        assert_eq!(outs(&h.take(1)), ["out 2"], "the town drew it: it hears it leave, once");
        assert!(h.shard.world().held_links().is_empty(), "the link reconcile ran");
    }
}

/// Council P3A r2: a link the commit removes is reconciled: each side is told the other's players left; one it adds
/// raises `Linked` (presence draws each side to the other); an invisible game master is never shown.
#[test]
fn a_link_removed_or_added_by_a_commit_is_reconciled_both_ways() {
    let mut h = Harness::new(content(), with(&[("links", links)]), 7);
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, TWIN, cell(3, 0));
    h.enter_as(3, world::Role::GameMaster, crate::support::record(3, TOWN, cell(1, 0)));
    let master = h.shard.world().player_by_character(ids::CharacterId::new(3)).unwrap();
    h.send(3, &["hide"]);
    assert!(h.shard.world().player(master).unwrap().flags.invisible);
    for n in 1..=3 {
        h.take(n);
    }
    let (town, twin) = (
        h.shard.world().base_instance(CHANNEL, TOWN).unwrap(),
        h.shard.world().base_instance(CHANNEL, TWIN).unwrap(),
    );

    h.commit(&crate::support::content_with_twin_unlinked());
    // The engine's own `out` (the real packet): the twin's player to the town, the town's visible player to the twin.
    assert_eq!(outs(&h.take(1)), ["out 1 2"]);
    assert_eq!(outs(&h.take(2)), ["out 1 1"], "not the invisible game master");
    assert_eq!(outs(&h.take(3)), ["out 1 2"], "the game master saw the twin's player");
    assert!(LINKED.with(|linked| linked.borrow().is_empty()));
    let count = |h: &Harness| {
        let report = h.shard.reconcile_report().unwrap();
        let count = report
            .counts
            .iter()
            .find(|c| c.part == ContentPart::MapAttributes)
            .unwrap();
        (count.system, count.queued, count.ran)
    };
    assert_eq!(count(&h), ("engine", 1, 1));

    h.commit(&content());
    assert_eq!(
        LINKED.with(|linked| linked.take()),
        [(town, twin)],
        "raised once for the pair"
    );
    assert_eq!(count(&h), ("engine", 1, 1));
    // Joined from now on: the twin's player hears the town's walk.
    h.take(2);
    h.send(1, &["walk 0 1"]);
    assert!(!h.take(2).is_empty(), "linked again");
}

std::thread_local! {
    /// The `Linked` events `links` saw.
    static LINKED: RefCell<Vec<(MapInstanceId, MapInstanceId)>> = const { RefCell::new(Vec::new()) };
}

/// Notes every `Linked` event, and `hide` makes its player invisible.
fn links(r: &mut Registrar<'_>) {
    r.on(game_api::EventKind::Linked, |_, event| {
        if let game_api::Event::Linked { instance, linked } = *event {
            LINKED.with(|seen| seen.borrow_mut().push((instance, linked)));
        }
    });
    r.packet("hide", |ctx, player, _| {
        if let Some(row) = ctx.player_mut(player) {
            row.flags.invisible = true;
        }
        Ok(())
    });
}

/// PR #9 review: a player whose cell a commit blocks and who leaves before the grid's reconcile runs is saved on the
/// nearest walkable cell (where the reconcile would have put it), not on the blocked one.
#[test]
fn an_exit_before_the_grid_reconcile_saves_the_nearest_walkable_cell() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.send(1, &["walk 3 1"]);
    assert_eq!(h.location(1), Some((TOWN, cell(3, 1))));
    h.take_outbound();
    let commit = h.prepare(&crate::support::content_variant(
        SAFE,
        "......\n..##..\n......\n......",
        true,
    ));
    h.shard.handle(Inbound::Commit(commit), h.now, &mut h.queues);
    h.shard.handle(
        Inbound::Exit {
            session: world::SessionId::new(1),
        },
        h.now,
        &mut h.queues,
    );
    h.finish_step();
    let saved: Vec<_> = h
        .take_outbound()
        .into_iter()
        .filter_map(|message| match message {
            Outbound::Save { snapshot, .. } => Some((snapshot.map, snapshot.cell)),
            _ => None,
        })
        .collect();
    assert_eq!(
        saved,
        [(TOWN, cell(3, 0))],
        "the nearest walkable cell, not the blocked (3, 1)"
    );
}

/// A player who has not moved since it entered (its save state clean) and exits after a commit blocked its cell, in the
/// same inbox batch (before the grid reconcile moves it), is still saved, on the nearest walkable cell: a blocked cell
/// on a base map is a change to save, or its stored cell stays blocked and its next entry draws a random place
/// (PR #9 review).
#[test]
fn a_clean_player_exiting_on_a_cell_a_commit_blocked_saves_the_nearest_walkable_cell() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(3, 1));
    h.finish_step();
    h.take_outbound();
    let commit = h.prepare(&crate::support::content_variant(
        SAFE,
        "......\n..##..\n......\n......",
        true,
    ));
    h.shard.handle(Inbound::Commit(commit), h.now, &mut h.queues);
    h.shard.handle(
        Inbound::Exit {
            session: world::SessionId::new(1),
        },
        h.now,
        &mut h.queues,
    );
    h.finish_step();
    let saved: Vec<_> = h
        .take_outbound()
        .into_iter()
        .filter_map(|message| match message {
            Outbound::Save { snapshot, .. } => Some((snapshot.map, snapshot.cell)),
            _ => None,
        })
        .collect();
    assert_eq!(
        saved,
        [(TOWN, cell(3, 0))],
        "a clean player on a blocked cell is saved on the nearest walkable cell"
    );
}

/// The maps and cells the step's saves were sent with.
fn saved_places(h: &mut Harness) -> Vec<(MapId, content::CellPos)> {
    h.take_outbound()
        .into_iter()
        .filter_map(|message| match message {
            Outbound::Save { snapshot, .. } => Some((snapshot.map, snapshot.cell)),
            _ => None,
        })
        .collect()
}

/// A commit, then the player's exit in the same batch (before the grid reconcile moves it): what is saved.
fn exit_after(h: &mut Harness, town: &str) -> Vec<(MapId, content::CellPos)> {
    let commit = h.prepare(&crate::support::content_variant(SAFE, town, true));
    h.shard.handle(Inbound::Commit(commit), h.now, &mut h.queues);
    h.shard.handle(
        Inbound::Exit {
            session: world::SessionId::new(1),
        },
        h.now,
        &mut h.queues,
    );
    h.finish_step();
    saved_places(h)
}

/// A town 40 cells wide: every cell walkable, or (`far`) only the last four columns, more than the landing radius
/// away from the first columns.
fn wide_town(far: bool) -> String {
    let row: String = (0..40).map(|x| if far && x < 36 { '#' } else { '.' }).collect();
    [row.as_str(); 3].join("\n")
}

/// Council P3B r2 (W4): a save never writes a blocked cell. No walkable cell within the landing radius: the grid's
/// first open cell (no draw), for a player who moved (dirty) and one who did not (clean).
#[test]
fn a_save_with_no_walkable_cell_near_takes_the_first_open_cell() {
    let content = crate::support::content_variant(SAFE, &wide_town(false), true);
    for walks in [true, false] {
        let mut h = Harness::new(Arc::clone(&content), crate::support::registry(), 7);
        h.enter(1, TOWN, cell(0, 1));
        if walks {
            h.send(1, &["walk 1 1"]);
            assert_eq!(h.location(1), Some((TOWN, cell(1, 1))));
        }
        h.finish_step();
        h.take_outbound();
        assert_eq!(
            exit_after(&mut h, &wide_town(true)),
            [(TOWN, cell(37, 1))],
            "the first cell whose neighbours are walkable (walked: {walks})"
        );
    }
}

/// W4: a map left with no walkable cell: the save takes the safe place, map and cell.
#[test]
fn a_save_on_a_map_with_no_walkable_cell_takes_the_safe_place() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(3, 1));
    h.finish_step();
    h.take_outbound();
    assert_eq!(
        exit_after(&mut h, "######\n######\n######\n######"),
        [(SAFE, cell(1, 1))]
    );
}

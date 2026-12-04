//! The commit and the reconcile queue (`docs/spec/content/reload.md` §4–5, D39–D40, D51): the order of the work, its
//! budget, faults, a commit before the last one's work is done, the dry run's impact, the checkers, pins, and a
//! recording that meets a commit.

use crate::support::{CHANNEL, FIELD, Harness, SAFE, TOWN, TOWN_GRID, TWIN, cell, content, content_with};
use content::reload::ContentPart;
use content::{Content, ContentVersion, Diff};
use game_api::{Ctx, PacketError, PinKey, PlayerKey, Registrar, Registry, RegistryBuilder};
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

#[test]
fn a_commit_cuts_a_running_recording() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.shard.start_recording().unwrap();
    h.send(1, &["echo before"]);
    h.commit(&cooldown(5000));
    h.send(1, &["echo after"]);
    let recording = h.shard.stop_recording().unwrap();
    assert!(recording.truncated, "format 4 cannot hold a content change");
    let after = recording.events.iter().any(|event| {
        matches!(event, shard::record::Event::Message { lines, .. } if lines.iter().any(|l| l.contains("after")))
    });
    assert!(!after, "nothing is recorded past the commit");
}

#[test]
fn the_diff_of_a_commit_is_the_one_prepare_gives() {
    let h = Harness::standard();
    let commit = h.prepare(&cooldown(5000));
    assert_eq!(*commit.diff, Diff::between(h.shard.content(), &commit.content));
    assert!(commit.diff.changed(ContentPart::WorldSettings));
    assert_eq!(commit.diff.parts().count(), 1);
}

//! The probe's checks (`docs/spec/content/reload.md` §7): readers, reconcilers, server-side checkers, client models,
//! faults and disconnects.

use super::ProbeReads;
use super::world::ProbeWorld;
use content::reload::{ContentPart, ReloadPolicy};
use content::{Content, ContentVersion, Diff, ReadLog, View};
use game_api::ENGINE;
use packets::world::PortalOnMap;
use shard::{ReconcileCount, ReconcileScope};
use std::collections::{BTreeMap, BTreeSet};
use world::MapInstanceId;

/// Attaches a new read log to every shard, with a slot for every declaration of the registry.
pub fn attach_logs(world: &mut ProbeWorld) {
    for index in 0..world.sim.shard_count() {
        let log = ReadLog::new(world.registry.reads().iter().map(|(reader, read)| (*reader, read)));
        if let Some(shard) = world.sim.shard_mut(index) {
            shard.attach_read_log(log);
        }
    }
}

/// Per shard, the open instances each part's change touches before the commit, in key order: the items a per-instance
/// reconciler of the part is due (`Shard::impact`).
pub fn expected_items(
    world: &ProbeWorld,
    next: &Content,
    diff: &Diff,
) -> Vec<BTreeMap<ContentPart, Vec<MapInstanceId>>> {
    world
        .sim
        .impact(next, diff)
        .into_iter()
        .map(|impact| {
            let mut items: BTreeMap<ContentPart, Vec<MapInstanceId>> = BTreeMap::new();
            for instance in &impact.instances {
                for &part in &instance.parts {
                    items.entry(part).or_default().push(instance.instance);
                }
            }
            for instances in items.values_mut() {
                instances.sort_unstable();
            }
            items
        })
        .collect()
}

/// Every reconciler of a changed part ran on every instance it was due on, once (a reconciler of the whole shard,
/// once), every item ran, none faulted or found its instance gone; the work summed over the shards.
pub fn reconciles(
    world: &ProbeWorld,
    diff: &Diff,
    expected: &[BTreeMap<ContentPart, Vec<MapInstanceId>>],
    problem: &mut dyn FnMut(String),
) -> Vec<(&'static str, ContentPart, u64)> {
    let version = world.current.version();
    let mut summed: BTreeMap<(&'static str, ContentPart), u64> = BTreeMap::new();
    for index in 0..world.sim.shard_count() {
        let Some(report) = world.sim.shard(index).and_then(shard::Shard::reconcile_report) else {
            problem(format!("shard {index} has no reconcile report"));
            continue;
        };
        if report.version != version {
            problem(format!(
                "shard {index} reconciled version {}, not {version}",
                report.version
            ));
        }
        if !report.settled() || report.faults > 0 || report.stale > 0 {
            problem(format!("shard {index}'s reconcile: {report:?}"));
        }
        let due = expected.get(index);
        for part in diff.parts() {
            let engine = shard::engine_reconcilers()
                .filter(|&(p, _)| p == part)
                .map(|(p, scope)| (ENGINE, p, scope));
            let systems = world
                .registry
                .reconcilers()
                .iter()
                .filter(|r| r.part == part)
                .map(|r| (r.system, r.part, ReconcileScope::Instances));
            for (system, part, scope) in engine.chain(systems) {
                let instances = due.and_then(|due| due.get(&part)).map_or(&[][..], Vec::as_slice);
                let Some(count) = report.counts.iter().find(|c| c.system == system && c.part == part) else {
                    problem(format!(
                        "shard {index}: the {system} reconciler of {part:?} did not run"
                    ));
                    continue;
                };
                let ran: Vec<Option<MapInstanceId>> = report
                    .ran
                    .iter()
                    .filter(|run| run.system == system && run.part == part)
                    .map(|run| run.instance)
                    .collect();
                let found = count_problems(count, scope, instances.len() as u64)
                    .into_iter()
                    .chain(item_problems(system, part, scope, instances, &ran));
                for found in found {
                    problem(format!("shard {index}: {found}"));
                }
                *summed.entry((system, part)).or_insert(0) += count.ran;
            }
        }
    }
    summed
        .into_iter()
        .map(|((system, part), ran)| (system, part, ran))
        .collect()
}

/// What is wrong with one reconciler's count in a commit: it ran fewer or more items than it queued, or queued other
/// than it was due: one for a reconciler of the whole shard (the engine's base speed, `reload.md` §4), one per open
/// instance of a touched map (`instances`, as the dry run counted them) for every other.
#[must_use]
pub fn count_problems(count: &ReconcileCount, scope: ReconcileScope, instances: u64) -> Vec<String> {
    let ReconcileCount {
        system,
        part,
        queued,
        ran,
    } = *count;
    let due = match scope {
        ReconcileScope::Shard => 1,
        ReconcileScope::Instances => instances,
    };
    let mut problems = Vec::new();
    if ran != queued {
        problems.push(format!(
            "the {system} reconciler of {part:?} ran {ran} of the {queued} items it queued"
        ));
    }
    if queued != due {
        problems.push(format!(
            "the {system} reconciler of {part:?} queued {queued} items, {due} were due ({scope:?})"
        ));
    }
    problems
}

/// What is wrong with the instances one reconciler's items ran on (`ran`, from the report): a reconciler of the whole
/// shard ran once, on no instance; any other ran once on each instance it was `due` on (in key order, as the dry run
/// found them) and on no other. Equal counts do not prove it: an item run twice on one instance and none on another
/// add up the same (council P3A).
#[must_use]
pub fn item_problems(
    system: &str,
    part: ContentPart,
    scope: ReconcileScope,
    due: &[MapInstanceId],
    ran: &[Option<MapInstanceId>],
) -> Vec<String> {
    let mut problems = Vec::new();
    if scope == ReconcileScope::Shard {
        if ran != [None] {
            problems.push(format!(
                "the {system} reconciler of {part:?} ran on {ran:?}, once for the whole shard was due"
            ));
        }
        return problems;
    }
    let mut seen: BTreeMap<Option<MapInstanceId>, u32> = BTreeMap::new();
    for &instance in ran {
        *seen.entry(instance).or_insert(0) += 1;
    }
    for &instance in due {
        match seen.remove(&Some(instance)) {
            None => problems.push(format!(
                "the {system} reconciler of {part:?} did not run on {instance:?}, a touched open instance"
            )),
            Some(1) => {}
            Some(times) => problems.push(format!(
                "the {system} reconciler of {part:?} ran {times} times on {instance:?}"
            )),
        }
    }
    for (instance, times) in seen {
        problems.push(format!(
            "the {system} reconciler of {part:?} ran {times} times on {instance:?}, which it was not due on"
        ));
    }
    problems
}

/// The reads of one (reader, part, pinned) over every shard: how many, the oldest and the newest version read.
type Reads = (u64, Option<ContentVersion>, Option<ContentVersion>);

/// Detaches the read logs and checks them: every declared (reader, part) of a changed part read the new version at
/// least once, nothing read another version but through a pin, and a pin read the version it was taken on. The
/// reads of the changed parts, summed over the shards.
pub fn readers(
    world: &mut ProbeWorld,
    parts: &[ContentPart],
    pinned_version: ContentVersion,
    problem: &mut dyn FnMut(String),
) -> Vec<(&'static str, ContentPart, u64)> {
    let version = world.current.version();
    let mut merged: BTreeMap<(&'static str, ContentPart, bool), Reads> = BTreeMap::new();
    for index in 0..world.sim.shard_count() {
        let Some(log) = world.sim.shard_mut(index).and_then(shard::Shard::detach_read_log) else {
            problem(format!("shard {index} had no read log"));
            continue;
        };
        let (stray, first) = log.stray();
        if stray > 0 {
            problem(format!(
                "shard {index}: {stray} reads no declaration names, the first {first:?}"
            ));
        }
        for record in log.records() {
            let entry = merged
                .entry((record.reader, record.part, record.pinned))
                .or_insert((0, None, None));
            entry.0 += record.reads;
            entry.1 = match (entry.1, record.oldest) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            entry.2 = entry.2.max(record.newest);
        }
    }
    let mut reads = Vec::new();
    for (&(reader, part, pinned), &(count, oldest, newest)) in &merged {
        if pinned {
            if count > 0 && (oldest != Some(pinned_version) || newest != Some(pinned_version)) {
                problem(format!(
                    "{reader} read {part:?} through a pin at versions {oldest:?}..{newest:?}, not the pinned \
                     {pinned_version}"
                ));
            }
            continue;
        }
        if count > 0 && oldest != Some(version) {
            problem(format!(
                "{reader} read {part:?} at version {oldest:?} after the commit of {version}"
            ));
        }
        if parts.contains(&part) {
            if count == 0 {
                problem(format!(
                    "reader not exercised: {reader} never read {part:?} after the commit"
                ));
            }
            reads.push((reader, part, count));
        }
    }
    let declared: BTreeSet<(&'static str, ContentPart)> = world
        .registry
        .reads()
        .iter()
        .filter(|(_, read)| read.policy == ReloadPolicy::Pin)
        .map(|(reader, read)| (*reader, read.part))
        .collect();
    for (reader, part) in declared {
        if merged.get(&(reader, part, true)).is_none_or(|entry| entry.0 == 0) {
            problem(format!(
                "pinned reader not exercised: {reader} never read {part:?} through its pin"
            ));
        }
    }
    reads
}

/// The players the server shows the client `index` standing at `at`: every other player of its instance and of the
/// instance linked to it (as the engine resolves the link), but invisible game masters, by character number.
fn drawn_players(world: &ProbeWorld, index: usize, at: game_api::Location) -> BTreeSet<u64> {
    let Some(shard) = world.shard_of(index) else {
        return BTreeSet::new();
    };
    let server = shard.world();
    let linked = server.linked_instance(&world.current, at.instance);
    [Some(at.instance), linked]
        .into_iter()
        .flatten()
        .filter_map(|instance| server.instance(instance))
        .flat_map(|instance| instance.players().iter())
        .filter_map(|&key| server.player(key))
        .filter(|other| !other.flags.invisible && Some(other.character()) != world.character(index))
        .map(|other| other.character().get())
        .collect()
}

/// The world agrees with the version it runs on: no fault, no client disconnected, every server-side checker passes,
/// and every client model matches the server and the version (its cell is the server's and walkable, it draws its
/// map's client map, its speed is its class's base speed, the portals and the players it drew are its map's).
pub fn world(world: &mut ProbeWorld, problem: &mut dyn FnMut(String)) {
    for fault in world.sim.faults() {
        problem(format!("a fault: {fault:?}"));
    }
    for violation in world.sim.check_content() {
        problem(format!(
            "the {} checker of {:?}: {}",
            violation.system, violation.part, violation.message
        ));
    }
    let world = &*world;
    let content = &world.current;
    let view = View::<ProbeReads>::new(content);
    for (index, client) in world.clients.iter().enumerate() {
        let who = format!("{} ({})", client.role, client.name);
        if world.sim.is_closed(client.session) {
            if world.sim.moved_to(client.session).is_none() {
                problem(format!("{who} was disconnected"));
            }
            continue;
        }
        let Some(player) = world.player(index) else {
            problem(format!("{who} is not in the world"));
            continue;
        };
        let Some(at) = player.location() else {
            problem(format!("{who} stands on no map"));
            continue;
        };
        let model = &client.model;
        if model.cell != Some(at.cell) {
            problem(format!(
                "{who}: the client believes it stands on {:?}, the server has {:?} on map {}",
                model.cell, at.cell, at.map
            ));
        }
        match view.grid(at.map) {
            None => problem(format!(
                "{who} stands on map {}, which the version does not define",
                at.map
            )),
            Some(grid) if !grid.is_walkable(at.cell) => {
                problem(format!("{who} stands on {:?} of map {}, not walkable", at.cell, at.map));
            }
            Some(_) => {}
        }
        if model.client_map != view.client_map(at.map) {
            problem(format!(
                "{who}: the client draws client map {:?}, map {} is drawn as {:?}",
                model.client_map,
                at.map,
                view.client_map(at.map)
            ));
        }
        let window = rules::stats::window(&player.stats.sheet);
        if player.speed != window.speed || model.speed != Some(window.speed) {
            problem(format!(
                "{who}: speed {} on the server, {:?} on the client, its sheet gives {}",
                player.speed, model.speed, window.speed
            ));
        }
        window_problems(&who, model, &window, problem);
        let worn: BTreeSet<(u8, u32)> = player
            .items()
            .worn()
            .map(|(slot, item)| (slot.code(), item.vnum.get()))
            .collect();
        if model.equipment.as_deref().map(worn_in_equip) != Some(worn.clone()) {
            problem(format!(
                "{who}: the client's equipment is {:?}, the server's worn items are {worn:?}",
                model.equipment
            ));
        }
        let expected: BTreeMap<u32, String> = view
            .portals_on(at.map)
            .map(|portal| {
                let mut line = String::new();
                let packet = PortalOnMap {
                    x: portal.cell().x,
                    y: portal.cell().y,
                    destination: portal.destination().map(),
                    portal_type: portal.kind(),
                    portal: portal.id(),
                    disabled: portal.is_disabled(),
                };
                proto::encode_into(&packet, &mut line);
                (portal.id().get(), line)
            })
            .collect();
        let drawn = drawn_players(world, index, at);
        if model.players != drawn {
            problem(format!(
                "{who}: the client draws players {:?} on map {}, the server shows it {drawn:?}",
                model.players, at.map
            ));
        }
        if model.portals != expected {
            problem(format!(
                "{who}: the client drew {:?} on map {}, the version has {:?}",
                model.portals.values().collect::<Vec<_>>(),
                at.map,
                expected.values().collect::<Vec<_>>()
            ));
        }
    }
}

/// What a client's character window must show of its sheet's window: its last `sc` field for field, and the maxima of
/// its last `stat` (`docs/spec/stats/api.md` §2).
fn window_problems(who: &str, model: &super::ClientModel, w: &rules::stats::Window, problem: &mut dyn FnMut(String)) {
    let attack = |a: &rules::stats::WindowAttack| {
        [
            i64::from(a.kind),
            i64::from(a.upgrade),
            i64::from(a.min),
            i64::from(a.max),
            i64::from(a.hit),
            i64::from(a.crit_chance),
            i64::from(a.crit_damage),
        ]
    };
    let mut expected: Vec<i64> = attack(&w.main).into_iter().chain(attack(&w.secondary)).collect();
    expected.extend([
        i64::from(w.armor_upgrade),
        i64::from(w.melee_defence),
        i64::from(w.melee_dodge),
        i64::from(w.ranged_defence),
        i64::from(w.ranged_dodge),
        i64::from(w.magic_defence),
    ]);
    expected.extend(w.resistances.map(i64::from));
    let shown: Option<Vec<i64>> = model.statistics.as_deref().map(|line| {
        line.split(' ')
            .skip(1)
            .map(|field| field.parse().unwrap_or(i64::MIN))
            .collect()
    });
    if shown.as_ref() != Some(&expected) {
        problem(format!(
            "{who}: the client's `sc` is {:?}, its sheet gives {expected:?}",
            model.statistics
        ));
    }
    let maxima = (
        u32::try_from(w.hp_max).unwrap_or(0),
        u32::try_from(w.mp_max).unwrap_or(0),
    );
    if model.maxima != Some(maxima) {
        problem(format!(
            "{who}: the client's HP and MP maxima are {:?}, its sheet gives {maxima:?}",
            model.maxima
        ));
    }
}

/// The (slot, item) pairs of an `equip` line: `equip <main> <armour> <slot>.<vnum>.<rarity>.<upgrade>.0.<runes> ...`.
fn worn_in_equip(line: &str) -> BTreeSet<(u8, u32)> {
    line.split(' ')
        .skip(3)
        .filter_map(|item| {
            let mut fields = item.split('.');
            Some((fields.next()?.parse().ok()?, fields.next()?.parse().ok()?))
        })
        .collect()
}

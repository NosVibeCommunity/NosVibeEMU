//! Live reload in a shard (`docs/spec/content/reload.md` §4–5, decisions D39–D41, D51): the commit of a new content
//! version, the reconcile queue and its budget, the engine's reconcilers, the dry run's impact, the checkers, the pin
//! table as the host sees it, and read tracking.

use crate::dispatch::{ENGINE, Scope};
use crate::message::Commit;
use crate::shard::Shard;
use content::reload::{ContentPart, ReloadPolicy};
use content::{Content, ContentVersion, Declared, Diff, ReadLog, Touched, View};
use game_api::{Ctx, EngineReads, Event, PinKey, Reconciler, Request};
use ids::{ChannelId, CharacterId, MapId};
use packets::entity::EntityRef;
use packets::movement::{Condition, Teleported};
use std::collections::VecDeque;
use std::sync::Arc;
use world::{Audience, GameTime, MapInstance, MapInstanceId, Player, PlayerKey, landing_cell};

/// The most reconcile items a shard runs per step, after its inbox (D40): a commit that touches many open instances
/// spreads over steps rather than holding one.
pub const RECONCILE_BUDGET: usize = 256;

/// The most players one run of a player-by-player reconciler looks at (one unit of [`RECONCILE_BUDGET`]).
const PLAYER_BATCH: usize = 64;

/// A reconciler of the engine that repairs the whole shard at once: its state is per player, and a player may move
/// between instances before a per-instance item reached it.
type ShardReconciler = for<'s> fn(&mut Ctx<'s>, &Diff);

/// A reconciler of the engine that works through an instance's players, as they stood when its item first ran: it
/// handles the players it is given, in order, and returns after the first one it asks to change maps; how many it
/// handled. Each run is settled on its own, so a map change's events and requests always fit the settle budget, and
/// an instance of any size is repaired whole, over as many runs (and steps) as it needs.
type PlayerReconciler = for<'s> fn(&mut Ctx<'s>, &Diff, MapInstanceId, &[PlayerKey]) -> usize;

/// What a reconciler runs on.
#[derive(Clone, Copy, Debug)]
enum EngineRun {
    /// Each open instance of a touched map, player by player.
    Players(PlayerReconciler),
    /// Each open instance of a touched map, at once (the systems').
    Instance(Reconciler),
    /// The whole shard, once.
    Shard(ShardReconciler),
    /// The whole shard, once, as engine code (it releases what the engine holds): the links.
    Links,
}

/// One of the engine's reconcilers (`docs/spec/content/reload.md` §5).
#[derive(Clone, Copy, Debug)]
struct EngineReconciler {
    part: ContentPart,
    run: EngineRun,
    /// Its checker; none when the state it repairs is the clients' (the probe checks it through its client model).
    check: Option<game_api::Checker>,
}

/// The engine's reconcilers, in the order they run (before the systems'): the grid (players on a removed map, a map
/// drawn as another client map, a cell no longer walkable), the links (who the clients draw across a link) and the
/// base speeds.
const ENGINE_RECONCILERS: [EngineReconciler; 3] = [
    EngineReconciler {
        part: ContentPart::MapGrid,
        run: EngineRun::Players(reconcile_grid),
        check: Some(check_grid),
    },
    EngineReconciler {
        part: ContentPart::MapAttributes,
        run: EngineRun::Links,
        check: None,
    },
    EngineReconciler {
        part: ContentPart::BaseSpeed,
        run: EngineRun::Shard(reconcile_speed),
        check: Some(check_speed),
    },
];

/// Every part the engine declares `Reconcile` has its reconciler above, and only those (D37, as the registry checks
/// the systems).
const _: () = {
    let reads = <EngineReads as Declared>::READS;
    let mut i = 0;
    while i < reads.len() {
        let reconcile = matches!(reads[i].policy, ReloadPolicy::Reconcile);
        let mut found = false;
        let mut j = 0;
        while j < ENGINE_RECONCILERS.len() {
            found |= ENGINE_RECONCILERS[j].part as u8 == reads[i].part as u8;
            j += 1;
        }
        assert!(
            reconcile == found,
            "the engine reconciles exactly the parts it declares `Reconcile`"
        );
        i += 1;
    }
    assert!(ENGINE_RECONCILERS.len() == 3);
};

/// What one reconciler's items are queued for in a commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReconcileScope {
    /// One item per open instance of a map the part's change touches.
    Instances,
    /// One item for the whole shard.
    Shard,
}

/// The parts the engine reconciles itself, in the order its reconcilers run (the systems' are in the registry, each
/// [`ReconcileScope::Instances`]), with what each queues items for.
pub fn engine_reconcilers() -> impl Iterator<Item = (ContentPart, ReconcileScope)> {
    ENGINE_RECONCILERS.into_iter().map(|reconciler| {
        let scope = match reconciler.run {
            EngineRun::Shard(_) | EngineRun::Links => ReconcileScope::Shard,
            EngineRun::Players(_) | EngineRun::Instance(_) => ReconcileScope::Instances,
        };
        (reconciler.part, scope)
    })
}

/// How an item left the queue.
#[derive(Clone, Copy, Debug)]
enum Finish {
    /// It ran (whole).
    Ran,
    /// Its instance was gone before it ran.
    Stale,
}

/// Whose reconciler an item runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Which {
    /// The engine's, by index in [`ENGINE_RECONCILERS`].
    Engine(usize),
    /// A system's, by index in the registry's reconcilers.
    System(usize),
}

/// One item of reconcile work: a reconciler on an instance (or the whole shard), and the count it adds to.
#[derive(Clone, Copy, Debug)]
struct Item {
    which: Which,
    instance: Option<MapInstanceId>,
    count: usize,
}

/// What a commit's reconcile did so far ([`Shard::reconcile_report`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReconcileReport {
    /// The version committed.
    pub version: ContentVersion,
    /// The version before it.
    pub previous: ContentVersion,
    /// When the shard took the commit.
    pub at: GameTime,
    /// Per (reconciler, part), in the order they run: the items queued and run.
    pub counts: Vec<ReconcileCount>,
    /// Every item that ran, in the order it finished: whose and on which instance (the probe checks which instances
    /// each reconciler ran on, not only how many).
    pub ran: Vec<ReconcileRun>,
    /// Items whose instance was gone when their turn came (dropped by a fault, wound down), and items the shard dropped
    /// when it stopped.
    pub stale: u64,
    /// Faults while the items ran: their reconcilers' (contained: the instance was dropped and its players moved to
    /// safety) and those of what they asked (map changes, entity refreshes, their events).
    pub faults: u64,
}

impl ReconcileReport {
    /// Whether every item queued ran or was found stale.
    #[must_use]
    pub fn settled(&self) -> bool {
        self.counts.iter().map(|c| c.queued).sum::<u64>() == self.counts.iter().map(|c| c.ran).sum::<u64>() + self.stale
    }
}

/// The work of one reconciler of one part in a commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReconcileCount {
    /// The system ([`game_api::ENGINE`] for the engine's).
    pub system: &'static str,
    /// The part.
    pub part: ContentPart,
    /// Items queued: one per open instance of a touched map, one for a reconciler of the whole shard.
    pub queued: u64,
    /// Items run (faulted ones included).
    pub ran: u64,
}

/// One item of a commit's reconcile that ran ([`ReconcileReport::ran`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReconcileRun {
    /// The reconciler's system ([`game_api::ENGINE`] for the engine's).
    pub system: &'static str,
    /// The part.
    pub part: ContentPart,
    /// The open instance it ran on; none for a reconciler of the whole shard.
    pub instance: Option<MapInstanceId>,
}

/// The reconcile work of the last commit.
#[derive(Debug, Default)]
pub(crate) struct Reconciling {
    items: VecDeque<Item>,
    diff: Option<Arc<Diff>>,
    /// The version before the commit, for [`Ctx::previous_view`] while an item runs.
    pub(crate) previous: Option<Arc<Content>>,
    report: Option<ReconcileReport>,
    /// The players the item at the front of the queue works through ([`PlayerReconciler`]), from `cursor` on; `cursor`
    /// is `None` until it first runs.
    players: Vec<PlayerKey>,
    cursor: Option<usize>,
}

impl Reconciling {
    /// How many items wait.
    pub(crate) fn pending(&self) -> usize {
        self.items.len()
    }
}

/// A violation a checker found: the state a reconciler keeps does not agree with the current version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    /// The reconciler's system ([`game_api::ENGINE`] for the engine's).
    pub system: &'static str,
    /// Its part.
    pub part: ContentPart,
    /// What is wrong.
    pub message: String,
}

/// What a commit of a version would touch in a shard ([`Shard::impact`]): the live part of the dry run. Read-only.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Impact {
    /// Open instances of touched maps, by key, with the parts that touch each.
    pub instances: Vec<InstanceImpact>,
    /// Players on a map the version removes: moved to the safe place.
    pub on_removed_maps: Vec<CharacterId>,
    /// Players on a map drawn as another client map: their map is changed to itself.
    pub on_redrawn_maps: Vec<CharacterId>,
    /// Players on a cell the version blocks: moved to the nearest walkable cell.
    pub on_blocked_cells: Vec<CharacterId>,
    /// Players whose speed changes.
    pub speed_changes: Vec<CharacterId>,
    /// Pins of versions older than the one committed (they keep reading theirs).
    pub pins: Vec<PinInfo>,
}

/// An open instance a commit touches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceImpact {
    /// The instance.
    pub instance: MapInstanceId,
    /// Its map.
    pub map: MapId,
    /// Its channel.
    pub channel: ChannelId,
    /// How many players stand on it.
    pub players: usize,
    /// The parts whose change touches its map, in [`ContentPart::ALL`] order: `Portals` means a new `gp` list.
    pub parts: Vec<ContentPart>,
}

/// A pin, as the host lists it (`content.status`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinInfo {
    /// Its key.
    pub key: PinKey,
    /// The system that holds it.
    pub system: &'static str,
    /// The version it keeps.
    pub version: ContentVersion,
    /// When it was made.
    pub since: GameTime,
}

/// Whether a part's change touches `map`.
fn touches(touched: Touched<'_>, map: MapId) -> bool {
    match touched {
        Touched::None => false,
        Touched::All => true,
        Touched::Maps(maps) => maps.binary_search(&map).is_ok(),
    }
}

impl Shard {
    /// Switches to a new version ([`crate::Inbound::Commit`], D39) and queues its reconcile work (D40): one item per
    /// (reconciler, open instance of a map the part's change touches), the engine's reconcilers first, then the
    /// systems' in registry order, instances in key order; the engine's base-speed reconciler is one item for the
    /// whole shard. Work a commit before left unfinished runs first, at once: each commit is reconciled against the
    /// version before it.
    pub(crate) fn commit(&mut self, commit: Commit) {
        while self.run_reconcile_item() {}
        let Commit { content, diff } = commit;
        let previous = core::mem::replace(&mut self.env.content, content);
        // Until the link reconcile runs, the clients draw the links of the version before: hold them.
        let held = if diff.maps(ContentPart::MapAttributes) == Touched::None {
            Vec::new()
        } else {
            changed_links(&previous, &self.env.content, &diff)
        };
        self.state.world.hold_links(held);
        let mut report = ReconcileReport {
            version: self.env.content.version(),
            previous: previous.version(),
            at: self.state.now,
            counts: Vec::new(),
            ran: Vec::new(),
            stale: 0,
            faults: 0,
        };
        let engine = ENGINE_RECONCILERS.iter().enumerate().map(|(index, r)| {
            (
                Which::Engine(index),
                ENGINE,
                r.part,
                matches!(r.run, EngineRun::Shard(_) | EngineRun::Links),
            )
        });
        let systems = self
            .env
            .registry
            .reconcilers()
            .iter()
            .enumerate()
            .map(|(index, r)| (Which::System(index), r.system, r.part, false));
        let mut items = VecDeque::new();
        for (which, system, part, whole_shard) in engine.chain(systems) {
            let touched = diff.maps(part);
            if touched == Touched::None {
                continue;
            }
            let count = report.counts.len();
            let before = items.len();
            if whole_shard {
                items.push_back(Item {
                    which,
                    instance: None,
                    count,
                });
            } else {
                for (instance, open) in self.state.world.instances() {
                    if touches(touched, open.map()) {
                        items.push_back(Item {
                            which,
                            instance: Some(instance),
                            count,
                        });
                    }
                }
            }
            report.counts.push(ReconcileCount {
                system,
                part,
                queued: (items.len() - before) as u64,
                ran: 0,
            });
        }
        let mut players = core::mem::take(&mut self.state.reconciling.players);
        players.clear();
        self.state.reconciling = Reconciling {
            items,
            diff: Some(diff),
            previous: Some(previous),
            report: Some(report),
            players,
            cursor: None,
        };
        self.release_finished_reconcile();
    }

    /// Runs at most [`RECONCILE_BUDGET`] runs of the reconcile queue's items at `now` (an item is one run, but the
    /// engine's grid reconciler, which runs once per [`PLAYER_BATCH`] players or map change), each under its instance's
    /// fault scope (a panic poisons the instance as any handler's does: its players go to the safe place; the
    /// reconcile goes on), each followed by what it asked (map changes, entity refreshes). The host calls it after the
    /// inbox, before the timers; a stopped shard runs none.
    pub fn run_reconciles(&mut self, now: GameTime) {
        self.advance(now);
        if self.state.stopped {
            return;
        }
        if let Some(recorder) = &mut self.state.recorder
            && !self.state.reconciling.items.is_empty()
        {
            recorder.push(crate::record::Event::Reconciles { at: now });
        }
        for _ in 0..RECONCILE_BUDGET {
            if !self.run_reconcile_item() {
                break;
            }
        }
    }

    /// How many reconcile items wait: the commit's `done` is answered once none does and the output is flushed.
    #[must_use]
    pub fn reconciles_pending(&self) -> usize {
        self.state.reconciling.items.len()
    }

    /// What the last commit's reconcile did so far; `None` before the first commit.
    #[must_use]
    pub fn reconcile_report(&self) -> Option<&ReconcileReport> {
        self.state.reconciling.report.as_ref()
    }

    /// Runs the next reconcile item, or the next run of the one under way; whether there was one.
    fn run_reconcile_item(&mut self) -> bool {
        let Some(&item) = self.state.reconciling.items.front() else {
            return false;
        };
        let Some(diff) = self.state.reconciling.diff.clone() else {
            return false;
        };
        if let Some(instance) = item.instance
            && self.state.world.instance(instance).is_none()
        {
            // Gone before the item's first run: stale. Gone during its work (a fault of what it asked): done.
            let started = self.state.reconciling.cursor.is_some();
            self.finish_reconcile_item(item, if started { Finish::Ran } else { Finish::Stale });
            return true;
        }
        let (system, run) = match item.which {
            Which::Engine(index) => {
                let Some(reconciler) = ENGINE_RECONCILERS.get(index) else {
                    self.finish_reconcile_item(item, Finish::Ran);
                    return true;
                };
                (ENGINE, reconciler.run)
            }
            Which::System(index) => {
                let Some(reconciler) = self.env.registry.reconcilers().get(index) else {
                    self.finish_reconcile_item(item, Finish::Ran);
                    return true;
                };
                (reconciler.system, EngineRun::Instance(reconciler.reconcile))
            }
        };
        let scope = Scope {
            system,
            during: "reconcile",
            instance: item.instance,
        };
        let faults = self.state.stats.faults;
        let done = match (run, item.instance) {
            (EngineRun::Players(reconcile), Some(instance)) => self.run_players(scope, reconcile, &diff, instance),
            (EngineRun::Instance(reconcile), Some(instance)) => {
                let _ = self.call_seeing(scope, true, |ctx| reconcile(ctx, &diff, instance));
                true
            }
            (EngineRun::Shard(reconcile), _) => {
                let _ = self.call_seeing(scope, true, |ctx| reconcile(ctx, &diff));
                true
            }
            (EngineRun::Links, _) => {
                self.reconcile_links();
                true
            }
            (EngineRun::Players(_) | EngineRun::Instance(_), None) => true,
        };
        self.settle();
        // Every fault of the run counts: the reconciler's and those of what it asked (a map join, an entity refresh).
        let faulted = self.state.stats.faults - faults;
        if let Some(report) = &mut self.state.reconciling.report {
            report.faults += faulted;
        }
        if done {
            self.finish_reconcile_item(item, Finish::Ran);
        }
        true
    }

    /// One run of a player-by-player reconciler on `instance`: the next [`PLAYER_BATCH`] players of those that stood on
    /// it when the item first ran, up to the first it asks to change maps. Whether the item is done.
    fn run_players(&mut self, scope: Scope, reconcile: PlayerReconciler, diff: &Diff, instance: MapInstanceId) -> bool {
        let reconciling = &mut self.state.reconciling;
        let mut players = core::mem::take(&mut reconciling.players);
        let from = match reconciling.cursor {
            Some(from) => from,
            None => {
                players.clear();
                if let Some(open) = self.state.world.instance(instance) {
                    players.extend_from_slice(open.players());
                }
                0
            }
        };
        let to = players.len().min(from + PLAYER_BATCH);
        let batch = players.get(from..to).unwrap_or_default();
        let outcome = self.call_seeing(scope, true, |ctx| reconcile(ctx, diff, instance, batch));
        // At least one player a run: the queue always moves on.
        let next = from + outcome.map_or(0, |handled| handled.min(to - from)).max(1);
        let done = outcome.is_err() || next >= players.len();
        self.state.reconciling.players = players;
        self.state.reconciling.cursor = (!done).then_some(next);
        done
    }

    /// Takes the item at the front of the queue off it, counted as run or stale.
    fn finish_reconcile_item(&mut self, item: Item, finish: Finish) {
        let reconciling = &mut self.state.reconciling;
        reconciling.items.pop_front();
        reconciling.cursor = None;
        if let Some(report) = &mut reconciling.report {
            match finish {
                Finish::Ran => {
                    if let Some(count) = report.counts.get_mut(item.count) {
                        count.ran += 1;
                        report.ran.push(ReconcileRun {
                            system: count.system,
                            part: count.part,
                            instance: item.instance,
                        });
                    }
                }
                Finish::Stale => report.stale += 1,
            }
        }
        self.release_finished_reconcile();
    }

    /// A stopped shard drops the work left (counted as stale) and lets go of the previous version: nothing will run
    /// it, and the commit's `done` must not wait for it.
    pub(crate) fn drop_reconciles(&mut self) {
        let reconciling = &mut self.state.reconciling;
        if let Some(report) = &mut reconciling.report {
            report.stale += reconciling.items.len() as u64;
        }
        reconciling.items.clear();
        reconciling.cursor = None;
        self.state.world.release_links();
        self.release_finished_reconcile();
    }

    /// Lets go of the previous version and the diff once the queue is empty: nothing reads them any more.
    fn release_finished_reconcile(&mut self) {
        let reconciling = &mut self.state.reconciling;
        if reconciling.items.is_empty() {
            reconciling.diff = None;
            reconciling.previous = None;
            reconciling.players.clear();
        }
    }

    /// The engine's link reconcile, once for the whole shard (D41, council P3A): what the clients draw across links
    /// follows the version now. The links held since the commit ([`world::World::hold_links`]) are let go; then, on
    /// each channel, for each pair of open base instances of maps a link joined and no longer joins, each side's
    /// players are told that the other's left (`out`), and for each pair a link now joins, [`Event::Linked`] is raised
    /// so each side is drawn to the other (`in` with the link's `cl`, by presence). Invisible game masters are never
    /// shown. All in one run of the queue: between the commit and here every broadcast and join read the held links.
    ///
    /// Source: here; the reference server joins its town and sea twin at each map join, both ways
    /// (`docs/spec/world/visibility.md` §1), which is what a new link sends at once.
    fn reconcile_links(&mut self) {
        let held = self.state.world.release_links();
        let view = self.env.view();
        let is_held = |map: MapId| held.binary_search_by_key(&map, |&(held, _)| held).is_ok();
        // Each pair once: from the lower map, unless the other side is not held (cannot happen: links are mutual).
        let once = |map: MapId, other: MapId| map < other || !is_held(other);
        let mut gone = Vec::new();
        let mut made = Vec::new();
        for &(map, before) in &held {
            let now = view.map(map).and_then(content::MapAttributesRef::linked);
            for &channel in &self.env.config.channels {
                let Some(here) = self.state.world.base_instance(channel, map) else {
                    continue;
                };
                let instance = |other: MapId| self.state.world.base_instance(channel, other);
                if let Some(there) = before.filter(|&other| once(map, other)).and_then(instance) {
                    gone.push((here, there));
                }
                if let Some(there) = now.filter(|&other| once(map, other)).and_then(instance) {
                    made.push((here, there));
                }
            }
        }
        for (here, there) in gone {
            self.tell_all_out(here, there);
            self.tell_all_out(there, here);
        }
        for (instance, linked) in made {
            let _ = self.raise(Event::Linked { instance, linked });
        }
    }

    /// What committing `content` (whose difference from the version the shard runs on is `diff`) would touch here:
    /// the open instances of touched maps and their players, the players it moves (on removed maps, on maps drawn as
    /// another client map, on cells it blocks), the players whose speed it changes, and the pins of older versions.
    /// Changes nothing (`content.plan`, D39).
    #[must_use]
    pub fn impact(&self, content: &Content, diff: &Diff) -> Impact {
        let before = View::<EngineReads>::new(&self.env.content);
        let after = View::<EngineReads>::new(content);
        let mut impact = Impact::default();
        for (instance, open) in self.state.world.instances() {
            let map = open.map();
            let parts: Vec<ContentPart> = diff.parts().filter(|&part| touches(diff.maps(part), map)).collect();
            if !parts.is_empty() {
                impact.instances.push(InstanceImpact {
                    instance,
                    map,
                    channel: open.channel(),
                    players: open.players().len(),
                    parts,
                });
            }
        }
        let grid_touched = diff.maps(ContentPart::MapGrid);
        for (_, player) in self.state.world.players() {
            let character = player.character();
            if diff.base_speed().contains(&player.appearance.class)
                && after.base_speed(player.appearance.class) != player.speed
            {
                impact.speed_changes.push(character);
            }
            let Some(at) = player.location() else {
                continue;
            };
            if !touches(grid_touched, at.map) {
                continue;
            }
            match after.grid(at.map) {
                None => impact.on_removed_maps.push(character),
                Some(_) if after.client_map(at.map) != before.client_map(at.map) => {
                    impact.on_redrawn_maps.push(character);
                }
                Some(grid) if !grid.is_walkable(at.cell) => impact.on_blocked_cells.push(character),
                Some(_) => {}
            }
        }
        impact.pins = self.pins().filter(|pin| pin.version < content.version()).collect();
        impact
    }

    /// Runs every checker on the state the reconcilers keep, against the version the shard runs on: the engine's
    /// (every player on a walkable cell of a map the version defines; every speed its class's base speed), then the
    /// systems' in registry order (`content.check`, the probe). A checker that panics is reported as a fault and as a
    /// violation.
    pub fn check_content(&mut self) -> Vec<Violation> {
        let engine = ENGINE_RECONCILERS.iter().map(|r| (ENGINE, r.part, r.check));
        let systems = self
            .env
            .registry
            .reconcilers()
            .iter()
            .map(|r| (r.system, r.part, r.check));
        let checkers: Vec<_> = engine.chain(systems).collect();
        let mut violations = Vec::new();
        let mut found = Vec::new();
        for (system, part, check) in checkers {
            let Some(check) = check else {
                continue;
            };
            found.clear();
            let scope = Scope {
                system,
                during: "check",
                instance: None,
            };
            if self.call(scope, |ctx| check(ctx, &mut found)).is_err() {
                found.push("the checker failed; the fault is logged".to_owned());
            }
            violations.extend(found.drain(..).map(|message| Violation { system, part, message }));
        }
        violations
    }

    /// Every pin the shard holds, by key: its system, the version it keeps and its age (`content.status`).
    pub fn pins(&self) -> impl Iterator<Item = PinInfo> + '_ {
        self.state.pins.iter().map(|(key, pin)| PinInfo {
            key,
            system: pin.system(),
            version: pin.version(),
            since: pin.since(),
        })
    }

    /// Attaches a read log: from now on every view the shard builds notes its reader, part and version in it (the
    /// probe, D47). Build it from the registry's declarations (`Registry::reads`).
    pub fn attach_read_log(&mut self, log: ReadLog) {
        self.env.read_log = Some(Box::new(log));
    }

    /// The read log attached, if any.
    #[must_use]
    pub fn read_log(&self) -> Option<&ReadLog> {
        self.env.read_log.as_deref()
    }

    /// Detaches the read log and hands it back: views note nothing any more.
    pub fn detach_read_log(&mut self) -> Option<ReadLog> {
        self.env.read_log.take().map(|log| *log)
    }
}

/// The maps whose link differs between two versions (a link added, removed or moved, a linked map added or removed),
/// each with the map it was linked to in `before`, by map.
fn changed_links(before: &Content, after: &Content, diff: &Diff) -> Vec<(MapId, Option<MapId>)> {
    let (before, after) = (View::<EngineReads>::new(before), View::<EngineReads>::new(after));
    let grid = diff.map_grid();
    let maps = diff
        .map_attributes()
        .changed()
        .iter()
        .chain(grid.added())
        .chain(grid.removed());
    let mut links: Vec<(MapId, Option<MapId>)> = maps
        .filter_map(|&map| {
            let linked = |view: View<'_, EngineReads>| view.map(map).and_then(content::MapAttributesRef::linked);
            let old = linked(before);
            (old != linked(after)).then_some((map, old))
        })
        .collect();
    links.sort_unstable();
    links.dedup();
    links
}

/// The engine's grid reconciler, on one open instance of a map whose grid part changed (D41), for the players it is
/// given ([`PlayerReconciler`]): every player of a map the version removed, or now drawn as another client map, has
/// its map changed to itself (`RejoinMap`: on a removed map, to the safe place; the client loads the map again); every
/// other player whose cell is no longer walkable is put on the nearest walkable cell (at most 32 steps away, else a
/// random position of the map: `world::landing_cell`; a map with no walkable cell left sends it to the safe place),
/// its walk in flight forgotten, and the map sees it there (`tp`; an invisible game master's to itself only). The
/// others keep their cell and walk. A player no longer on the instance joined its map since, on the new version: it
/// is skipped.
///
/// Source: here (`docs/plan/phase-3.md`, "Every kind and what a reload does to it"); `tp` as a refused walk and a
/// teleport on the map send it (`movement.md` §2.6, `portals.md` §3).
fn reconcile_grid(ctx: &mut Ctx<'_>, _: &Diff, instance: MapInstanceId, players: &[PlayerKey]) -> usize {
    let Some(map) = ctx.world().instance(instance).map(MapInstance::map) else {
        return players.len();
    };
    let now = ctx.view::<EngineReads>();
    let Some(before) = ctx.previous_view::<EngineReads>() else {
        return players.len();
    };
    let grid = now.grid(map).filter(|_| now.client_map(map) == before.client_map(map));
    for (index, &player) in players.iter().enumerate() {
        let Some(at) = ctx
            .player(player)
            .and_then(Player::location)
            .filter(|at| at.instance == instance)
        else {
            continue;
        };
        let landing = match grid {
            None => None,
            Some(grid) if grid.is_walkable(at.cell) => continue,
            Some(grid) => landing_cell(grid, at.cell, ctx.rng()),
        };
        match landing {
            Some(cell) => put_on_cell(ctx, player, cell),
            None => {
                // The map change runs after this run, settled on its own.
                ctx.request(Request::RejoinMap { player });
                return index + 1;
            }
        }
    }
    players.len()
}

/// Puts a player on another cell of its map at once: its walk in flight ends, and the map sees it there (`tp`; an
/// invisible game master's to itself only).
fn put_on_cell(ctx: &mut Ctx<'_>, player: PlayerKey, cell: content::CellPos) {
    if ctx.move_player(player, cell).is_err() {
        return;
    }
    let Some(moved) = ctx.player_mut(player) else {
        return;
    };
    moved.last_walk = None;
    let (character, invisible, instance) = (moved.character(), moved.flags.invisible, moved.instance());
    let Some(instance) = instance else {
        return;
    };
    let tp = Teleported {
        entity: EntityRef::player(character),
        x: cell.x,
        y: cell.y,
        unknown_4: 0,
    };
    let audience = if invisible {
        Audience::Player(player)
    } else {
        Audience::Map(instance)
    };
    ctx.broadcast(audience, &tp);
}

/// The engine's base-speed reconciler, once for the whole shard: every player of a class whose base speed changed
/// gets the new one (no other speed source exists before Phase 4's stat sheets, which take this reconciler over) and,
/// when it stands on a map and its speed changed, a `cond` to itself; the others see the speed in its next `mv`.
/// Whole-shard rather than per instance: a player that took a portal from an instance not reconciled yet to one
/// reconciled already would keep its old speed.
///
/// Source: plan (phase 2 reload table), `movement.md` §7; `cond` is how the client learns its speed (`entry.md`).
fn reconcile_speed(ctx: &mut Ctx<'_>, diff: &Diff) {
    let view = ctx.view::<EngineReads>();
    let players: Vec<PlayerKey> = ctx
        .world()
        .players()
        .filter(|(_, player)| diff.base_speed().contains(&player.appearance.class))
        .map(|(key, _)| key)
        .collect();
    for player in players {
        let Some(row) = ctx.player_mut(player) else {
            continue;
        };
        let speed = view.base_speed(row.appearance.class);
        if row.speed == speed {
            continue;
        }
        row.speed = speed;
        if row.location().is_none() {
            continue;
        }
        let condition = Condition {
            entity: EntityRef::player(row.character()),
            cannot_attack: false,
            cannot_move: false,
            speed,
        };
        ctx.send(player, &condition);
    }
}

/// The grid's checker: every placed player stands on a map the version defines, on a walkable cell.
fn check_grid(ctx: &Ctx<'_>, violations: &mut Vec<String>) {
    let view = ctx.view::<EngineReads>();
    for (_, player) in ctx.world().players() {
        let Some(at) = player.location() else {
            continue;
        };
        match view.grid(at.map) {
            None => violations.push(format!(
                "character {} stands on map {}, which the version does not define",
                player.character(),
                at.map
            )),
            Some(grid) if !grid.is_walkable(at.cell) => violations.push(format!(
                "character {} stands on ({}, {}) of map {}, which is not walkable",
                player.character(),
                at.cell.x,
                at.cell.y,
                at.map
            )),
            Some(_) => {}
        }
    }
}

/// The base speed's checker: every player's speed is its class's base speed.
fn check_speed(ctx: &Ctx<'_>, violations: &mut Vec<String>) {
    let view = ctx.view::<EngineReads>();
    for (_, player) in ctx.world().players() {
        let base = view.base_speed(player.appearance.class);
        if player.speed != base {
            violations.push(format!(
                "character {} has speed {}, its class's base speed is {base}",
                player.character(),
                player.speed
            ));
        }
    }
}

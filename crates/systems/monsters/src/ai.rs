//! The monsters' and NPCs' AI on the map tick (`docs/spec/monsters/ai.md`, D85–D87).
//!
//! Each tick of an active instance walks its monsters, then its NPCs, in key order, and thinks for each whose
//! `next_think` is due; each think sets the next one. A think reads the monster's definition and the `[ai]` constants
//! of `progression.toml` at use, draws from the shard's generator, and allocates nothing.
//!
//! - **Idle**: a hostile monster looks for a player within its notice range (its team members join with it: D120);
//!   else, when it moves, it wanders (60 % of its thinks) toward a free cell within `wander_radius` of its spawn.
//! - **Chasing** / **Attacking**: it follows the nearest of its attackers (every player or companion it noticed or
//!   that hit it, with their side, at most eight: `ai.md` §3); out of reach it walks a step batch toward it; in reach it attacks at its basic attack's
//!   rhythm (`Event::MonsterAttacks`, answered by combat). An attacker's attention runs out `attention_ms` after it was
//!   last seen (noticed, a hit taken, in reach); with none left the monster returns.
//! - **Returning**: it walks to its spawn cell; a batch that does not move it counts as blocked, and past
//!   `return_blocked_steps` it stands where it is.

use crate::Reads;
use content::Ai as AiConstants;
use content::effects::StateFlag;
use content::{CellPos, Grid, MonsterDef, SkillAffects, SkillDef, SkillHit, SkillTarget};
use game_api::path::{Route, Search, neighbours, straight_step, walk};
use game_api::{
    ATTACKERS, AiState, Audience, Ctx, Entity, EntityKinds, Event, GameTime, MapInstance, MapInstanceId, MonsterKey,
    NpcKey, PlayerKey,
};
use ids::SkillVnum;
use packets::entity::EntityRef;
use packets::monsters::EntityEffect;
use packets::movement::Moved;
use rules::stats::FIXED_RACE;

/// The chance, in percent, that an idle think wanders (else it stands).
///
/// Source: reference server, monster and NPC update (`RandomNumber() < 60` before a walk around).
const WANDER_PERCENT: u64 = 60;

/// The chance, in percent, that a monster sharing its cell with another steps toward its target instead of attacking.
///
/// Source: reference server, monster fight (another monster on its cell: `RandomNumber() < 60`).
const DESTACK_PERCENT: u64 = 60;

/// How many cells a chaser's target may move away from its route's end before it searches again (D86).
const REPLAN_SLACK: u16 = 2;

/// The shortest time between two attacks, in milliseconds.
///
/// Source: reference server, monster fight (`tickToAdd < 800 ? 800`).
const MIN_ATTACK_MS: u64 = 800;

/// The shortest cast of an attack, in milliseconds.
///
/// Source: reference server, monster fight (`castTick < 200 ? 200`).
const MIN_CAST_MS: u64 = 200;

/// How many milliseconds a tenth of a second is (`monster.dat`'s times).
const TENTH_MS: u64 = 100;

/// The hostility of a monster that notices players in range (`ai.hostility`).
///
/// Source: reference server, hostility type "attack in range" (1). Its other values (pets 4, factions 23 and 24, quest
/// numbers above 20000, the amulet 100) are passive until their phases (plan, "AI and pathfinding").
const HOSTILE_TO_PLAYERS: i64 = 1;

/// The race "other": like the fixed race (`rules::stats::FIXED_RACE`), it notices without a mark.
///
/// Source: reference server, monster race type enum (`Other = 7`).
const OTHER_RACE: u8 = 7;

/// The `ai.behaviour` bit of a monster that cannot walk.
///
/// Source: reference server, monster behaviour flags (`CannotWalk = 1`).
const CANNOT_WALK: i64 = 1;

/// What a monster's definition says about its AI, read at each think.
#[derive(Clone, Copy, Debug)]
struct Kind {
    hostile: bool,
    notice_range: u16,
    walks: bool,
    speed: u8,
    range: u8,
    hit_chance: u64,
    cast_tenths: u64,
    cooldown_tenths: u64,
    /// Whether noticing a player shows no mark (race fixed or other).
    unmarked: bool,
}

impl Kind {
    fn of(def: &MonsterDef) -> Self {
        let (mut hostility, mut notice_range, mut behaviour, mut hit_chance, mut cast_tenths) = (0, 0, 0, 0, 0);
        for (name, value) in &def.ai {
            match &**name {
                "hostility" => hostility = *value,
                "notice_range" => notice_range = *value,
                "behaviour" => behaviour = *value,
                "basic_hit_chance" => hit_chance = *value,
                "basic_cast_time" => cast_tenths = *value,
                _ => {}
            }
        }
        Self {
            hostile: hostility == HOSTILE_TO_PLAYERS,
            notice_range: u16::try_from(notice_range).unwrap_or(0),
            walks: behaviour & CANNOT_WALK == 0 && def.speed > 0,
            speed: def.speed,
            range: def.attack.range,
            hit_chance: u64::try_from(hit_chance).unwrap_or(0),
            cast_tenths: u64::try_from(cast_tenths).unwrap_or(0),
            cooldown_tenths: u64::from(def.attack.cooldown),
            unmarked: matches!(def.race.race, OTHER_RACE | FIXED_RACE),
        }
    }
}

/// The speed of a monster chasing or returning: `chase_speed_percent` of its own, rounded down.
///
/// Source: reference server, monster movement (`Speed + Speed / 2` with a target or on the way home).
fn chase_speed(speed: u8, ai: &AiConstants) -> u8 {
    u8::try_from(u32::from(speed) * u32::from(ai.chase_speed_percent) / 100).unwrap_or(u8::MAX)
}

/// The cells of one step batch at `speed`: `step_batch_percent` of it, rounded up, at least one.
///
/// Source: reference server, monster movement (`⌈speed × 0.4⌉`, at least 1).
#[must_use]
pub fn batch(speed: u8, ai: &AiConstants) -> u8 {
    let cells = (u32::from(speed) * u32::from(ai.step_batch_percent)).div_ceil(100);
    u8::try_from(cells.max(1)).unwrap_or(u8::MAX)
}

/// The distance between two cells as the reference server measures ranges: the octile distance, rounded down.
///
/// Source: reference server, position distance (`min × √2 + max − min`, truncated).
#[must_use]
pub fn distance(a: CellPos, b: CellPos) -> u32 {
    let (dx, dy) = (u64::from(a.x.abs_diff(b.x)), u64::from(a.y.abs_diff(b.y)));
    let (low, high) = if dx < dy { (dx, dy) } else { (dy, dx) };
    // √2 to nine places, in integers: exact enough for any distance on a grid of `u16` sides.
    u32::try_from(low * 1_414_213_562 / 1_000_000_000 + high - low).unwrap_or(u32::MAX)
}

/// Whether `at` lies in the notice zone of radius `range` around `from`: the square of that radius with its corners
/// cut.
///
/// Source: reference server, the area check its character range queries use (`dx, dy ≤ r`; below 2 the square, below 5
/// also `dx + dy < 2r`, else `dx + dy ≤ r + r/2`).
#[must_use]
pub fn in_zone(from: CellPos, at: CellPos, range: u16) -> bool {
    let (dx, dy) = (u32::from(from.x.abs_diff(at.x)), u32::from(from.y.abs_diff(at.y)));
    let range = u32::from(range);
    let square = dx <= range && dy <= range;
    match range {
        0 | 1 => square,
        2..=4 => square && dx + dy < 2 * range,
        _ => square && dx + dy <= range + range / 2,
    }
}

/// The map tick's AI for `instance`: every monster, then every NPC, whose think is due, in key order.
pub fn tick(ctx: &mut Ctx<'_>, instance: MapInstanceId) {
    let ai = *ctx.view::<Reads>().progression().ai();
    if ai.idle_think_ms == 0 {
        // No `progression.toml`: no constants, so the monsters stand.
        return;
    }
    let now = ctx.now();
    let mut after = None;
    while let Some((key, monster)) = ctx.world().next_monster(instance, after) {
        after = Some(key);
        if monster.next_think <= now {
            think(ctx, key, &ai);
        }
    }
    let mut after = None;
    while let Some((key, npc)) = ctx.world().next_npc(instance, after) {
        after = Some(key);
        if npc.moves && npc.next_think <= now {
            think_npc(ctx, key, &ai);
        }
    }
}

/// The grid of `instance`'s map in the step's version.
fn grid<'c>(ctx: &Ctx<'c>, instance: MapInstanceId) -> Option<&'c Grid> {
    let map = ctx.world().instance(instance).map(MapInstance::map)?;
    ctx.view::<Reads>().grid(map)
}

/// The cell of a target a monster may keep: a living, visible player on the same instance, or a living companion
/// there (D120) whose owner is visible, on a cell where monsters aggro. Other entities are no targets (other
/// monsters: later phases).
///
/// Source: reference server, a monster's target checks (alive, on its map, not hidden, not on a cell without monster
/// aggro; a mate is a battle entity like a character).
fn target_cell(ctx: &Ctx<'_>, instance: MapInstanceId, target: Entity, grid: &Grid) -> Option<CellPos> {
    let (cell, allowed) = match target {
        Entity::Player(key) => {
            let player = ctx.player(key)?;
            let at = player.location()?;
            let allowed = at.instance == instance && !player.fight.is_dead() && !player.flags.invisible;
            (at.cell, allowed)
        }
        Entity::Mate(key) => {
            let (mate, record) = ctx.world().mate_record(key)?;
            let owner = ctx.player(mate.owner())?;
            let allowed = key.instance() == instance && record.is_alive() && !owner.flags.invisible;
            (mate.cell(), allowed)
        }
        _ => return None,
    };
    let allowed = allowed && grid.cell(cell).is_some_and(|flags| flags.allows_monster_aggro());
    allowed.then_some(cell)
}

/// Notes `entity` among the monster's attackers with its side: a player's team members on the instance, a
/// companion's owner and the other team member (each it may keep, [`target_cell`]).
///
/// Source: reference server, adding a player or mate target (a character's team members join its targets; a mate
/// brings its owner and the other team member).
fn note_with_team(ctx: &mut Ctx<'_>, key: MonsterKey, entity: Entity, grid: &Grid) {
    let instance = key.instance();
    let owner = match entity {
        Entity::Player(player) => Some(player),
        Entity::Mate(mate) => ctx.mate(mate).map(game_api::Mate::owner),
        _ => None,
    };
    let _ = ctx.note_attacker(key, entity);
    let Some(owner) = owner else {
        return;
    };
    let mut side = [None::<Entity>; 3];
    side[0] = Some(Entity::Player(owner));
    if let Some(companions) = ctx.player(owner).and_then(game_api::Player::companions) {
        for (slot, mate) in side
            .iter_mut()
            .skip(1)
            .zip(companions.team_members().filter_map(game_api::Companion::mate))
        {
            *slot = Some(Entity::Mate(mate));
        }
    }
    for other in side.into_iter().flatten() {
        if other != entity && target_cell(ctx, instance, other, grid).is_some() {
            let _ = ctx.note_attacker(key, other);
        }
    }
}

/// The player a hostile monster at `from` notices: the nearest within its notice zone (by [`distance`]; the first
/// found among equals), with its cell.
///
/// Source: reference server, hostile target finding (characters in range, alive, visible, not on a cell without monster
/// aggro, the nearest first).
fn notice(
    ctx: &Ctx<'_>,
    instance: MapInstanceId,
    from: CellPos,
    range: u16,
    grid: &Grid,
) -> Option<(PlayerKey, CellPos)> {
    let mut best: Option<(u32, PlayerKey, CellPos)> = None;
    ctx.for_each_within(instance, from, range, EntityKinds::PLAYERS, |entity, at| {
        let Entity::Player(key) = entity else {
            return;
        };
        if !in_zone(from, at, range) || target_cell(ctx, instance, entity, grid).is_none() {
            return;
        }
        let d = distance(from, at);
        if best.is_none_or(|(nearest, _, _)| d < nearest) {
            best = Some((d, key, at));
        }
    });
    best.map(|(_, key, at)| (key, at))
}

/// How a walk went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Walked {
    /// It stands on another cell.
    Moved,
    /// It could not move.
    Stayed,
    /// The tick's searches are spent: think again at the next tick.
    Deferred,
}

/// One step batch of a monster toward `goal` at `speed` (a chase keeps its route while `goal` stays within
/// [`REPLAN_SLACK`] of its end; `fresh` searches again in any case). A batch that would end on `avoid` (its target's
/// cell) ends on a random neighbour one allowed step from it instead (the path's rules: no corner cutting). Sends `mv` to the instance.
///
/// Source: plan (D86: route kept, re-plan after 2 cells, a straight step when no path); reference server, monster
/// movement (a batch of steps along the path, `mv` with the speed, a random free neighbour of the target instead of
/// its own cell).
#[allow(clippy::too_many_arguments)]
fn walk_toward(
    ctx: &mut Ctx<'_>,
    key: MonsterKey,
    grid: &Grid,
    goal: CellPos,
    speed: u8,
    steps: u8,
    fresh: bool,
    avoid: Option<CellPos>,
) -> Walked {
    let Some(monster) = ctx.monster(key).copied() else {
        return Walked::Stayed;
    };
    let from = monster.cell();
    let mut route = monster.route;
    let stale = route.is_empty() || route.goal().x.abs_diff(goal.x).max(route.goal().y.abs_diff(goal.y)) > REPLAN_SLACK;
    let mut to = from;
    if fresh || stale {
        match ctx.search_path::<Reads>(key.instance(), from, goal) {
            Search::Found(found) => route = found,
            Search::NotFound => {
                route = Route::NONE;
                to = straight_step(grid, from, goal).unwrap_or(from);
            }
            Search::Deferred => return Walked::Deferred,
        }
    }
    if to == from {
        to = walk(&mut route, grid, from, steps);
    }
    if let Some(avoid) = avoid.filter(|&cell| cell == to) {
        to = free_neighbour(ctx, grid, avoid).unwrap_or(from);
        route = Route::NONE;
    }
    if let Some(monster) = ctx.monster_mut(key) {
        monster.route = route;
    }
    if to == from || held(ctx, key, StateFlag::CannotMove) || ctx.move_monster(key, to).is_err() {
        return Walked::Stayed;
    }
    let packet = Moved {
        entity: EntityRef::monster(monster.client_id().get()),
        x: to.x,
        y: to.y,
        speed,
    };
    ctx.broadcast(Audience::Instance(key.instance()), &packet);
    Walked::Moved
}

/// A random neighbour of `cell` one allowed step away from it (the path's rules, D86: walkable, no corner cutting),
/// drawn among them.
fn free_neighbour(ctx: &mut Ctx<'_>, grid: &Grid, cell: CellPos) -> Option<CellPos> {
    let count = neighbours(grid, cell).count() as u64;
    if count == 0 {
        return None;
    }
    let pick = ctx.rng().below(count);
    neighbours(grid, cell).nth(usize::try_from(pick).ok()?)
}

/// A cell an idle walker at `spawn` goes to: up to `radius` cells away on each axis (each axis's reach drawn first),
/// walkable, with monster aggro allowed, and the straight lines from `spawn` along both axes open.
///
/// Source: reference server, a map's free position around a point (reaches `RandomNumber(0, 5)`, the cell drawn in
/// the box, refused when the row or column walked from the point crosses a blocked cell) and the walk around (refused
/// on a blocked cell or one without monster aggro).
fn wander_cell(ctx: &mut Ctx<'_>, grid: &Grid, spawn: CellPos, radius: u8) -> Option<CellPos> {
    let reach_x = i64::try_from(ctx.rng().below(u64::from(radius) + 1)).unwrap_or(0);
    let reach_y = i64::try_from(ctx.rng().below(u64::from(radius) + 1)).unwrap_or(0);
    let mut draw = |center: u16, reach: i64| {
        let span = u64::try_from(2 * reach).unwrap_or(0);
        i64::from(center) - reach + i64::try_from(ctx.rng().below(span + 1)).unwrap_or(0)
    };
    let x = u16::try_from(draw(spawn.x, reach_x)).ok()?;
    let y = u16::try_from(draw(spawn.y, reach_y)).ok()?;
    let cell = CellPos::new(x, y);
    let open_row = (x.min(spawn.x)..=x.max(spawn.x)).all(|cx| grid.is_walkable(CellPos::new(cx, spawn.y)));
    let open_column = (y.min(spawn.y)..=y.max(spawn.y)).all(|cy| grid.is_walkable(CellPos::new(spawn.x, cy)));
    let allowed = grid
        .cell(cell)
        .is_some_and(|flags| flags.is_walkable() && flags.allows_monster_aggro());
    (open_row && open_column && allowed).then_some(cell)
}

/// One think of a monster (see the module documentation).
fn think(ctx: &mut Ctx<'_>, key: MonsterKey, ai: &AiConstants) {
    let instance = key.instance();
    let Some(monster) = ctx.monster(key).copied() else {
        return;
    };
    let now = ctx.now();
    // A monster casting stands still until its cast lands (combat lands it and clears it): a hit during the cast (which
    // brings the think forward) neither moves it nor starts another attack (`ai.md` §4).
    if let Some(cast) = monster.cast {
        set(ctx, key, |m| m.next_think = cast.ends().max(now.plus_millis(100)));
        return;
    }
    let Some(grid) = grid(ctx, instance) else {
        return;
    };
    let Some(def) = ctx.view::<Reads>().monster(monster.vnum) else {
        return;
    };
    let kind = Kind::of(def);
    let mut state = monster.ai;

    // An engaged monster follows the nearest attacker it may still keep; with none left, its attention ended and it
    // goes home.
    if let Some(current) = state.target() {
        match follow(ctx, key, monster.cell(), grid, ai) {
            Some((target, until)) => {
                state = match state {
                    AiState::Attacking { .. } if target == current => AiState::Attacking { target, until },
                    _ => AiState::Chasing { target, until },
                };
                if target != current {
                    set(ctx, key, |m| m.route = Route::NONE);
                }
            }
            None => {
                state = AiState::Returning { blocked: 0 };
                ctx.forget_attackers(key);
                set(ctx, key, |m| m.route = Route::NONE);
            }
        }
    }
    // An idle or returning hostile monster looks around.
    if kind.hostile
        && matches!(state, AiState::Idle | AiState::Returning { .. })
        && let Some((player, _)) = notice(ctx, instance, monster.cell(), kind.notice_range, grid)
    {
        let returning = matches!(state, AiState::Returning { .. });
        note_with_team(ctx, key, Entity::Player(player), grid);
        state = AiState::Chasing {
            target: Entity::Player(player),
            until: now.plus_millis(u64::from(ai.attention_ms)),
        };
        set(ctx, key, |m| m.route = Route::NONE);
        // The noticed player sees the mark over the monster, unless its race is fixed or other, or it was on its way
        // home. Source: reference server, aggro logic (the "targeted" effect, 5000, to the player; none for the races
        // Other and Fixed, nor while returning to its first position).
        if !kind.unmarked && !returning {
            let mark = EntityEffect {
                entity: EntityRef::monster(monster.client_id().get()),
                effect: EntityEffect::NOTICED,
            };
            ctx.send(player, &mark);
        }
    }
    let walks = monster.moves && kind.walks;
    let next = match state {
        AiState::Idle => {
            set(ctx, key, |m| m.ai = AiState::Idle);
            if walks
                && ctx.rng().below(100) < WANDER_PERCENT
                && let Some(cell) = wander_cell(ctx, grid, monster.spawn_cell, ai.wander_radius)
                && walk_toward(ctx, key, grid, cell, kind.speed, batch(kind.speed, ai), true, None) == Walked::Deferred
            {
                return;
            }
            u64::from(ai.idle_think_ms)
        }
        AiState::Returning { blocked } => {
            let (state, deferred) = go_home(ctx, key, grid, blocked, walks, &kind, ai);
            set(ctx, key, |m| m.ai = state);
            if deferred {
                return;
            }
            u64::from(ai.idle_think_ms)
        }
        AiState::Chasing { target, until } | AiState::Attacking { target, until } => {
            match engage(ctx, key, grid, target, until, walks, &kind, def, ai) {
                Some(wait) => wait,
                None => return,
            }
        }
    };
    set(ctx, key, |m| m.next_think = now.plus_millis(next));
}

/// The attacker an engaged monster follows now: the nearest of its attackers it may still keep (on its instance,
/// visible, on a cell with monster aggro, its attention not run out: last seen at most `attention_ms` ago), the first
/// listed among equals; the others it may no longer keep are forgotten. With the target, when the monster's
/// attention runs out (the latest of its attackers'). `None` when none is left.
///
/// Source: reference server, a monster's targets (every attacker kept, those gone or dead removed, the nearest of the
/// rest followed at each update, the attention running out ends the chase when no target is left); `ai.md` §3.
/// The reference server's distance checks (twice and three times the notice range) apply only to an attention set
/// more than 15 s ahead, which it never sets: none here.
fn follow(
    ctx: &mut Ctx<'_>,
    key: MonsterKey,
    from: CellPos,
    grid: &Grid,
    ai: &AiConstants,
) -> Option<(Entity, GameTime)> {
    let (instance, now) = (key.instance(), ctx.now());
    let attention = u64::from(ai.attention_ms);
    let mut keep = [false; ATTACKERS];
    let mut best: Option<(u32, Entity)> = None;
    let mut until = now;
    for (index, attacker) in ctx.attackers(key).iter().enumerate() {
        let ends = attacker.last.plus_millis(attention);
        let Some(at) = target_cell(ctx, instance, attacker.entity, grid).filter(|_| now <= ends) else {
            continue;
        };
        if let Some(slot) = keep.get_mut(index) {
            *slot = true;
        }
        until = until.max(ends);
        let d = distance(from, at);
        if best.is_none_or(|(nearest, _)| d < nearest) {
            best = Some((d, attacker.entity));
        }
    }
    let mut index = 0;
    ctx.retain_attackers(key, |_| {
        let kept = keep.get(index).copied().unwrap_or(false);
        index += 1;
        kept
    });
    best.map(|(_, target)| (target, until))
}

/// Changes a monster's row.
fn set(ctx: &mut Ctx<'_>, key: MonsterKey, change: impl FnOnce(&mut game_api::Monster)) {
    if let Some(monster) = ctx.monster_mut(key) {
        change(monster);
    }
}

/// A returning monster's batch toward its spawn cell: its new state, and whether the tick's searches were spent.
///
/// Source: plan ("Returning": give up after the blocked steps and stand there); reference server, the move to the first
/// position (×1.5 speed, a batch that leaves it where it was counts, past five it no longer moves; home, it is idle).
fn go_home(
    ctx: &mut Ctx<'_>,
    key: MonsterKey,
    grid: &Grid,
    blocked: u8,
    walks: bool,
    kind: &Kind,
    ai: &AiConstants,
) -> (AiState, bool) {
    let Some(monster) = ctx.monster(key).copied() else {
        return (AiState::Idle, false);
    };
    if !walks || monster.cell() == monster.spawn_cell {
        return (AiState::Idle, false);
    }
    if blocked > ai.return_blocked_steps {
        // Given up: it stands where it is until something engages it.
        return (AiState::Returning { blocked }, false);
    }
    let speed = chase_speed(kind.speed, ai);
    match walk_toward(ctx, key, grid, monster.spawn_cell, speed, batch(speed, ai), false, None) {
        Walked::Deferred => (AiState::Returning { blocked }, true),
        Walked::Stayed => (
            AiState::Returning {
                blocked: blocked.saturating_add(1),
            },
            false,
        ),
        Walked::Moved => {
            let home = ctx.monster(key).is_some_and(|m| m.cell() == m.spawn_cell);
            (
                if home {
                    AiState::Idle
                } else {
                    AiState::Returning { blocked: 0 }
                },
                false,
            )
        }
    }
}

/// A think of an engaged monster: out of reach a step batch toward the target, in reach an attack when its rhythm
/// allows. The milliseconds to its next think; `None` when it must think again at the next tick (searches spent).
///
/// Source: reference server, monster fight (a skill drawn among its own and used by its chance, else the basic attack;
/// out of the chosen attack's range it approaches and thinks again a second later; in range its attention is
/// refreshed; the attack waits for its rhythm, `(2 + cast + 2 × cooldown) × 100` ms, at least 800; a draw against
/// `basic_hit_chance × 20` % decides whether it attacks now or 200 ms later; sharing its cell with another monster it
/// steps toward its target 60 % of the time; after an attack it thinks again when the cast is over,
/// `max(200, (2 + cast) × 100) + cast × 100` ms).
#[allow(clippy::too_many_arguments)]
fn engage(
    ctx: &mut Ctx<'_>,
    key: MonsterKey,
    grid: &Grid,
    target: Entity,
    until: GameTime,
    walks: bool,
    kind: &Kind,
    def: &MonsterDef,
    ai: &AiConstants,
) -> Option<u64> {
    let now = ctx.now();
    let instance = key.instance();
    let monster = ctx.monster(key).copied()?;
    let Some(at) = target_cell(ctx, instance, target, grid) else {
        return Some(u64::from(ai.reposition_ms));
    };
    let chosen = choose_skill(ctx, def, &monster);
    let basic = Reach::Cells(u16::from(kind.range));
    let (skill, reach) = chosen.map_or((None, basic), |(skill, reach)| (Some(skill), reach));
    let speed = chase_speed(kind.speed, ai);
    let steps = batch(speed, ai);
    if !reach.holds(distance(monster.cell(), at)) {
        set(ctx, key, |m| m.ai = AiState::Chasing { target, until });
        if walks && walk_toward(ctx, key, grid, at, speed, steps, false, Some(at)) == Walked::Deferred {
            return None;
        }
        return Some(u64::from(ai.chase_think_ms));
    }
    // In reach: the target's attention is refreshed (it stays on the list as seen now).
    let _ = ctx.note_attacker(key, target);
    let until = until.max(now.plus_millis(u64::from(ai.attention_ms)));
    set(ctx, key, |m| m.ai = AiState::Attacking { target, until });
    if now < monster.next_attack {
        let wait = monster.next_attack.millis_since(now);
        return Some(wait.min(u64::from(ai.reposition_ms)));
    }
    if kind.hit_chance == 0 || ctx.rng().below(100) >= kind.hit_chance * 20 {
        return Some(u64::from(ai.reposition_ms));
    }
    if held(ctx, key, StateFlag::CannotAttack) {
        return Some(u64::from(ai.reposition_ms));
    }
    let mut shared = false;
    ctx.for_each_within(instance, monster.cell(), 0, EntityKinds::MONSTERS, |entity, _| {
        shared |= entity != Entity::Monster(key);
    });
    if shared && walks && ctx.rng().below(100) < DESTACK_PERCENT {
        if walk_toward(ctx, key, grid, at, speed, steps, false, Some(at)) == Walked::Deferred {
            return None;
        }
        return Some(u64::from(ai.chase_think_ms));
    }
    let (rhythm, cast) = attack_times(kind.cast_tenths, kind.cooldown_tenths);
    set(ctx, key, |m| m.next_attack = now.plus_millis(rhythm));
    ctx.emit(Event::MonsterAttacks {
        monster: key,
        target,
        skill,
    });
    Some(cast)
}

/// An attack's rhythm and the wait until the next think, in milliseconds, from the basic attack's cast time and
/// cooldown in tenths: `max(800, (2 + cast + 2 × cooldown) × 100)` and `max(200, (2 + cast) × 100) + cast × 100`.
/// Content validation keeps both inputs small (`format.md` §5); the arithmetic saturates all the same.
///
/// Source: reference server, monster fight (`tickToAdd`, `castTick`).
#[must_use]
pub fn attack_times(cast_tenths: u64, cooldown_tenths: u64) -> (u64, u64) {
    let tenths = |n: u64| n.saturating_mul(TENTH_MS);
    let rhythm = tenths(
        2u64.saturating_add(cast_tenths)
            .saturating_add(cooldown_tenths.saturating_mul(2)),
    );
    let cast = tenths(2u64.saturating_add(cast_tenths))
        .max(MIN_CAST_MS)
        .saturating_add(tenths(cast_tenths));
    (rhythm.max(MIN_ATTACK_MS), cast)
}

/// How far a monster may stand from its target to use an attack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Within this reference distance ([`distance`]).
    Cells(u16),
    /// From anywhere: the skill is cast in place (a buff on itself, an area around itself of range 0, a buff for its
    /// allies), so the monster never walks for it.
    Anywhere,
}

impl Reach {
    /// Whether a target `d` away is in reach.
    #[must_use]
    pub const fn holds(self, d: u32) -> bool {
        match self {
            Self::Cells(cells) => d <= cells as u32,
            Self::Anywhere => true,
        }
    }
}

/// A skill's reach for a monster, by its target, hit and affected kinds: its area when it has no range or is aimed
/// at its user (an area around the monster), else its range; from anywhere when it is aimed at its user and hits only
/// the user (a buff on itself), or hits enemies in an area of range 0 around it, or buffs allies.
///
/// Source: reference server, monster fight's effective range (`range == 0 || target == self ? area : range`, then
/// `target == self && (hit == target only || hit == enemies in area && range == 0)` → the largest range; a skill for
/// allies' buffs never walks).
#[must_use]
pub fn skill_reach(skill: &SkillDef) -> Reach {
    reach_of(skill.target, skill.hit, skill.affects, skill.range, skill.area)
}

/// [`skill_reach`] of a skill's kinds, range and area.
#[must_use]
pub fn reach_of(target: SkillTarget, hit: SkillHit, affects: SkillAffects, range: u8, area: u16) -> Reach {
    let user = target == SkillTarget::User;
    let in_place = user && (hit == SkillHit::TargetOnly || (hit == SkillHit::EnemiesInArea && range == 0));
    if in_place || affects == SkillAffects::BuffForAllies {
        return Reach::Anywhere;
    }
    if range == 0 || user {
        Reach::Cells(area)
    } else {
        Reach::Cells(u16::from(range))
    }
}

/// The skill a monster attacks with, and its reach: one of the skills it can use now drawn evenly, used when a draw
/// falls under its chance; `None` (its basic attack) otherwise or when it can use none. A skill it can use is in the
/// version, costs at most the monster's MP, and its skills' cooldown is over (`skills_ready`): the AI reads that
/// readiness, combat owns the cooldown and the MP (`ai.md` question 4). So a monster whose skills wait chases to its
/// basic attack's reach, not to a skill's it cannot use.
///
/// Source: reference server, monster fight (`monsterSkills[RandomNumber(0, count)]`, then `RandomNumber() < Rate`);
/// the draw among usable skills is ours (`ai.md` §4: the reference server's draw falls back to the basic attack after
/// the range check, which here would leave the monster standing out of its basic attack's reach).
fn choose_skill(ctx: &mut Ctx<'_>, def: &MonsterDef, monster: &game_api::Monster) -> Option<(SkillVnum, Reach)> {
    if def.skills.is_empty() || monster.skills_ready > ctx.now() {
        return None;
    }
    let view = ctx.view::<Reads>();
    let usable = |skill: SkillVnum| -> Option<Reach> {
        view.skill(skill)
            .filter(|found| monster.mp >= u32::from(found.mp_cost))
            .map(skill_reach)
    };
    let count = def.skills.iter().filter(|drawn| usable(drawn.skill).is_some()).count();
    if count == 0 {
        return None;
    }
    let index = usize::try_from(ctx.rng().below(count as u64)).unwrap_or(0);
    let drawn = def
        .skills
        .iter()
        .filter(|drawn| usable(drawn.skill).is_some())
        .nth(index)?;
    let reach = usable(drawn.skill)?;
    let used = ctx.rng().below(100) < u64::from(drawn.chance);
    used.then_some((drawn.skill, reach))
}

/// On [`Event::Damaged`] of a monster by a player or a companion it may target: the attacker joins its attackers (or
/// is seen again now) with its side (a player's team members, a companion's owner and other team member:
/// [`note_with_team`]), its attention runs `attention_ms` from now, and it thinks at the next tick, where it follows
/// the nearest of its attackers. A monster that was not engaged turns to the attacker (a passive one too).
///
/// Source: reference server, a monster's target refresh on attack (the attacker joins its targets, its attention is
/// set 15 s ahead, it thinks sooner, the nearest of its targets is the one it follows); plan ("every monster adds
/// whoever hits it to its target list"); `ai.md` §3.
pub fn damaged(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::Damaged {
        target: Entity::Monster(key),
        attacker,
        ..
    } = *event
    else {
        return;
    };
    let instance = key.instance();
    let attention = u64::from(ctx.view::<Reads>().progression().ai().attention_ms);
    let Some(grid) = grid(ctx, instance) else {
        return;
    };
    // A monster gone refuses the note.
    if target_cell(ctx, instance, attacker, grid).is_none() || ctx.note_attacker(key, attacker).is_err() {
        return;
    }
    note_with_team(ctx, key, attacker, grid);
    let now = ctx.now();
    let until = now.plus_millis(attention);
    set(ctx, key, |m| {
        m.ai = match m.ai {
            AiState::Chasing { target, until: was } => AiState::Chasing {
                target,
                until: was.max(until),
            },
            AiState::Attacking { target, until: was } => AiState::Attacking {
                target,
                until: was.max(until),
            },
            AiState::Idle | AiState::Returning { .. } => {
                m.route = Route::NONE;
                AiState::Chasing {
                    target: attacker,
                    until,
                }
            }
        };
        m.next_think = m.next_think.min(now);
    });
}

/// One think of an NPC that moves: it wanders around its spawn as an idle monster does.
///
/// Source: reference server, NPC update (the same walk around as monsters, 60 % of its thinks, every second).
fn think_npc(ctx: &mut Ctx<'_>, key: NpcKey, ai: &AiConstants) {
    let instance = key.instance();
    let Some(npc) = ctx.npc(key).copied() else {
        return;
    };
    let Some(grid) = grid(ctx, instance) else {
        return;
    };
    let Some(def) = ctx.view::<Reads>().monster(npc.vnum) else {
        return;
    };
    let kind = Kind::of(def);
    let now = ctx.now();
    if kind.walks
        && ctx.rng().below(100) < WANDER_PERCENT
        && let Some(goal) = wander_cell(ctx, grid, npc.spawn_cell, ai.wander_radius)
    {
        let from = npc.cell();
        let to = match ctx.search_path::<Reads>(instance, from, goal) {
            Search::Found(mut route) => walk(&mut route, grid, from, batch(kind.speed, ai)),
            Search::NotFound => straight_step(grid, from, goal).unwrap_or(from),
            Search::Deferred => return,
        };
        if to != from && ctx.move_npc(key, to).is_ok() {
            let packet = Moved {
                entity: EntityRef::npc(npc.client_id().get()),
                x: to.x,
                y: to.y,
                speed: kind.speed,
            };
            ctx.broadcast(Audience::Instance(instance), &packet);
        }
    }
    if let Some(npc) = ctx.npc_mut(key) {
        npc.next_think = now.plus_millis(u64::from(ai.idle_think_ms));
    }
}

/// On [`Event::JoinedMap`] of the first player of an instance (it was warm, or just opened): every monster and moving
/// NPC whose think fell due while nothing ticked draws its next think within one idle think, so they do not all
/// think in the same tick, and stay in step, from then on. One whose think is still ahead keeps it.
///
/// Source: reference server, a map's wake-up (each monster's `NextTick = now + RandomNumber(1000)` when its map ticks
/// again); council P5A.
pub fn woke(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::JoinedMap { player } = *event else {
        return;
    };
    let Some(instance) = ctx.player(player).and_then(game_api::Player::instance) else {
        return;
    };
    // The first player: the instance turned active with this join.
    if ctx.world().instance(instance).map(|map| map.players().len()) != Some(1) {
        return;
    }
    let idle = u64::from(ctx.view::<Reads>().progression().ai().idle_think_ms);
    if idle == 0 {
        return;
    }
    let now = ctx.now();
    let mut after = None;
    while let Some((key, monster)) = ctx.world().next_monster(instance, after) {
        after = Some(key);
        if monster.next_think <= now {
            let at = now.plus_millis(ctx.rng().below(idle));
            set(ctx, key, |m| m.next_think = at);
        }
    }
    let mut after = None;
    while let Some((key, npc)) = ctx.world().next_npc(instance, after) {
        after = Some(key);
        if npc.moves && npc.next_think <= now {
            let at = now.plus_millis(ctx.rng().below(idle));
            if let Some(npc) = ctx.npc_mut(key) {
                npc.next_think = at;
            }
        }
    }
}

/// Spreads a new monster's or NPC's first think over one idle think, so a map's monsters do not all think in the same
/// tick.
///
/// Source: reference server, monster respawn and map wake-up (`NextTick = now + RandomNumber(1000)`).
pub fn first_think(ctx: &mut Ctx<'_>, entity: Entity) {
    // An NPC that stands never thinks: no draw for it.
    if let Entity::Npc(key) = entity
        && !ctx.npc(key).is_some_and(|npc| npc.moves)
    {
        return;
    }
    let idle = u64::from(ctx.view::<Reads>().progression().ai().idle_think_ms);
    let at = ctx.now().plus_millis(ctx.rng().below(idle));
    match entity {
        Entity::Monster(key) => set(ctx, key, |m| m.next_think = at),
        Entity::Npc(key) => {
            if let Some(npc) = ctx.npc_mut(key) {
                npc.next_think = at;
            }
        }
        Entity::Player(_) | Entity::Ground(_) | Entity::Mate(_) => {}
    }
}

/// Whether a state of a monster's buffs holds (`docs/spec/combat/buffs.md` §3): one that cannot move stays where it
/// is, one that cannot attack waits.
///
/// Source: reference server, a monster's AI checks that it can move and attack (its effects' states).
fn held(ctx: &Ctx<'_>, key: MonsterKey, flag: StateFlag) -> bool {
    ctx.effects(Entity::Monster(key))
        .is_some_and(|effects| effects.states().contains(flag))
}

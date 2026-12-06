//! Monsters and NPCs coming to life and leaving: an instance's placements when it opens, despawns, respawns on the
//! map tick (`docs/spec/monsters/entities.md` §5).

use crate::Reads;
use crate::listing::{monster_in, npc_in};
use content::{CellPos, SpawnDef};
use game_api::{Audience, Ctx, Entity, Event, MapInstance, MapInstanceId, Monster, NewMonster, NewNpc, landing_cell};
use ids::{MonsterVnum, SpawnId, SpawnKind};
use packets::entity::EntityRef;
use packets::world::EntityOut;
use rules::stats::FIXED_RACE;

/// How many milliseconds a tenth of a second is: respawn times are written in tenths (`monster.dat`).
const TENTH_MS: u64 = 100;

/// Whether a monster that comes to life is shown to the instance at once, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    /// Nobody sees it yet (an instance being opened: the joiner's map join lists it).
    No,
    /// `in` to the instance, with the appearing effect (a respawn, a game master's spawn) unless its race is fixed.
    Appearing,
    /// `in` to the instance without the effect (a reload's replacement).
    Quietly,
}

/// On [`Event::InstanceOpened`]: every placement of the instance's map comes to life on its spawn cell, monsters then
/// NPCs, each in ID order, with the maxima of its kind's sheet. Nobody stands on the instance yet: nothing is sent.
///
/// Source: plan (`docs/plan/phase-5.md`, D82: monsters spawn on the first visitor); reference server, map instance
/// creation (every placement of the map spawns before the first join).
pub fn populate(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::InstanceOpened { instance } = *event else {
        return;
    };
    let Some(map) = ctx.world().instance(instance).map(MapInstance::map) else {
        return;
    };
    let view = ctx.view::<Reads>();
    let Some(spawns) = view.spawns(map) else {
        return;
    };
    for spawn in spawns.all() {
        bring_or_retry(ctx, instance, spawn, Show::No);
    }
}

/// [`bring`], or, when the placement cannot come to life now (no walkable cell of the map, no sheet for its kind, no
/// client ID left), its respawn listed again one idle think later and counted (`World::respawn_retries`): a placement
/// of an open instance always has its living one or a respawn due.
///
/// Source: ours (council P5A): the reference server drops a spawn that fails; the checker of `Spawns` holds every
/// placement to have one or the other.
pub fn bring_or_retry(ctx: &mut Ctx<'_>, instance: MapInstanceId, spawn: &SpawnDef, show: Show) -> Option<Entity> {
    let brought = bring(ctx, instance, spawn, show);
    if brought.is_none() {
        retry(ctx, instance, spawn.id);
    }
    brought
}

/// Lists a placement's respawn again, one idle think from now (the next tick without `[ai]`).
pub fn retry(ctx: &mut Ctx<'_>, instance: MapInstanceId, spawn: SpawnId) {
    let wait = u64::from(ctx.view::<Reads>().progression().ai().idle_think_ms).max(1);
    let due = ctx.now().plus_millis(wait);
    let _ = ctx.retry_respawn(instance, due, spawn);
}

/// Brings a placement to life on `instance`: on its cell, or the nearest walkable one when a reload blocked it
/// (`world::landing_cell`), facing its direction, with full HP and MP. `None` when its definition or its map's grid
/// is gone, or no cell of the map is walkable.
///
/// Source: reference server, monster map join (a blocked spawn cell becomes a random position of the map; ours is the
/// nearest walkable cell, as the players' landing after a reload, so the monster stays where its placement means it).
pub fn bring(ctx: &mut Ctx<'_>, instance: MapInstanceId, spawn: &SpawnDef, show: Show) -> Option<Entity> {
    let map = ctx.world().instance(instance)?.map();
    let grid = ctx.view::<Reads>().grid(map)?;
    let cell = if grid.is_walkable(spawn.cell) {
        spawn.cell
    } else {
        landing_cell(grid, spawn.cell, ctx.rng())?
    };
    let sheet = ctx.monster_sheet::<Reads>(spawn.vnum)?;
    let (hp, mp, fixed) = (sheet.max_hp, sheet.max_mp, sheet.race.race == FIXED_RACE);
    let entity = match spawn.id.kind() {
        SpawnKind::Monster => {
            let new = NewMonster {
                vnum: spawn.vnum,
                spawn: Some(spawn.id),
                cell,
                direction: spawn.dir,
                moves: spawn.moves,
                hp,
                mp,
            };
            Entity::Monster(ctx.spawn_monster(instance, new).ok()?)
        }
        SpawnKind::Npc => {
            let new = NewNpc {
                vnum: spawn.vnum,
                spawn: Some(spawn.id),
                cell,
                direction: spawn.dir,
                moves: spawn.moves,
                hp,
                mp,
            };
            Entity::Npc(ctx.spawn_npc(instance, new).ok()?)
        }
    };
    crate::ai::first_think(ctx, entity);
    show_entity(ctx, entity, show, fixed);
    Some(entity)
}

/// Puts a monster of `vnum` that stands for no placement (a game master's) on `cell` of `instance`, facing `direction`,
/// with full HP and MP, shown with the appearing effect. `None` when the version has no such monster or the cell is
/// not walkable.
pub fn bring_unplaced(
    ctx: &mut Ctx<'_>,
    instance: MapInstanceId,
    vnum: MonsterVnum,
    cell: CellPos,
    moves: bool,
) -> Option<Entity> {
    let sheet = ctx.monster_sheet::<Reads>(vnum)?;
    let (hp, mp, fixed) = (sheet.max_hp, sheet.max_mp, sheet.race.race == FIXED_RACE);
    let new = NewMonster {
        vnum,
        spawn: None,
        cell,
        direction: content::MONSTER_DIR,
        moves,
        hp,
        mp,
    };
    let entity = Entity::Monster(ctx.spawn_monster(instance, new).ok()?);
    crate::ai::first_think(ctx, entity);
    show_entity(ctx, entity, Show::Appearing, fixed);
    Some(entity)
}

/// Sends a new monster's or NPC's `in` to its instance as `show` says.
fn show_entity(ctx: &mut Ctx<'_>, entity: Entity, show: Show, fixed: bool) {
    // The fixed race appears without the effect (reference server, monster respawn: the effect unless its race is
    // fixed).
    let no_effect = match show {
        Show::No => return,
        Show::Appearing => fixed,
        Show::Quietly => true,
    };
    match entity {
        Entity::Monster(key) => {
            let Some(monster) = ctx.monster(key).copied() else {
                return;
            };
            let packet = monster_in(ctx, &monster, no_effect);
            ctx.broadcast(Audience::Instance(key.instance()), &packet);
        }
        Entity::Npc(key) => {
            let Some(npc) = ctx.npc(key).copied() else {
                return;
            };
            let packet = npc_in(ctx, &npc, no_effect);
            ctx.broadcast(Audience::Instance(key.instance()), &packet);
            if let Some(sign) = crate::listing::shop_sign(ctx.view::<Reads>(), &npc) {
                ctx.broadcast(Audience::Instance(key.instance()), &sign);
            }
        }
        Entity::Player(_) | Entity::Ground(_) | Entity::Mate(_) => {}
    }
}

/// Takes a monster off its instance and tells the instance (`out 3 <id>`). The monster taken off.
pub fn take_away(ctx: &mut Ctx<'_>, key: game_api::MonsterKey) -> Option<Monster> {
    let monster = ctx.remove_monster(key)?;
    let out = EntityOut {
        entity: EntityRef::monster(monster.client_id().get()),
    };
    ctx.broadcast(Audience::Instance(key.instance()), &out);
    Some(monster)
}

/// On [`Event::DespawnMonster`]: the monster leaves its instance (`out`); when `respawn` holds and it stands for a
/// placement that still exists on the instance's map, the placement comes back after its respawn time: the
/// placement's own (`respawn`), else its monster's (`ai.respawn_time`), in tenths of a second, read now (a reload of
/// either is read at the next death).
///
/// Source: plan (`docs/plan/phase-5.md`, "Lifecycle"); reference server, monster respawn (due when the time since its
/// death reaches its respawn time, `respawn_time × 100` ms, back on its first cell with full HP and MP).
pub fn despawn(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::DespawnMonster { monster, respawn } = *event else {
        return;
    };
    let instance = monster.instance();
    let Some(gone) = take_away(ctx, monster) else {
        return;
    };
    let Some(spawn) = gone.spawn().filter(|_| respawn) else {
        return;
    };
    if let Some(delay) = respawn_delay_ms(ctx, instance, spawn) {
        let due = ctx.now().plus_millis(delay);
        let _ = ctx.schedule_respawn(instance, due, spawn);
    }
}

/// How long after a death the monster of `spawn` comes back on `instance`, in milliseconds; `None` when the placement
/// no longer stands on the instance's map.
pub fn respawn_delay_ms(ctx: &Ctx<'_>, instance: MapInstanceId, spawn: SpawnId) -> Option<u64> {
    let map = ctx.world().instance(instance)?.map();
    let view = ctx.view::<Reads>();
    let (on, def) = view.spawn(spawn)?;
    if on != map {
        return None;
    }
    let tenths = match def.respawn {
        Some(tenths) => u64::from(tenths),
        None => {
            let monster = view.monster(def.vnum)?;
            let time = monster
                .ai
                .iter()
                .find(|(name, _)| &**name == "respawn_time")
                .map_or(0, |&(_, value)| value);
            u64::try_from(time).unwrap_or(0)
        }
    };
    // Validation keeps `respawn_time` to a day; the product saturates all the same.
    Some(tenths.saturating_mul(TENTH_MS))
}

/// The map tick of an active instance: every respawn due comes back (`in 3` or `in 2` with the effect), in due order,
/// then the AI thinks ([`crate::ai::tick`]). A placement gone from the instance's map since its monster died, or whose
/// monster or NPC lives already (a reload brought it back), is dropped; one that cannot come back now is listed again
/// one idle think later ([`bring_or_retry`]), so a tick takes each due respawn once.
pub fn tick(ctx: &mut Ctx<'_>, instance: MapInstanceId) {
    while let Some(respawn) = ctx.take_due_respawn(instance) {
        let Some(map) = ctx.world().instance(instance).map(MapInstance::map) else {
            return;
        };
        let view = ctx.view::<Reads>();
        let Some((on, spawn)) = view.spawn(respawn.spawn) else {
            continue;
        };
        if on != map || lives(ctx, instance, respawn.spawn) {
            continue;
        }
        // A retry is due after now: this loop does not take it again.
        bring_or_retry(ctx, instance, spawn, Show::Appearing);
    }
    crate::ai::tick(ctx, instance);
}

/// Whether the monster or NPC of `spawn` lives on `instance`.
pub fn lives(ctx: &Ctx<'_>, instance: MapInstanceId, spawn: SpawnId) -> bool {
    let world = ctx.world();
    match spawn.kind() {
        SpawnKind::Monster => world
            .monsters(instance)
            .any(|(_, monster)| monster.spawn() == Some(spawn)),
        SpawnKind::Npc => world.npcs(instance).any(|(_, npc)| npc.spawn() == Some(spawn)),
    }
}

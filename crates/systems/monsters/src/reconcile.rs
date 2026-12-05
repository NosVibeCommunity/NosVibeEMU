//! Reloads of living monsters and NPCs (`docs/spec/content/reload.md` §2, `docs/spec/monsters/entities.md` §7): the
//! `Spawns` and `Monsters` reconcilers and their checkers.

use crate::Reads;
use crate::spawning::{Show, bring, take_away};
use content::{Diff, SpawnDef};
use game_api::{Audience, Ctx, Entity, MapInstance, MapInstanceId, NpcKey, landing_cell};
use ids::{MapId, MonsterVnum, SpawnId};
use packets::entity::EntityRef;
use packets::movement::Teleported;
use packets::world::EntityOut;
use rules::stats::MonsterSheet;

/// After a commit that changed the placements of an instance's map: a placement gone from the map takes its living
/// monster or NPC away (`out`) and its respawn off the list; one added comes to life (`in` with the appearing
/// effect); one whose monster, cell or direction changed has its living one replaced (`out`, then `in` without the
/// effect, a new client ID, full HP); one whose movement changed keeps its living one, which follows the new value. A
/// changed respawn time is read at the next death; a dead monster's respawn brings the placement as it is then.
///
/// Source: plan (`docs/plan/phase-5.md`, "Reload": `Spawns`); the replacement's `out` then `in` as the reference
/// server's despawn and spawn send them.
pub fn reconcile_spawns(ctx: &mut Ctx<'_>, diff: &Diff, instance: MapInstanceId) {
    let Some(map) = ctx.world().instance(instance).map(MapInstance::map) else {
        return;
    };
    let now = ctx.view::<Reads>();
    let Some(before) = ctx.previous_view::<Reads>() else {
        return;
    };
    let changes = diff.spawns();
    let mut ids: Vec<SpawnId> = changes
        .added()
        .iter()
        .chain(changes.removed())
        .chain(changes.changed())
        .copied()
        .collect();
    ids.sort_unstable();
    ids.dedup();
    for id in ids {
        let old = on_map(before.spawn(id), map);
        let new = on_map(now.spawn(id), map);
        let living = living(ctx, instance, id);
        match (old, new) {
            (_, None) => {
                if let Some(living) = living {
                    remove(ctx, living);
                }
                ctx.cancel_respawn(instance, id);
            }
            (None, Some(new)) => {
                if living.is_none() {
                    bring(ctx, instance, new, Show::Appearing);
                }
            }
            (Some(old), Some(new)) => {
                let Some(living) = living else {
                    continue;
                };
                if old.vnum != new.vnum || old.cell != new.cell || old.dir != new.dir {
                    remove(ctx, living);
                    bring(ctx, instance, new, Show::Quietly);
                } else {
                    set_moves(ctx, living, new.moves);
                }
            }
        }
    }
}

/// The placement of a look-up when it stands on `map`.
fn on_map(found: Option<(MapId, &SpawnDef)>, map: MapId) -> Option<&SpawnDef> {
    found.filter(|&(on, _)| on == map).map(|(_, def)| def)
}

/// A living monster or NPC of a placement.
#[derive(Clone, Copy, Debug)]
enum Living {
    Monster(game_api::MonsterKey),
    Npc(NpcKey),
}

/// The living monster or NPC of `spawn` on `instance`.
fn living(ctx: &Ctx<'_>, instance: MapInstanceId, spawn: SpawnId) -> Option<Living> {
    let world = ctx.world();
    world
        .monsters(instance)
        .find(|(_, monster)| monster.spawn() == Some(spawn))
        .map(|(key, _)| Living::Monster(key))
        .or_else(|| {
            world
                .npcs(instance)
                .find(|(_, npc)| npc.spawn() == Some(spawn))
                .map(|(key, _)| Living::Npc(key))
        })
}

/// Takes a living monster or NPC away and tells its instance (`out`).
fn remove(ctx: &mut Ctx<'_>, living: Living) {
    match living {
        Living::Monster(key) => {
            take_away(ctx, key);
        }
        Living::Npc(key) => {
            if let Some(npc) = ctx.remove_npc(key) {
                let out = EntityOut {
                    entity: EntityRef::npc(npc.client_id().get()),
                };
                ctx.broadcast(Audience::Instance(key.instance()), &out);
            }
        }
    }
}

fn set_moves(ctx: &mut Ctx<'_>, living: Living, moves: bool) {
    match living {
        Living::Monster(key) => {
            if let Some(monster) = ctx.monster_mut(key) {
                monster.moves = moves;
            }
        }
        Living::Npc(key) => {
            if let Some(npc) = ctx.npc_mut(key) {
                npc.moves = moves;
            }
        }
    }
}

/// After a commit that changed monster definitions (every open instance): a monster or NPC whose definition is gone is
/// taken away (`out`; a placement cannot name a removed definition, so only a game master's monsters meet this); one
/// whose definition changed keeps its client ID, cell and its share of HP and MP, rescaled to the new maxima (rounded
/// up, so a living monster stays alive). The client draws a monster from its own files by its vnum, and the share it
/// shows does not move: nothing is sent; `st` shows the new numbers at the next selection.
///
/// Source: plan (`docs/plan/phase-5.md`, "Reload": `Monsters`).
pub fn reconcile_monsters(ctx: &mut Ctx<'_>, diff: &Diff, instance: MapInstanceId) {
    let changes = diff.monsters();
    if changes.removed().is_empty() && changes.changed().is_empty() {
        return;
    }
    let Some(before) = ctx.previous_view::<Reads>() else {
        return;
    };
    let old_max = |vnum: MonsterVnum| before.monster(vnum).map(MonsterSheet::of);
    let mut after = None;
    while let Some((key, &monster)) = ctx.world().next_monster(instance, after) {
        after = Some(key);
        if changes.removed().binary_search(&monster.vnum).is_ok() {
            take_away(ctx, key);
            continue;
        }
        if changes.changed().binary_search(&monster.vnum).is_err() {
            continue;
        }
        let (Some(old), Some(new)) = (old_max(monster.vnum), ctx.monster_sheet::<Reads>(monster.vnum).copied()) else {
            continue;
        };
        if let Some(living) = ctx.monster_mut(key) {
            living.hp = rescale(living.hp, old.max_hp, new.max_hp);
            living.mp = rescale(living.mp, old.max_mp, new.max_mp);
        }
    }
    let mut after = None;
    while let Some((key, &npc)) = ctx.world().next_npc(instance, after) {
        after = Some(key);
        if changes.removed().binary_search(&npc.vnum).is_ok() {
            remove(ctx, Living::Npc(key));
            continue;
        }
        if changes.changed().binary_search(&npc.vnum).is_err() {
            continue;
        }
        let (Some(old), Some(new)) = (old_max(npc.vnum), ctx.monster_sheet::<Reads>(npc.vnum).copied()) else {
            continue;
        };
        if let Some(living) = ctx.npc_mut(key) {
            living.hp = rescale(living.hp, old.max_hp, new.max_hp);
            living.mp = rescale(living.mp, old.max_mp, new.max_mp);
        }
    }
}

/// `value` out of `old` as the same share of `new`, rounded up and at most `new`: a share of a maximum of 0 is full.
#[must_use]
pub fn rescale(value: u32, old: u32, new: u32) -> u32 {
    if old == 0 {
        return new;
    }
    let scaled = (u64::from(value) * u64::from(new)).div_ceil(u64::from(old));
    u32::try_from(scaled).unwrap_or(u32::MAX).min(new)
}

/// The placements' checker: on every open instance, each living monster or NPC that stands for a placement stands
/// for one of the instance's map with its definition, once; each placement of the map has its living one or a
/// respawn due (a monster), and no respawn waits for a placement gone from the map.
pub fn check_spawns(ctx: &Ctx<'_>, violations: &mut Vec<String>) {
    let view = ctx.view::<Reads>();
    let world = ctx.world();
    for (instance, open) in world.instances() {
        let map = open.map();
        let mut seen: Vec<SpawnId> = Vec::new();
        let living = world
            .monsters(instance)
            .map(|(_, m)| (m.spawn(), m.vnum, "monster", m.client_id()))
            .chain(
                world
                    .npcs(instance)
                    .map(|(_, n)| (n.spawn(), n.vnum, "NPC", n.client_id())),
            );
        for (spawn, vnum, kind, id) in living {
            let Some(spawn) = spawn else {
                continue;
            };
            match view.spawn(spawn) {
                Some((on, def)) if on == map && def.vnum == vnum => {}
                _ => violations.push(format!(
                    "{kind} {id} of {instance} (map {map}) stands for {spawn}, which the version does not place there \
                     as monster {vnum}"
                )),
            }
            if seen.contains(&spawn) {
                violations.push(format!("{spawn} lives twice on {instance}"));
            }
            seen.push(spawn);
        }
        let due: Vec<SpawnId> = open.respawns().iter().map(|respawn| respawn.spawn).collect();
        for spawn in &due {
            if view.spawn(*spawn).is_none_or(|(on, _)| on != map) {
                violations.push(format!(
                    "{instance} waits to respawn {spawn}, which is not placed on map {map}"
                ));
            }
        }
        for def in view.spawns(map).into_iter().flat_map(content::MapSpawns::all) {
            if !seen.contains(&def.id) && !due.contains(&def.id) {
                violations.push(format!(
                    "{} of map {map} has neither a living one nor a respawn due on {instance}",
                    def.id
                ));
            }
        }
    }
}

/// The definitions' checker: every monster and NPC of every open instance has its definition in the version, and HP
/// and MP within its kind's maxima.
pub fn check_monsters(ctx: &Ctx<'_>, violations: &mut Vec<String>) {
    let view = ctx.view::<Reads>();
    let world = ctx.world();
    for (instance, _) in world.instances() {
        let living = world
            .monsters(instance)
            .map(|(_, m)| (m.vnum, m.hp, m.mp, "monster", m.client_id()))
            .chain(
                world
                    .npcs(instance)
                    .map(|(_, n)| (n.vnum, n.hp, n.mp, "NPC", n.client_id())),
            );
        for (vnum, hp, mp, kind, id) in living {
            let Some(def) = view.monster(vnum) else {
                violations.push(format!(
                    "{kind} {id} of {instance} is monster {vnum}, which the version does not define"
                ));
                continue;
            };
            let sheet = MonsterSheet::of(def);
            if hp > sheet.max_hp || mp > sheet.max_mp {
                violations.push(format!(
                    "{kind} {id} of {instance} has {hp} HP and {mp} MP, above its maxima {} and {}",
                    sheet.max_hp, sheet.max_mp
                ));
            }
        }
    }
}

/// After a commit that changed an instance's map grid: every monster and NPC whose cell is no longer walkable is put on
/// the nearest walkable cell (at most `world::LANDING_RADIUS` steps away, else a random position of the map:
/// `world::landing_cell`), and the instance sees it there (`tp`). The others stay. A monster whose spawn cell is no
/// longer walkable gets a new one the same way (nothing is sent: the client does not know it). A map the version removed keeps its
/// monsters until its instance winds down (its players were sent away: nobody sees them).
///
/// Source: here, as the engine's grid reconciler does for players (`docs/plan/phase-3.md`, D41); `tp` as a teleport
/// on the map sends it.
pub fn reconcile_grid(ctx: &mut Ctx<'_>, _: &Diff, instance: MapInstanceId) {
    let Some(map) = ctx.world().instance(instance).map(MapInstance::map) else {
        return;
    };
    let Some(grid) = ctx.view::<Reads>().grid(map) else {
        return;
    };
    let mut after = None;
    while let Some((key, monster)) = ctx.world().next_monster(instance, after) {
        after = Some(key);
        let (cell, id, home) = (monster.cell(), monster.client_id().get(), monster.spawn_cell);
        if !grid.is_walkable(home)
            && let Some(landing) = landing_cell(grid, home, ctx.rng())
            && let Some(monster) = ctx.monster_mut(key)
        {
            // The cell it returns to moves too, so the AI never walks it back into a wall.
            monster.spawn_cell = landing;
        }
        if grid.is_walkable(cell) {
            continue;
        }
        if let Some(landing) = landing_cell(grid, cell, ctx.rng())
            && ctx.move_monster(key, landing).is_ok()
        {
            teleported(ctx, instance, EntityRef::monster(id), landing);
        }
    }
    let mut after = None;
    while let Some((key, npc)) = ctx.world().next_npc(instance, after) {
        after = Some(key);
        let (cell, id) = (npc.cell(), npc.client_id().get());
        if grid.is_walkable(cell) {
            continue;
        }
        if let Some(landing) = landing_cell(grid, cell, ctx.rng())
            && ctx.move_npc(key, landing).is_ok()
        {
            teleported(ctx, instance, EntityRef::npc(id), landing);
        }
    }
}

/// `tp` of an entity to its instance.
fn teleported(ctx: &mut Ctx<'_>, instance: MapInstanceId, entity: EntityRef, cell: content::CellPos) {
    let tp = Teleported {
        entity,
        x: cell.x,
        y: cell.y,
        unknown_4: 0,
    };
    ctx.broadcast(Audience::Instance(instance), &tp);
}

/// The grids' checker: every monster and NPC of an instance whose map the version defines stands on a walkable cell,
/// and the spatial index finds each where it stands.
pub fn check_grid(ctx: &Ctx<'_>, violations: &mut Vec<String>) {
    let view = ctx.view::<Reads>();
    let world = ctx.world();
    let mut near = Vec::new();
    for (instance, open) in world.instances() {
        let Some(grid) = view.grid(open.map()) else {
            continue;
        };
        let living = world
            .monsters(instance)
            .map(|(key, m)| (Entity::Monster(key), m.cell()))
            .chain(world.npcs(instance).map(|(key, n)| (Entity::Npc(key), n.cell())));
        for (entity, cell) in living {
            if !grid.is_walkable(cell) {
                violations.push(format!(
                    "{entity} stands on ({}, {}) of map {}, which is not walkable",
                    cell.x,
                    cell.y,
                    open.map()
                ));
            }
            near.clear();
            world.within(instance, cell, 0, game_api::EntityKinds::ALL, &mut near);
            if !near.contains(&entity) {
                violations.push(format!(
                    "the spatial index does not find {entity} on ({}, {})",
                    cell.x, cell.y
                ));
            }
        }
    }
}

//! A skill's pull or push back (`docs/spec/combat/skills.md` §5): the target slides to its new cell (`guri 3`, the
//! push smoke), a pulled monster turns to its puller.

use crate::Reads;
use content::CellPos;
use effects::Movement;
use game_api::path::Route;
use game_api::{Ctx, Entity, Event, MapInstanceId};
use packets::combat::Pushed;
use packets::monsters::EntityEffect;

/// A monster's `behaviour` bit that keeps it from being pushed or pulled.
///
/// Source: reference server, monster behaviour flags ("cannot be pushed", 2048).
pub const CANNOT_BE_PUSHED: i64 = 2048;

/// The smoke the client draws on an entity pushed or pulled.
///
/// Source: reference server, effect "push smoke" (212).
pub const PUSH_SMOKE: u32 = 212;

/// `holder` pulls `target` to `cells` cells from itself, or pushes it back `cells` cells, the client sliding it at
/// `speed`. Nothing for a target dead, gone, on another instance, a monster that cannot be pushed, or one with no
/// cell to go to. A monster pulled by a player or a companion takes it as a target (`eff 3 <id> 5000` when it was
/// not among its attackers yet).
///
/// Source: reference server, the special actions "draws enemies" (40.2: the target within the cells stays, a blocked
/// line cancels; the puller added to a monster's targets with its "targeted" effect; `guri 3`, the push smoke) and
/// "push back" (40.1: the last walkable cell of the line; `guri 3`, the push smoke). The resistance to forced
/// movement is not modelled (`skills.md` question 9).
pub fn carry(ctx: &mut Ctx<'_>, holder: Entity, target: Entity, movement: Movement, cells: u32, speed: i32) {
    if holder == target || !alive(ctx, target) {
        return;
    }
    let (Some(instance), Some(from), Some(to_cell)) = (
        instance_of(ctx, target),
        crate::hit::cell_of(ctx.world(), holder),
        crate::hit::cell_of(ctx.world(), target),
    ) else {
        return;
    };
    if instance_of(ctx, holder) != Some(instance) || !pushable(ctx, target) {
        return;
    }
    let Some(map) = ctx.world().instance(instance).map(game_api::MapInstance::map) else {
        return;
    };
    let Some(grid) = ctx.view::<Reads>().grid(map) else {
        return;
    };
    let walkable = |cell: CellPos| grid.is_walkable(cell);
    let end = match movement {
        Movement::Pull => rules::position::pulled_to(from, to_cell, cells, walkable),
        Movement::PushBack => rules::position::pushed_to(from, to_cell, cells, walkable),
        _ => None,
    };
    let Some(end) = end else {
        return;
    };
    let Some(whom) = crate::entity_ref(ctx.world(), target) else {
        return;
    };
    let audience = game_api::Audience::Instance(instance);
    if movement == Movement::Pull
        && let Entity::Monster(monster) = target
        && matches!(holder, Entity::Player(_) | Entity::Mate(_))
    {
        let known = ctx.attackers(monster).iter().any(|a| a.entity == holder);
        // The monsters system reads `Damaged` for a monster's attention: the puller joins its attackers (no HP lost).
        ctx.emit(Event::Damaged {
            target,
            attacker: holder,
            amount: 0,
        });
        if !known {
            let mark = EntityEffect {
                entity: whom,
                effect: EntityEffect::NOTICED,
            };
            ctx.broadcast(audience, &mark);
        }
    }
    let moved = match target {
        Entity::Monster(key) => {
            let moved = ctx.move_monster(key, end).is_ok();
            // Its walk starts again from where it stands now.
            if let Some(m) = ctx.monster_mut(key).filter(|_| moved) {
                m.route = Route::NONE;
            }
            moved
        }
        Entity::Player(key) => {
            let moved = ctx.move_player(key, end).is_ok();
            // Moved by force, as by a teleport: its last walk and the walking time it owed are forgotten, so neither
            // the walk check's interpolation nor its budget comes back if it lands on that walk's target again
            // (`docs/spec/world/movement.md` §2.7, council R1-10).
            if let Some(p) = ctx.player_mut(key).filter(|_| moved) {
                p.last_walk = None;
                p.walk_owed_ms = 0;
            }
            moved
        }
        Entity::Mate(key) => ctx.move_mate(key, end).is_ok(),
        Entity::Npc(_) | Entity::Ground(_) => false,
    };
    if !moved {
        return;
    }
    ctx.broadcast(audience, &Pushed::new(whom, end.x, end.y, speed));
    let smoke = EntityEffect {
        entity: whom,
        effect: PUSH_SMOKE,
    };
    ctx.broadcast(audience, &smoke);
}

/// Whether `target` lives.
fn alive(ctx: &Ctx<'_>, target: Entity) -> bool {
    match target {
        Entity::Player(key) => ctx
            .player(key)
            .is_some_and(|p| !p.fight.is_dead() && p.location().is_some()),
        Entity::Monster(key) => ctx.monster(key).is_some_and(|m| m.hp > 0),
        Entity::Mate(key) => ctx
            .world()
            .mate_record(key)
            .is_some_and(|(_, record)| record.is_alive()),
        Entity::Npc(_) | Entity::Ground(_) => false,
    }
}

/// Whether `target` may be moved: a monster without the "cannot be pushed" behaviour; a player or a companion.
fn pushable(ctx: &Ctx<'_>, target: Entity) -> bool {
    let Entity::Monster(key) = target else {
        return true;
    };
    ctx.monster(key)
        .and_then(|m| ctx.view::<Reads>().monster(m.vnum))
        .is_some_and(|def| crate::cast::ai_row(def, "behaviour") & CANNOT_BE_PUSHED == 0)
}

/// The instance an entity stands on.
fn instance_of(ctx: &Ctx<'_>, entity: Entity) -> Option<MapInstanceId> {
    match entity {
        Entity::Player(key) => ctx.player(key)?.instance(),
        Entity::Monster(key) => Some(key.instance()),
        Entity::Mate(key) => Some(key.instance()),
        Entity::Npc(_) | Entity::Ground(_) => None,
    }
}

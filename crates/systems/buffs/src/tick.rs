//! The buffs system's map tick (`docs/spec/combat/buffs.md` §3): for every player, buffed monster and buffed mate of an
//! active instance, what fell due — a buff's end, its side effects' start, a periodic effect's tick. No timers: the deadlines
//! are data on the entity ([`game_api::Effects`]), checked here every shard tick (100 ms), so a recording restores
//! them and nothing is left to cancel when a buff or its holder goes. A deadline acts on the first tick at or after it.

use crate::actions::carry_out;
use crate::apply::start_one;
use crate::changed;
use crate::end::{Why, end};
use game_api::{BuffEffect, Ctx, Entity, MapInstanceId, MateKey, MonsterKey, PlayerKey};

/// The most entities of one instance a tick visits without a buffer (any past it wait for the next tick).
pub const ENTITIES_PER_TICK: usize = 256;

/// The most buffs of one entity that end on one tick (the rest end on the next).
pub const ENDS_PER_TICK: usize = 16;

/// The most periodic effects of one entity that act on one tick (the rest act on the next).
pub const TICKS_PER_ENTITY: usize = 16;

/// The most side effects of one card: its side effect slots, each decoded into at most two effects.
const SIDE_EFFECTS: usize = content::CARD_EFFECTS[1] * 2;

/// On every tick of an active instance: each of its players, buffed monsters and buffed mates whose next buff deadline
/// fell due.
pub fn tick(ctx: &mut Ctx<'_>, instance: MapInstanceId) {
    let now = ctx.now();
    let world = ctx.world();
    let Some(map) = world.instance(instance) else {
        return;
    };
    let players = map.players().iter().map(|&key: &PlayerKey| Entity::Player(key));
    let monsters = world
        .buffed_monsters(instance)
        .map(|(key, _): (MonsterKey, _)| Entity::Monster(key));
    let mates = world
        .buffed_mates(instance)
        .map(|(key, _): (MateKey, _)| Entity::Mate(key));
    let any_due = players.chain(monsters).chain(mates).any(|entity| {
        world
            .effects(entity)
            .and_then(game_api::Effects::next_due)
            .is_some_and(|next| next <= now)
    });
    if any_due {
        run_due(ctx, instance, now);
    }
}

#[cold]
fn run_due(ctx: &mut Ctx<'_>, instance: MapInstanceId, now: game_api::GameTime) {
    let mut due = [None::<Entity>; ENTITIES_PER_TICK];
    let mut count = 0;
    let world = ctx.world();
    let Some(map) = world.instance(instance) else {
        return;
    };
    let players = map.players().iter().map(|&key: &PlayerKey| Entity::Player(key));
    let monsters = world
        .buffed_monsters(instance)
        .map(|(key, _): (MonsterKey, _)| Entity::Monster(key));
    let mates = world
        .buffed_mates(instance)
        .map(|(key, _): (MateKey, _)| Entity::Mate(key));
    for entity in players.chain(monsters).chain(mates) {
        let next = world.effects(entity).and_then(game_api::Effects::next_due);
        if next.is_some_and(|next| next <= now)
            && let Some(slot) = due.get_mut(count)
        {
            *slot = Some(entity);
            count += 1;
        }
    }
    for entity in due[..count].iter().copied().flatten() {
        one(ctx, entity);
    }
}

/// What fell due for one entity, in the reference server's order: the buffs that ran out end (the card each names on
/// expiry may follow), side effects start, then each periodic effect due acts.
///
/// Source: reference server, the BCard tick system (expiry first, then the side effects after their delay, then each
/// periodic BCard whose period passed, rolling its chance when it has one).
fn one(ctx: &mut Ctx<'_>, entity: Entity) {
    let now = ctx.now();
    // Bounded: a card that follows another on expiry may run out at once (a chain of cards without time).
    for _ in 0..ENDS_PER_TICK {
        let Some(card) = ctx.effects(entity).and_then(|effects| {
            effects
                .buffs()
                .iter()
                .find(|buff| buff.ends.is_some_and(|ends| ends <= now))
                .map(|buff| buff.card)
        }) else {
            break;
        };
        end(ctx, entity, card, Why::Expired);
    }
    let mut started = false;
    while let Some((card, caster, level)) = ctx.effects(entity).and_then(|effects| {
        effects
            .buffs()
            .iter()
            .find(|buff| buff.side_at.is_some_and(|at| at <= now))
            .map(|buff| (buff.card, buff.caster, buff.level))
    }) {
        // Its side effects that act once when they start (a delayed loss of HP) act now: the buff's copy of them, as
        // it landed (`docs/spec/combat/buffs.md` §1), taken before they turn active.
        let mut once = [None::<BuffEffect>; SIDE_EFFECTS];
        if let Some(effects) = ctx.effects_mut(entity) {
            let waiting = effects
                .effects()
                .iter()
                .filter(|effect| effect.card == card && !effect.active);
            for (slot, effect) in once.iter_mut().zip(waiting) {
                *slot = Some(*effect);
            }
            effects.start_side_effects(card, now);
        }
        for effect in once.into_iter().flatten() {
            start_one(ctx, entity, caster, level, effect.chance, &effect.effect);
        }
        started = true;
    }
    if started {
        changed(ctx, entity);
    }
    let mut indices = [0usize; TICKS_PER_ENTITY];
    let Some(effects) = ctx.effects_mut(entity) else {
        return;
    };
    let count = effects.take_due(now, &mut indices);
    let mut ticks = [None::<(BuffEffect, Option<Entity>)>; TICKS_PER_ENTITY];
    for (slot, &index) in ticks.iter_mut().zip(indices.iter().take(count)) {
        *slot = effects.effects().get(index).map(|effect| {
            let caster = effects.get(effect.card).and_then(|buff| buff.caster);
            (*effect, caster)
        });
    }
    for (effect, caster) in ticks.into_iter().flatten() {
        // Source: reference server, a periodic BCard with a chance acts when a roll below 100 is under it.
        if effect.chance != 0 && crate::roll(ctx) >= i64::from(effect.chance) {
            continue;
        }
        carry_out(ctx, entity, caster, &effect.effect, effect.level);
    }
}

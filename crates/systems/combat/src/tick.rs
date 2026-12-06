//! The combat system's map tick: every deadline of its players' [`game_api::Fight`] that fell due (`skills.md` §5,
//! `death.md` §3, `hits.md` §6), then its monsters' (a cast landing, an MP regeneration: `hits.md` §4). Combat schedules no timer: what is due is read from the players' state, so a
//! recording restores it as data, and nothing is left to cancel when a player dies or leaves. The deadlines land on
//! the tick at or after them (the shard ticks every 100 ms; cast times and cooldowns are in tenths of a second).

use crate::{Reads, cast, death, monster, regen};
use game_api::{Ctx, MapInstanceId, PlayerKey};
use packets::combat::SkillReady;

/// On every tick of an active instance: for each player on it, a cast that is over lands, each cooldown that is over
/// is told (`sr`) and dropped, a regeneration due runs, and a dead player's dialog or forced revival comes. Every
/// player is visited, however many stand on the instance, without a buffer: by its place in the instance's list,
/// read again after each (a revival at another map's save point takes a player out of it; arrivals join at the end).
pub fn tick(ctx: &mut Ctx<'_>, instance: MapInstanceId) {
    let at = |ctx: &Ctx<'_>, index: usize| {
        ctx.world()
            .instance(instance)
            .and_then(|map| map.players().get(index).copied())
    };
    let mut index = 0;
    while let Some(player) = at(ctx, index) {
        one(ctx, player);
        // Still in its place: the next one. Gone: the next one took its place.
        if at(ctx, index) == Some(player) {
            index += 1;
        }
    }
    monsters(ctx, instance);
}

/// Each monster of the instance, in key order: a skill whose cast is over lands, and an MP regeneration due runs
/// ([`monster`]).
fn monsters(ctx: &mut Ctx<'_>, instance: MapInstanceId) {
    let now = ctx.now();
    let mut after = None;
    while let Some((key, m)) = ctx.world().next_monster(instance, after) {
        after = Some(key);
        let cast = m.cast.filter(|cast| cast.ends() <= now);
        let regen_due = m.mp_regen_at() <= now;
        if let Some(cast) = cast {
            if let Some(m) = ctx.monster_mut(key) {
                m.cast = None;
            }
            monster::land(ctx, key, cast);
        }
        if regen_due {
            monster::regenerate_mp(ctx, key);
        }
    }
}

fn one(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let now = ctx.now();
    let Some(p) = ctx.player(player) else {
        return;
    };
    let fight = &p.fight;
    // A cast in progress whose caster a state now holds is cancelled before it can land.
    let held = fight
        .cast
        .and_then(|cast| ctx.view::<Reads>().skill(cast.skill))
        .is_some_and(|def| cast::held(p.stats.sheet.states(), def));
    let cast_due = fight.cast.filter(|cast| !held && cast.ends <= now);
    let cooled = fight.cooldowns.iter().any(|cooldown| cooldown.ready <= now);
    let regen_due = fight.regen_at.is_some_and(|at| at <= now);
    let dead = fight.is_dead();
    if held {
        cast::interrupt(ctx, player);
    }
    if let Some(cast) = cast_due {
        if let Some(p) = ctx.player_mut(player) {
            p.fight.cast = None;
        }
        cast::land(ctx, player, cast.skill, cast.aim);
    }
    if cooled {
        ready(ctx, player);
    }
    if regen_due {
        regen::on_tick(ctx, player);
    }
    if dead {
        death::on_tick(ctx, player);
    }
}

/// `sr` for each cooldown that is over, which goes.
///
/// Source: reference server, the skill reset sent when a skill's cooldown ends.
fn ready(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let now = ctx.now();
    loop {
        let Some(p) = ctx.player_mut(player) else {
            return;
        };
        let Some(index) = p.fight.cooldowns.iter().position(|cooldown| cooldown.ready <= now) else {
            return;
        };
        let cooldown = p.fight.cooldowns.remove(index);
        ctx.send(
            player,
            &SkillReady {
                cast_id: cooldown.cast_id,
            },
        );
    }
}

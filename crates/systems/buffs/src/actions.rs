//! What a buff's effect does when it acts on its own (its start, a periodic tick: `docs/spec/combat/buffs.md` §3):
//! a proc's action turned into the combat and buff systems' events through `rules::procs`. HP and MP change only
//! through combat's paths (plan D95): a heal is `HealRequested`, a loss of HP `DamageRequested` in the caster's name.

use crate::Reads;
use effects::{Effect, EffectKind, Pool};
use game_api::{Ctx, Entity, Event};
use rules::procs::{Order, Pools, Whom, order, points};

/// Carries out `effect` of a buff on `holder`, cast by `caster` at `level`. A proc's action this phase does not carry
/// out (an area, a summon, a special) does nothing, as does any effect that is not a proc (its stat or state is the
/// sheet's while the buff runs). Whether it did something.
pub fn carry_out(ctx: &mut Ctx<'_>, holder: Entity, caster: Option<Entity>, effect: &Effect, level: u8) -> bool {
    let EffectKind::Proc { action, .. } = effect.what else {
        return false;
    };
    let amount = effect.args.amount().map_or(0, |value| value.resolve(u16::from(level)));
    let mut done = false;
    for order in order(action, effect, amount).into_iter().flatten() {
        done |= one(ctx, holder, caster, order, level);
    }
    done
}

fn one(ctx: &mut Ctx<'_>, holder: Entity, caster: Option<Entity>, order: Order, level: u8) -> bool {
    let whom = |to: Whom| match to {
        Whom::Holder => Some(holder),
        Whom::Opponent => caster,
    };
    match order {
        Order::Apply { to, card } => {
            let Some(target) = whom(to) else {
                return false;
            };
            ctx.emit(Event::CardApplied {
                target,
                card,
                caster: Some(holder),
                level,
                while_transformed: false,
                while_companion: false,
            });
            true
        }
        Order::Restore {
            to,
            pool,
            basis,
            amount,
        } => {
            let Some(target) = whom(to) else {
                return false;
            };
            let Some(points) = points(pool, basis, amount, pools(ctx, target)) else {
                return false;
            };
            let size = u32::try_from(points.unsigned_abs()).unwrap_or(u32::MAX);
            match (pool, points > 0) {
                (_, _) if size == 0 => return false,
                (Pool::Hp, true) => ctx.emit(Event::HealRequested {
                    target,
                    hp: size,
                    mp: 0,
                    healer: caster,
                }),
                (Pool::Mp, true) => ctx.emit(Event::HealRequested {
                    target,
                    hp: 0,
                    mp: size,
                    healer: caster,
                }),
                (Pool::Hp, false) => ctx.emit(Event::DamageRequested {
                    target,
                    attacker: caster.filter(|&caster| caster != target),
                    amount: size,
                }),
                // No MP path takes MP outside a skill's cost yet (`buffs.md` question 4).
                (Pool::Mp, false) => return false,
            }
            true
        }
        Order::TurnBack { to } => match whom(to) {
            Some(Entity::Player(player)) => {
                ctx.emit(Event::TurnBackRequested { player });
                true
            }
            _ => false,
        },
        // D115: a buff's tick fills or spends its transformed holder's bar, never below 0.
        Order::Bar { amount, .. } => {
            let Entity::Player(player) = holder else {
                return false;
            };
            let Some(t) = ctx.player_mut(player).and_then(|p| p.specialist.as_deref_mut()) else {
                return false;
            };
            t.bar = t.bar.saturating_add(amount).max(0);
            true
        }
        // A buff's tick moves no one (a pull or push is a skill's, carried by combat).
        Order::Move { .. } => false,
    }
}

/// An entity's points and maxima: a player's from its sheet, a monster's from its kind's.
pub fn pools(ctx: &mut Ctx<'_>, entity: Entity) -> Pools {
    match entity {
        Entity::Player(key) => ctx.player(key).map_or_else(Pools::default, |p| {
            let vitals = p.stats.sheet.vitals();
            Pools {
                hp: p.hp,
                hp_max: u32::try_from(vitals.hp_max).unwrap_or(0),
                mp: p.mp,
                mp_max: u32::try_from(vitals.mp_max).unwrap_or(0),
            }
        }),
        Entity::Monster(key) => {
            let Some((vnum, hp, mp)) = ctx.monster(key).map(|m| (m.vnum, m.hp, m.mp)) else {
                return Pools::default();
            };
            ctx.monster_sheet::<Reads>(vnum)
                .map_or_else(Pools::default, |sheet| Pools {
                    hp,
                    hp_max: sheet.max_hp,
                    mp,
                    mp_max: sheet.max_mp,
                })
        }
        // A mate's maxima come with its sheet (task 6.5); its points are its record's.
        Entity::Mate(key) => ctx
            .world()
            .mate_record(key)
            .map_or_else(Pools::default, |(mate, record)| {
                let vitals = mate.sheet.as_ref().map(|sheet| sheet.vitals());
                Pools {
                    hp: record.hp,
                    hp_max: vitals.map_or(0, |v| u32::try_from(v.hp_max).unwrap_or(0)),
                    mp: record.mp,
                    mp_max: vitals.map_or(0, |v| u32::try_from(v.mp_max).unwrap_or(0)),
                }
            }),
        Entity::Npc(_) | Entity::Ground(_) => Pools::default(),
    }
}

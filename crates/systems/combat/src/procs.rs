//! The actions a hit or a cast fires, carried out (`docs/spec/combat/buffs.md` §6; plan §8.4, D96): the procs of a
//! hit's outcome (`HitOutcome::actions`) and a skill's per-cast effects on its caster, each turned by `rules::procs`
//! into orders, which become events: a card put on someone (`CardApplied`, the buffs system's), HP or MP given
//! (`HealRequested`) or taken (`DamageRequested`). One level of chaining: what an order causes runs as its own event,
//! never inside the hit (catalogue §6.4.2).

use crate::Reads;
use crate::hit::{self, Ranked};
use crate::skills::Upgrades;
use effects::{Action, Activation, CastTarget, EffectKind, Party, Pool};
use game_api::{Ctx, Entity, Event};
use ids::SkillVnum;
use rules::combat::{HitOutcome, Side};
use rules::procs::{Order, Pools, Whom, dragon_damage, is_dragon, order, points, tattoo_card};
use rules::stats::Source;

/// Carries out the actions of a hit of `attacker` on `target`: each fired effect's holder is the attacker (its own
/// effects and the skill's) or the target (its defence effects), the other side its opponent.
/// A ranked partner card skill's ([`Ranked`]) buffs land at its rank, a tattoo's skill's at its tattoo's level.
pub fn after_hit(
    ctx: &mut Ctx<'_>,
    attacker: Entity,
    target: Entity,
    outcome: &HitOutcome,
    skill: Option<SkillVnum>,
    ranked: Option<Ranked>,
) {
    dragon_hit(ctx, attacker, target, outcome, skill);
    for fired in outcome.actions.iter() {
        let (holder, opponent) = match fired.source.side {
            Side::Attacker | Side::Skill => (attacker, target),
            Side::Target => (target, attacker),
        };
        let tattoo = tattoo_level(ctx, holder, fired.source);
        // A skill's per-target action cast on "every target around" lands on this hit's target.
        let action = if fired.source.side == Side::Skill {
            at_target(fired.action)
        } else {
            fired.action
        };
        for order in order(action, &fired.effect, fired.amount).into_iter().flatten() {
            let order = match (order, tattoo) {
                (Order::Apply { to, card }, Some(level)) => Order::Apply {
                    to,
                    card: tattoo_card(card, level),
                },
                (order, _) if fired.source.side == Side::Skill => skill_order(ctx, holder, skill, order, ranked),
                (order, _) => order,
            };
            carry(ctx, holder, Some(opponent), order);
        }
    }
}

/// The dragon blessing's extra hit (council P7B U9): after a skill's hit (not a basic attack: a skill of cast ID 0)
/// that did damage to a target still alive, the attacker's dragon procs that fired (`ExtraHit` of a dragon, each
/// rolled its own chance) give one extra hit for the largest percent among them ([`dragon_damage`], through the damage
/// path: `DamageRequested`), and the breath buff of the blessing that gave it (`[blessing] card` `breath`, on the
/// attacker; the neutral dragon has none).
///
/// Source: reference server, the dragon blessing's hit after a processed hit (`CastId == 0`, no damage or a dead
/// target: nothing; the largest second value; the extra damage dealt, then the breath buff on the caster).
fn dragon_hit(ctx: &mut Ctx<'_>, attacker: Entity, target: Entity, outcome: &HitOutcome, skill: Option<SkillVnum>) {
    // The blessing table, read at every hit (`SpecialistRules`: ReadAtUse), whether a dragon fired or not: one version
    // for the whole hit, and the read the reload probe sees after a commit of the table.
    let cards = ctx.view::<Reads>().specialists().cards();
    let cast = skill
        .and_then(|skill| ctx.view::<Reads>().skill(skill))
        .is_some_and(|def| def.cast_id != 0);
    if !cast || outcome.damage <= 0 || !crate::cast::alive(ctx, target) {
        return;
    }
    let mut best: Option<(i32, Option<ids::CardId>)> = None;
    for fired in outcome.actions.iter() {
        let Action::ExtraHit(hit) = fired.action else {
            continue;
        };
        if fired.source.side == Side::Target || !is_dragon(hit) {
            continue;
        }
        if best.is_some_and(|(percent, _)| fired.amount < percent) {
            continue;
        }
        let breath = buff_card(ctx, attacker, fired.source).and_then(|card| cards.blessing_breath(card));
        let kept = best.and_then(|(_, kept)| kept);
        best = Some((fired.amount, breath.or(kept)));
    }
    let Some((percent, breath)) = best else { return };
    let amount = dragon_damage(outcome.damage, percent);
    if amount == 0 {
        return;
    }
    ctx.emit(Event::DamageRequested {
        target,
        attacker: Some(attacker),
        amount,
    });
    if let Some(card) = breath {
        carry(ctx, attacker, Some(target), Order::Apply { to: Whom::Holder, card });
    }
}

/// The buff card a fired effect of a player's sheet comes from, if it does.
fn buff_card(ctx: &Ctx<'_>, holder: Entity, source: rules::combat::SourceRef) -> Option<ids::CardId> {
    let Entity::Player(key) = holder else {
        return None;
    };
    if source.side == Side::Skill || source.layer != 0 {
        return None;
    }
    match ctx
        .player(key)?
        .stats
        .sheet
        .contributions()
        .get(usize::from(source.index))?
        .source
    {
        Source::Buff { card, .. } => Some(card),
        _ => None,
    }
}

/// A skill's order: a buff a tattoo's skill applies lands at the tattoo's level ([`tattoo_card`]), one of a ranked
/// partner card skill at its rank ([`rank_order`]); any other order as it is.
///
/// Source: reference server, a skill's "causes a card" BCard (the card's number plus the caster's tattoo level of the
/// skill, 0 for any other skill).
fn skill_order(ctx: &Ctx<'_>, holder: Entity, skill: Option<SkillVnum>, order: Order, ranked: Option<Ranked>) -> Order {
    let tattoo = match (holder, skill) {
        (Entity::Player(key), Some(skill)) => ctx.player(key).and_then(|p| {
            p.items()
                .tattoos()
                .iter()
                .flatten()
                .find(|tattoo| tattoo.skill == skill)
                .map(|tattoo| tattoo.level)
        }),
        _ => None,
    };
    match (order, tattoo) {
        (Order::Apply { to, card }, Some(level)) => Order::Apply {
            to,
            card: tattoo_card(card, level),
        },
        (order, _) => rank_order(ctx, order, ranked),
    }
}

/// A ranked partner card skill's order: a buff it applies lands as its ranked card
/// ([`content::Companions::ranked_card`]); any other order as it is.
///
/// Source: reference server, a partner skill's buff BCard (a card from 2000 on + the skill's rank − 1).
fn rank_order(ctx: &Ctx<'_>, order: Order, ranked: Option<Ranked>) -> Order {
    match (order, ranked) {
        (Order::Apply { to, card }, Some(ranked)) => Order::Apply {
            to,
            card: ctx.view::<Reads>().companions().ranked_card(card, ranked.rank),
        },
        (order, _) => order,
    }
}

/// A skill's effect as it acts: its amounts × a ranked skill's scale (rounded down, [`crate::hit::scaled`]).
fn effect_at(effect: &effects::Effect, ranked: Option<Ranked>) -> effects::Effect {
    ranked.map_or(*effect, |ranked| crate::hit::scaled(*effect, ranked.scale))
}

/// The level of the tattoo a fired effect of a player's sheet comes from, if it does (its card is offset by it).
fn tattoo_level(ctx: &Ctx<'_>, holder: Entity, source: rules::combat::SourceRef) -> Option<u8> {
    let Entity::Player(key) = holder else {
        return None;
    };
    if source.side == Side::Skill || source.layer != 0 {
        return None;
    }
    let p = ctx.player(key)?;
    match p.stats.sheet.contributions().get(usize::from(source.index))?.source {
        Source::Tattoo { level, .. } => Some(level),
        _ => None,
    }
}

/// A skill's per-cast effects on its caster, once per use (catalogue §6.4.2: one use, one pass): the procs cast on
/// the caster itself and, for a skill aimed at allies or at its user (no groups yet: the caster is its only ally),
/// those cast on its target. Each rolls its chance.
///
/// A ranked partner card skill's ([`Ranked`]) amounts are scaled and its buffs land at its rank.
///
/// Source: reference server, a skill's BCards on its caster run once when it is cast (self buffs: "causes a card").
pub fn on_cast(ctx: &mut Ctx<'_>, caster: Entity, def: &content::SkillDef, ally: bool, ranked: Option<Ranked>) {
    let level = level_of(ctx, caster);
    let upgrades = Upgrades::of_caster(ctx, caster, def.id);
    for effect in upgrades.slots(def).flat_map(|slot| slot.decoded.effects()) {
        let effect = &effect_at(effect, ranked);
        let Activation::Cast(on) = effect.when else {
            continue;
        };
        let mine = match on {
            CastTarget::Caster => true,
            CastTarget::Target | CastTarget::AllAround | CastTarget::TargetAndCaster => ally,
            CastTarget::Defence | CastTarget::Unknown => false,
        };
        let EffectKind::Proc { chance, action } = effect.what else {
            continue;
        };
        if !mine {
            continue;
        }
        let chance = chance.resolve(u16::from(level));
        if chance < 100 && i64::try_from(ctx.rng().below(100)).unwrap_or(i64::MAX) >= i64::from(chance) {
            continue;
        }
        let amount = effect.args.amount().map_or(0, |value| value.resolve(u16::from(level)));
        for order in order(action, effect, amount).into_iter().flatten() {
            let order = skill_order(ctx, caster, Some(def.id), order, ranked);
            carry(ctx, caster, Some(caster), order);
        }
    }
}

/// A skill's per-target effects (cast on its target, around, or on both) on `target`, for a skill that lands on it
/// without a hit (a debuff, or a buff on a chosen ally): each rolls its chance; the target is the caster's opponent. A
/// ranked partner card skill's ([`Ranked`]) amounts are scaled and its buffs land at its rank.
///
/// Source: reference server, a debuff skill's BCards on each of its targets ("after attack, all targets"); a partner
/// skill's BCards by its rank.
pub fn on_target(ctx: &mut Ctx<'_>, caster: Entity, def: &content::SkillDef, target: Entity, ranked: Option<Ranked>) {
    let level = level_of(ctx, caster);
    let upgrades = Upgrades::of_caster(ctx, caster, def.id);
    for effect in upgrades.slots(def).flat_map(|slot| slot.decoded.effects()) {
        let effect = &effect_at(effect, ranked);
        let Activation::Cast(CastTarget::Target | CastTarget::AllAround | CastTarget::TargetAndCaster) = effect.when
        else {
            continue;
        };
        let EffectKind::Proc { chance, action } = effect.what else {
            continue;
        };
        let chance = chance.resolve(u16::from(level));
        if chance < 100 && i64::try_from(ctx.rng().below(100)).unwrap_or(i64::MAX) >= i64::from(chance) {
            continue;
        }
        let amount = effect.args.amount().map_or(0, |value| value.resolve(u16::from(level)));
        for order in order(at_target(action), effect, amount).into_iter().flatten() {
            let order = skill_order(ctx, caster, Some(def.id), order, ranked);
            carry(ctx, caster, Some(target), order);
        }
    }
}

/// A skill's action cast on "every target around" (cast type 3) lands on each target the skill reaches: the
/// opponent of each hit or debuff.
///
/// Source: reference server, a skill's BCards of cast type 3 run on each of its targets (council P5B W13).
const fn at_target(action: Action) -> Action {
    match action {
        Action::ApplyCard(Party::Around) => Action::ApplyCard(Party::Opponent),
        Action::Restore(pool, basis, Party::Around) => Action::Restore(pool, basis, Party::Opponent),
        other => other,
    }
}

/// One order of `holder`'s effect, fired outside a hit (a trigger on an event: `crate::mate::fire`).
pub(crate) fn carry_order(ctx: &mut Ctx<'_>, holder: Entity, opponent: Option<Entity>, order: Order) {
    carry(ctx, holder, opponent, order);
}

/// One order of `holder`'s effect: on itself or its opponent.
fn carry(ctx: &mut Ctx<'_>, holder: Entity, opponent: Option<Entity>, order: Order) {
    let whom = |to: Whom| match to {
        Whom::Holder => Some(holder),
        Whom::Opponent => opponent,
    };
    match order {
        Order::Apply { to, card } => {
            let Some(target) = whom(to) else {
                return;
            };
            let level = level_of(ctx, holder);
            ctx.emit(Event::CardApplied {
                target,
                card,
                caster: Some(holder),
                level,
                while_transformed: false,
                while_companion: false,
            });
        }
        Order::TurnBack { to } => {
            if let Some(Entity::Player(player)) = whom(to) {
                ctx.emit(Event::TurnBackRequested { player });
            }
        }
        Order::Bar { amount, .. } => {
            // D115: the bar of a transformed player, never below 0 (its maximum per card is not in the content yet:
            // `docs/spec/specialists/skills.md` question 3).
            if let Entity::Player(player) = holder
                && let Some(t) = ctx.player_mut(player).and_then(|p| p.specialist.as_deref_mut())
            {
                t.bar = t.bar.saturating_add(amount).max(0);
            }
        }
        Order::Move {
            to,
            movement,
            cells,
            speed,
        } => {
            let Some(target) = whom(to) else {
                return;
            };
            let level = u16::from(level_of(ctx, holder));
            let cells = u32::try_from(cells.resolve(level)).unwrap_or(0);
            crate::moves::carry(ctx, holder, target, movement, cells, speed.resolve(level));
        }
        Order::Restore {
            to,
            pool,
            basis,
            amount,
        } => {
            let Some(target) = whom(to) else {
                return;
            };
            let Some(points) = points(pool, basis, amount, pools(ctx, target)) else {
                return;
            };
            let size = u32::try_from(points.unsigned_abs()).unwrap_or(u32::MAX);
            if size == 0 {
                return;
            }
            let event = match (pool, points > 0) {
                (Pool::Hp, true) => Event::HealRequested {
                    target,
                    hp: size,
                    mp: 0,
                    healer: Some(holder),
                },
                (Pool::Mp, true) => Event::HealRequested {
                    target,
                    hp: 0,
                    mp: size,
                    healer: Some(holder),
                },
                (Pool::Hp, false) => Event::DamageRequested {
                    target,
                    attacker: Some(holder).filter(|&holder| holder != target),
                    amount: size,
                },
                // No MP path takes MP outside a skill's cost yet (`buffs.md` question 4).
                (Pool::Mp, false) => return,
            };
            ctx.emit(event);
        }
    }
}

/// An entity's level: a player's, a monster's kind's.
fn level_of(ctx: &mut Ctx<'_>, entity: Entity) -> u8 {
    match entity {
        Entity::Player(key) => ctx.player(key).map_or(1, |p| p.levels.level),
        Entity::Monster(key) => {
            let Some(vnum) = ctx.monster(key).map(|m| m.vnum) else {
                return 1;
            };
            ctx.monster_sheet::<Reads>(vnum).map_or(1, |sheet| sheet.level)
        }
        Entity::Mate(key) => ctx.world().mate_record(key).map_or(1, |(_, record)| record.level),
        Entity::Npc(_) | Entity::Ground(_) => 1,
    }
}

/// An entity's points and maxima.
fn pools(ctx: &mut Ctx<'_>, entity: Entity) -> Pools {
    match entity {
        Entity::Player(key) => {
            let (hp_max, mp_max) = hit::maxima_of_player(ctx, key);
            ctx.player(key).map_or_else(Pools::default, |p| Pools {
                hp: p.hp,
                hp_max,
                mp: p.mp,
                mp_max,
            })
        }
        Entity::Monster(key) => {
            let Some((hp_max, mp_max)) = hit::maxima_of_monster(ctx, key) else {
                return Pools::default();
            };
            ctx.monster(key).map_or_else(Pools::default, |m| Pools {
                hp: m.hp,
                hp_max,
                mp: m.mp,
                mp_max,
            })
        }
        // A mate's points are its record's (on its owner), its maxima its sheet's.
        Entity::Mate(key) => {
            let Some((hp_max, mp_max)) = crate::mate::maxima(ctx, key) else {
                return Pools::default();
            };
            ctx.world()
                .mate_record(key)
                .map_or_else(Pools::default, |(_, record)| Pools {
                    hp: record.hp,
                    hp_max,
                    mp: record.mp,
                    mp_max,
                })
        }
        Entity::Npc(_) | Entity::Ground(_) => Pools::default(),
    }
}

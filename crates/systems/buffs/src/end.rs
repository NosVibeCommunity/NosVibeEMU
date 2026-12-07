//! A buff ends (`docs/spec/combat/buffs.md` §2): its time ran out, its holder died, a game master removed it, another
//! card of its group replaced it.

use crate::{apply, changed, show};
use game_api::{Buff, Ctx, Entity, Event};
use ids::CardId;

/// Why a buff ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Its time ran out: the card it names on expiry may follow.
    Expired,
    /// Removed (its holder's death, a game master).
    Removed,
}

/// Ends the buff of `card` on `holder`: `bf` with time 0 to a player holder, `BuffsChanged`; when it ran out, the card
/// it names on expiry follows with its chance, cast as it was. The buff, if it ran.
///
/// Source: reference server, the buff remove handler (`bf` with time 0) and the expiry (the "timeout" card applied
/// when a roll below 100 is under its chance).
pub fn end(ctx: &mut Ctx<'_>, holder: Entity, card: CardId, why: Why) -> Option<Buff> {
    let buff = end_quietly(ctx, holder, card)?;
    changed(ctx, holder);
    if why == Why::Expired
        && let Some((next, chance)) = buff.on_expiry
        && crate::roll(ctx) < i64::from(chance)
    {
        apply::land(ctx, holder, next, buff.caster, buff.level);
    }
    Some(buff)
}

/// Ends the buff of `card` and tells a player holder (`bf` with time 0), without `BuffsChanged` (the caller raises it
/// once for all it changed).
pub fn end_quietly(ctx: &mut Ctx<'_>, holder: Entity, card: CardId) -> Option<Buff> {
    let buff = ctx.effects_mut(holder)?.remove(card)?;
    show(ctx, holder, card, 0, buff.level);
    Some(buff)
}

/// On [`Event::CardEndRequested`]: the card's buff ends as one a game master removes.
pub fn on_end_requested(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::CardEndRequested { target, card } = *event else {
        return;
    };
    end(ctx, target, card, Why::Removed);
}

/// On `Died`: every buff of the dead ends, but the cards kept on death (`kept_on_death`, every `saved` one), those
/// lasting while it stays transformed (a death does not turn back: D107) and those a companion grants (its owner's
/// death does not touch its mates: D122).
///
/// Source: reference server, a death removes the holder's buffs except those flagged "not removed on death" (and the
/// "big" ones: the one-hour item buffs); the wings' buffs are permanent while the specialist is worn.
pub fn on_died(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::Died { entity, .. } = *event else {
        return;
    };
    let mut ended = false;
    loop {
        let next = ctx
            .effects(entity)
            .and_then(|effects| {
                effects
                    .buffs()
                    .iter()
                    .find(|buff| !buff.kept_on_death && !buff.while_transformed && !buff.while_companion)
            })
            .map(|buff| buff.card);
        let Some(card) = next else {
            break;
        };
        end_quietly(ctx, entity, card);
        ended = true;
    }
    if ended {
        changed(ctx, entity);
    }
}

/// On `ItemChanged` of the card a player is transformed with (a wings item, a gem, `sp.set wings`): the buffs lasting
/// while transformed that its card no longer gives end (`Specialists::transformed_cards`: its wings design's, its
/// upgrade's, the blessing; the specialists system lands the new ones).
pub fn on_card_changed(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::ItemChanged { player, instance } = *event else {
        return;
    };
    let view = ctx.view::<crate::Reads>();
    let Some(p) = ctx.player(player) else {
        return;
    };
    if p.specialist.as_deref().is_none_or(|t| t.card != instance) {
        return;
    }
    let Some((design, upgrade, gem)) = p
        .items()
        .worn_in(ids::EquipSlot::Specialist)
        .filter(|card| card.id == instance)
        .map(|card| {
            let progress = card.specialist();
            (progress.wings, card.upgrade, progress.gem_code())
        })
    else {
        return;
    };
    let rules = view.specialists();
    let entity = Entity::Player(player);
    let mut ended = false;
    loop {
        let stale = ctx
            .effects(entity)
            .and_then(|effects| {
                effects
                    .buffs()
                    .iter()
                    .find(|buff| {
                        buff.while_transformed
                            && !rules
                                .transformed_cards(design, upgrade, gem)
                                .any(|c| c == buff.card)
                    })
            })
            .map(|buff| buff.card);
        let Some(card) = stale else {
            break;
        };
        end_quietly(ctx, entity, card);
        ended = true;
    }
    if ended {
        changed(ctx, entity);
    }
}

/// On `Transformed` and `TurnedBack`: every buff of the player ends but the cards kept on a specialist change
/// (`kept_on_specialist_change`, D114: the content's mark, every `kept_on_death` and `saved` card included) and those a
/// companion grants (its pet or partner stays); a buff lasting while transformed ends whatever its card's marks. The wings' buffs of a transformation land after it (the
/// specialists system's `CardApplied`).
///
/// Source: reference server, a specialist change removes the holder's buffs but those flagged "not disappearing on a
/// specialist change".
pub fn on_specialist_change(ctx: &mut Ctx<'_>, event: &Event) {
    let (Event::Transformed { player } | Event::TurnedBack { player }) = *event else {
        return;
    };
    let entity = Entity::Player(player);
    let mut ended = false;
    loop {
        let next =
            ctx.effects(entity)
                .and_then(|effects| {
                    effects.buffs().iter().find(|buff| {
                        (!buff.kept_on_specialist_change && !buff.while_companion) || buff.while_transformed
                    })
                })
                .map(|buff| buff.card);
        let Some(card) = next else {
            break;
        };
        end_quietly(ctx, entity, card);
        ended = true;
    }
    if ended {
        changed(ctx, entity);
    }
}

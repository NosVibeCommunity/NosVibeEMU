//! A transformed player's skills (task 6.3, D111; `docs/spec/specialists/skills.md`): the card's skill set, taken when
//! it transforms and kept on its [`game_api::Transformation`] (inline: no allocation beyond the transformation's box),
//! `ski` and the quick bars swapped, every cooldown reset; turning back swaps them back and forgets the card's
//! cooldowns. The card's level up, its points, a reload of its skills or its definition rebuild the set (`ski` again
//! when it changed).
//!
//! **One lookup for both states:** `u_s` finds a cast ID through [`crate::skills::usable`], which reads the card's set
//! while transformed and the learned skills and the class's base skills otherwise: one search in a small list.

use crate::Reads;
use content::reload::ContentPart;
use content::{SkillKind, View};
use game_api::{CARD_SKILLS, CardSkills, Ctx, Event, MapInstanceId, Player, PlayerKey, Reconciler};
use ids::{EquipSlot, SkillVnum};
use packets::chat::{ChatText, MessageKind, ScreenMessage};
use packets::combat::SkillReady;

/// `SKILL_SHOUTMESSAGE_LEARNED` (reference server, English): a card's level up opened a skill.
pub const LEARNED: &str = "You learned a new skill!";

/// The skills of a card of item `morph` at card level `level`, by cast ID: the player skills whose `upgrade_type` is
/// the morph and whose `specialist_level` the card reached (at most [`CARD_SKILLS`]; the first is its basic attack).
/// Reads every skill: on a transformation, a level up or a reload, never per use.
///
/// Source: reference server, a card's skills (`UpgradeType` the card's item morph, a player skill, the level reached),
/// ordered by cast ID in `ski`; checked on the full content (card 900, item morph 1: skills 800–810 of `upgrade_type`
/// 1, class 32); the level is the content's `specialist_level` (D111).
#[must_use]
pub fn skill_set(view: View<'_, Reads>, morph: u16, level: u8) -> CardSkills {
    let mut found = [(u16::MAX, SkillVnum::new(0)); CARD_SKILLS];
    let mut len = 0;
    if morph > 0 {
        for skill in view.all_skills() {
            let ours =
                skill.kind == SkillKind::Player && skill.upgrade_type == morph && skill.specialist_level <= level;
            if !ours {
                continue;
            }
            let Some(slot) = found.get_mut(len) else {
                break;
            };
            *slot = (skill.cast_id, skill.id);
            len += 1;
        }
    }
    let found = found.get_mut(..len).unwrap_or_default();
    found.sort_unstable();
    let mut set = CardSkills::default();
    for &(_, skill) in &*found {
        set.push(skill);
    }
    set
}

/// The skill set `player`'s transformation should hold under `view`: `None` untransformed (or the card gone, which
/// the specialists system turns back).
#[must_use]
pub fn expected(view: View<'_, Reads>, player: &Player) -> Option<CardSkills> {
    expected_with_morph(view, player).map(|(_, set)| set)
}

/// [`expected`] with the card's item morph under `view` (the quick bar it uses: 0 for none).
fn expected_with_morph(view: View<'_, Reads>, player: &Player) -> Option<(u16, CardSkills)> {
    let t = player.specialist.as_deref()?;
    let card = player
        .items()
        .worn_in(EquipSlot::Specialist)
        .filter(|card| card.id == t.card)?;
    let morph = view
        .item_attributes(card.vnum)
        .and_then(|attributes| u16::try_from(attributes.morph).ok())
        .unwrap_or(0);
    Some((morph, skill_set(view, morph, card.specialist().level)))
}

/// On [`Event::Transformed`]: the card's set taken, a cast in progress cancelled, `ski` and the card's quick bars,
/// every cooldown reset (`sr` each).
///
/// Source: reference server, the transform handler (the card's skills learned, every skill's cooldown reset, the skill
/// list and the quick list sent).
pub fn on_transformed(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::Transformed { player } = *event else {
        return;
    };
    let view = ctx.view::<Reads>();
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    let set = expected(view, p).unwrap_or_default();
    if let Some(t) = p.specialist.as_deref_mut() {
        t.skills = set;
    }
    crate::cast::cancel(ctx, player, crate::cast::Refusal::SpecialistChange);
    crate::skills::send_skill_list(ctx, player);
    crate::skills::send_quick_bars(ctx, player);
    let _ = reset_cooldowns(ctx, player);
}

/// On [`Event::TurnedBack`] (every path: `sl 0`, empty pools, the card taken off by a game master or a reload, the
/// abort action): a cast in progress is cancelled (it belonged to the card); the cooldowns running are the card's
/// (transforming reset every cooldown, and only the card's skills are usable while transformed): forgotten, each with
/// its `sr`. `ski` and the character's own quick bars.
///
/// Source: reference server, the untransform handler (the character's skills back, the skill and quick lists sent).
pub fn on_turned_back(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::TurnedBack { player } = *event else {
        return;
    };
    crate::cast::cancel(ctx, player, crate::cast::Refusal::SpecialistChange);
    crate::skills::send_skill_list(ctx, player);
    crate::skills::send_quick_bars(ctx, player);
    let _ = reset_cooldowns(ctx, player);
}

/// Every running cooldown forgotten, each with its `sr` so the client unlocks its slot; no allocation. How many.
///
/// Source: reference server, every skill cooldown reset (the cooldowns cleared, `sr <cast>` for each skill).
pub fn reset_cooldowns(ctx: &mut Ctx<'_>, player: PlayerKey) -> usize {
    let mut reset = 0;
    loop {
        let Some(p) = ctx.player_mut(player) else {
            return reset;
        };
        if p.fight.cooldowns.is_empty() {
            return reset;
        }
        reset += 1;
        let cooldown = p.fight.cooldowns.remove(0);
        ctx.send(
            player,
            &SkillReady {
                cast_id: cooldown.cast_id,
            },
        );
    }
}

/// On [`Event::ItemChanged`] of the card a player is transformed with (its level, its points: `sp.set`, `sl 10`, card
/// experience): the set rebuilt ([`refresh`]).
pub fn on_item_changed(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::ItemChanged { player, instance } = *event else {
        return;
    };
    let ours = ctx
        .player(player)
        .and_then(|p| p.specialist.as_deref())
        .is_some_and(|t| t.card == instance);
    if ours {
        refresh(ctx, player);
    }
}

/// Rebuilds a transformed player's set; when it changed: the new set, a cast in progress of a skill it lost cancelled,
/// every cooldown reset, `ski`, the quick bars, and "You learned a new skill!" when it grew. When the card's item morph changed (a reload), both quick bars of the new
/// morph are sent, the set changed or not: the specialists system's reconciler, which keeps the morph on the
/// transformation and redraws the look, runs after this one (registry order), so the bars are those of the morph the
/// card has now, not of the one the transformation still keeps. Whether the set changed.
///
/// Source: reference server, the card's skills learned again after a level up (cooldowns reset, the skill and quick
/// lists, the message when the count changed).
pub fn refresh(ctx: &mut Ctx<'_>, player: PlayerKey) -> bool {
    let view = ctx.view::<Reads>();
    let Some(p) = ctx.player_mut(player) else {
        return false;
    };
    let Some((morph, set)) = expected_with_morph(view, p) else {
        return false;
    };
    let casting = p.fight.cast.map(|cast| cast.skill);
    let Some(t) = p.specialist.as_deref_mut() else {
        return false;
    };
    let morph_changed = t.morph != morph;
    if t.skills == set {
        if morph_changed {
            crate::skills::send_quick_bars_of(ctx, player, morph);
        }
        return false;
    }
    let grew = set.len() > t.skills.len();
    // A cast of a card skill the new set no longer grants never lands (no hit, no cooldown), as on a transformation.
    let lost = casting.is_some_and(|skill| t.skills.iter().any(|s| s == skill) && !set.iter().any(|s| s == skill));
    t.skills = set;
    if lost {
        crate::cast::cancel(ctx, player, crate::cast::Refusal::SpecialistChange);
    }
    crate::skills::send_skill_list(ctx, player);
    crate::skills::send_quick_bars_of(ctx, player, morph);
    let _ = reset_cooldowns(ctx, player);
    if grew {
        ctx.send(
            player,
            &ScreenMessage {
                kind: MessageKind::Middle,
                message: ChatText::new(LEARNED),
            },
        );
    }
    true
}

/// The reconcilers of the card's skill set (D126): a change of the skills (a card's skill added, removed, its cast ID,
/// level or `upgrade_type` changed) or of the card's item `morph` rebuilds the sets of the transformed players of
/// every open instance; `ski` again where it changed.
pub const RECONCILERS: [(ContentPart, Reconciler); 2] = [
    (ContentPart::Skills, |ctx, _, instance| run(ctx, instance)),
    (ContentPart::ItemAttributes, |ctx, _, instance| run(ctx, instance)),
];

/// Every transformed player of the instance.
fn run(ctx: &mut Ctx<'_>, instance: MapInstanceId) {
    let count = ctx.world().instance(instance).map_or(0, |open| open.players().len());
    for index in 0..count {
        let Some(&player) = ctx
            .world()
            .instance(instance)
            .and_then(|open| open.players().get(index))
        else {
            break;
        };
        refresh(ctx, player);
    }
}

/// The checker: every transformed player holds the set its card gives under the version the shard runs on.
pub fn check(ctx: &Ctx<'_>, violations: &mut Vec<String>) {
    let view = ctx.view::<Reads>();
    for (_, player) in ctx.world().players() {
        let (Some(t), Some(set)) = (player.specialist.as_deref(), expected(view, player)) else {
            continue;
        };
        if t.skills != set {
            violations.push(format!("{}'s card skills are not the ones its card gives", player.name));
        }
    }
}

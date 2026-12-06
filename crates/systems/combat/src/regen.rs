//! Natural regeneration (`docs/spec/combat/hits.md` §6): a living player below its HP or MP maximum gets some back
//! every interval, more sitting than standing, none for a while after it took damage or used a skill.
//!
//! A regeneration is due at [`game_api::Fight::regen_at`], set only while the player is below a maximum: the map tick
//! runs it ([`crate::tick`]).

use crate::{Reads, hit};
use effects::StatId;
use game_api::{Ctx, Entity, Event, PlayerKey};

/// Sets the next regeneration of a living player below a maximum, one interval from now, unless one is due already.
pub fn arm(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let now = ctx.now();
    let regeneration = ctx.view::<Reads>().progression().regeneration();
    let (standing, sitting) = (regeneration.interval_ms, regeneration.sitting_interval_ms);
    let (hp_max, mp_max) = hit::maxima_of_player(ctx, player);
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    let below = p.hp < hp_max || p.mp < mp_max;
    if p.fight.is_dead() || !below || p.fight.regen_at.is_some() || p.location().is_none() {
        return;
    }
    let interval = if p.flags.sitting { sitting } else { standing };
    p.fight.regen_at = Some(now.plus_millis(u64::from(interval.max(1))));
}

/// A regeneration due: unless the player took damage or used a skill too recently, its HP and MP grow by the
/// amounts of [`amounts`] (at most to the maxima) and it is told its `stat`; the next one is set while it is still
/// below a maximum.
///
/// Source: reference server, the character's regeneration (every 2 s standing, 1.5 s sitting; none within 4 s of
/// taking damage or 2 s of using a skill); the timings are the content's (`progression.toml` `[regeneration]`).
pub fn on_tick(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let now = ctx.now();
    let Some(due) = ctx.player(player).and_then(|p| p.fight.regen_at) else {
        return;
    };
    if due > now {
        return;
    }
    let regeneration = ctx.view::<Reads>().progression().regeneration();
    let (after_damage, after_skill) = (
        u64::from(regeneration.after_damage_ms),
        u64::from(regeneration.after_skill_ms),
    );
    let (hp_max, mp_max) = hit::maxima_of_player(ctx, player);
    let (hp, mp) = amounts(ctx, player);
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    p.fight.regen_at = None;
    if p.fight.is_dead() {
        return;
    }
    let recent = |at: Option<game_api::GameTime>, window: u64| at.is_some_and(|at| now.millis_since(at) < window);
    let blocked = recent(p.fight.last_damage, after_damage) || recent(p.fight.last_skill, after_skill);
    if !blocked {
        let before = (p.hp, p.mp);
        p.hp = p.hp.saturating_add(hp).min(hp_max.max(p.hp));
        p.mp = p.mp.saturating_add(mp).min(mp_max.max(p.mp));
        if (p.hp, p.mp) != before {
            hit::send_vitals(ctx, player);
        }
    }
    arm(ctx, player);
}

/// The HP and MP one regeneration gives a player: its class's amounts from the content (`[[regeneration.class]]`), in
/// full sitting (plus the sheet's resting recovery) or by its level band's percent standing (`standing`), plus the
/// sheet's flat recovery, then its recovery percent.
///
/// Source: reference server, the character's regeneration (the class's base amounts sitting; standing, a share by
/// level band; the recovery effects added); the amounts and bands are the content's. Ours: the sum's order
/// (`hits.md` question 4).
#[must_use]
pub fn amounts(ctx: &Ctx<'_>, player: PlayerKey) -> (u32, u32) {
    let progression = ctx.view::<Reads>().progression();
    let Some(p) = ctx.player(player) else {
        return (0, 0);
    };
    let sheet = &p.stats.sheet;
    let class = progression.class_regen(p.appearance.class);
    let (class_hp, class_mp) = class.map_or((0, 0), |regen| (i64::from(regen.hp), i64::from(regen.mp)));
    let sitting = p.flags.sitting;
    let share = i64::from(progression.standing_percent(p.levels.level));
    let one = |base: i64, rest: StatId, flat: StatId, pct: StatId| {
        let base = if sitting {
            base + i64::from(sheet.total(rest))
        } else {
            base * share / 100
        };
        let total = (base + i64::from(sheet.total(flat))) * (100 + i64::from(sheet.total(pct))) / 100;
        u32::try_from(total.max(0)).unwrap_or(u32::MAX)
    };
    (
        one(class_hp, StatId::HpRegenRest, StatId::HpRegenFlat, StatId::HpRegenPct),
        one(class_mp, StatId::MpRegenRest, StatId::MpRegenFlat, StatId::MpRegenPct),
    )
}

/// On `JoinedMap`: a player that arrives with 0 HP and not dead yet (saved dead: it left between its death and its
/// revival) is dead from now, and its revival follows ([`crate::death`]); one that arrives below a maximum
/// regenerates.
pub fn on_joined(ctx: &mut Ctx<'_>, event: &Event) {
    if let Event::JoinedMap { player } = *event {
        let now = ctx.now();
        if let Some(p) = ctx.player_mut(player)
            && p.hp == 0
            && !p.fight.is_dead()
        {
            p.fight.dead_since = Some(now);
            p.fight.revive_asked = false;
            return;
        }
        arm(ctx, player);
    }
}

/// On a change of what makes the maxima (an item put on, taken off or changed, a level, a skill, a buff): a player now
/// below a maximum regenerates.
pub fn on_maxima_changed(ctx: &mut Ctx<'_>, event: &Event) {
    let player = match *event {
        Event::Equipped { player, .. }
        | Event::TakenOff { player, .. }
        | Event::ItemChanged { player, .. }
        | Event::LevelChanged { player }
        | Event::ClassChanged { player }
        | Event::SkillsChanged { player }
        | Event::Transformed { player }
        | Event::TurnedBack { player }
        | Event::BuffsChanged {
            entity: Entity::Player(player),
        } => player,
        _ => return,
    };
    arm(ctx, player);
}

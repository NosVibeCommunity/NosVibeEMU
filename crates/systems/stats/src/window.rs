//! The sheet on each player and the character window sent from it (`docs/spec/stats/api.md` §1–§2).
//!
//! A sheet is rebuilt when one of its sources changes, never per hit or per packet: at every map join (the join
//! sends the whole window), and on [`game_api::Event::Equipped`], `TakenOff`, `ItemChanged` (of a worn item),
//! `TattooChanged` and `LevelChanged`. After a rebuild the player is sent only what changed of what its client was
//! last shown: `sc` when an attack, defence or resistance changed, `stat` when a maximum did or the current HP or MP
//! was cut, `cond` when the speed did. Once the client was shown a window, a rebuild cuts the current HP and MP to the
//! new maxima.

use crate::Reads;
use game_api::{Ctx, Event, PlayerKey};
use packets::entity::EntityRef;
use packets::movement::Condition;
use packets::world::{Statistics, Vitals};
use rules::stats::Window;

/// What the client is sent after a rebuild.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Send {
    /// Nothing: the map join sends the window itself, slot by slot.
    Nothing,
    /// What changed since the client was last shown the window (all of it when it never was).
    Changes,
}

/// Rebuilds a player's sheet from the version the step runs on and makes its speed the sheet's, or the game master's
/// override while one is set (`player.speed`, D175). Once its client was
/// shown a window (not at the world entry's join), the current HP and MP are cut to the new maxima. With
/// [`Send::Changes`], a player standing on a map is sent the packets of the window that changed, and `stat` when a cut
/// lowered the current HP or MP (PR #12 P1: else the client keeps the values above the maxima). A player between two
/// maps is sent nothing: its next join sends everything.
///
/// Source: plan D62 (rebuild on a source change, the client values through `rules::stats::window`); the speed is the
/// sheet's (D70); the cut is the reference server's `stat` generation, which cuts the current values to the maxima
/// except in the first seconds after the character entered (`api.md` open question 1, council P4B Y7).
fn rebuild(ctx: &mut Ctx<'_>, player: PlayerKey, send: Send) -> Option<Window> {
    let view = ctx.view::<Reads>();
    let family = ctx
        .world()
        .social()
        .cache(player)
        .map_or(0, game_api::social::SocialCache::family_percent);
    let speed_override = ctx.world().gm_overrides().speed(player);
    let p = ctx.player_mut(player)?;
    let held = condition_states(p.stats.sheet.states());
    let window = p.rebuild_stats(&view, family);
    let held_changed = condition_states(p.stats.sheet.states()) != held;
    p.speed = speed_override.unwrap_or(window.speed);
    let before = (p.hp, p.mp);
    if p.stats.shown.is_some() {
        let cut = |current: &mut u32, most: i32| {
            if let Ok(most) = u32::try_from(most)
                && most > 0
            {
                *current = (*current).min(most);
            }
        };
        cut(&mut p.hp, window.hp_max);
        cut(&mut p.mp, window.mp_max);
    }
    let lowered = (p.hp, p.mp) != before;
    if send == Send::Nothing || p.location().is_none() {
        return Some(window);
    }
    let shown = p.stats.shown.replace(window);
    let changed = |differs: fn(&Window, &Window) -> bool| shown.is_none_or(|old| differs(&window, &old));
    let (sc, maxima, speed) = (
        changed(Window::sc_differs),
        changed(Window::maxima_differ),
        changed(Window::speed_differs),
    );
    if maxima || lowered {
        send_vitals_packet(ctx, player);
    }
    if speed || held_changed {
        send_condition(ctx, player);
    }
    if sc {
        send_statistics(ctx, player);
    }
    Some(window)
}

/// The states `cond` shows: cannot attack, cannot move.
fn condition_states(states: rules::stats::StateSet) -> (bool, bool) {
    (
        states.contains(effects::StateFlag::CannotAttack),
        states.contains(effects::StateFlag::CannotMove),
    )
}

/// A source of a player's sheet changed: the sheet is rebuilt and the client sent what changed. An item change of an
/// item that is not worn changes nothing.
pub fn on_source_changed(ctx: &mut Ctx<'_>, event: &Event) {
    let player = match *event {
        Event::Equipped { player, .. }
        | Event::TakenOff { player, .. }
        | Event::TattooChanged { player }
        | Event::LevelChanged { player }
        | Event::ClassChanged { player }
        | Event::SkillsChanged { player }
        | Event::Transformed { player }
        | Event::TurnedBack { player }
        | Event::FamilyChanged { player }
        | Event::BuffsChanged {
            entity: game_api::Entity::Player(player),
        } => player,
        Event::ItemChanged { player, instance } => {
            let worn = ctx.player(player).and_then(|p| p.items().find(instance));
            if !matches!(worn, Some(game_api::items::ItemPlace::Worn(_))) {
                return;
            }
            player
        }
        _ => return,
    };
    refresh(ctx, player);
}

/// Rebuilds a player's sheet and sends its client what changed (the reconcilers, the events).
pub fn refresh(ctx: &mut Ctx<'_>, player: PlayerKey) {
    rebuild(ctx, player, Send::Changes);
}

/// `stat` at a map join: the sheet is rebuilt first (the join reads the version the step runs on, so a player that
/// came from an instance not reconciled yet is current), then the current and maximum HP and MP. The window it is
/// shown from here on is the rebuilt one.
///
/// Source: reference server, `stat` generation ("refresh stat"); the maxima from the sheet (plan D62, D29 settled).
pub fn send_vitals(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(window) = rebuild(ctx, player, Send::Nothing) else {
        return;
    };
    if let Some(p) = ctx.player_mut(player) {
        p.stats.shown = Some(window);
    }
    send_vitals_packet(ctx, player);
}

/// `stat`: the current HP and MP and the sheet's maxima.
fn send_vitals_packet(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(p) = ctx.player(player) else {
        return;
    };
    let vitals = p.stats.sheet.vitals();
    let auto = p.progress().auto_revive;
    let packet = Vitals {
        hp: p.hp,
        hp_max: u32::try_from(vitals.hp_max).unwrap_or(0),
        mp: p.mp,
        mp_max: u32::try_from(vitals.mp_max).unwrap_or(0),
        transformed: false,
        // Source: reference servers, the `stat` generator (the character's options, D158).
        options: p.progress().social().stat_bits(auto),
    };
    ctx.send(player, &packet);
}

/// `cond`: the character may move and attack, at its speed (the sheet's, or a game master's override).
///
/// Source: reference server, `cond` generation.
pub fn send_condition(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(p) = ctx.player(player) else {
        return;
    };
    // Source: reference server, `cond` generation (the "cannot attack" and "cannot move" states of its effects).
    let states = p.stats.sheet.states();
    let packet = Condition {
        entity: EntityRef::player(p.character()),
        cannot_attack: states.contains(effects::StateFlag::CannotAttack),
        cannot_move: states.contains(effects::StateFlag::CannotMove),
        speed: p.speed,
    };
    ctx.send(player, &packet);
}

/// `sc`: the character window's attacks, defences and resistances, from the sheet (`rules::stats::window`).
///
/// Source: reference server, `sc` generation ("refresh stat char"), field for field; the values from the sheet.
pub fn send_statistics(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(p) = ctx.player(player) else {
        return;
    };
    let packet = statistics(&rules::stats::window(&p.stats.sheet));
    ctx.send(player, &packet);
}

/// The `sc` of a window.
#[must_use]
pub const fn statistics(w: &Window) -> Statistics {
    let [fire, water, light, shadow] = w.resistances;
    Statistics {
        main_attack_type: w.main.kind,
        main_weapon_upgrade: w.main.upgrade,
        main_min_damage: w.main.min,
        main_max_damage: w.main.max,
        main_hit_rate: w.main.hit,
        main_critical_chance: w.main.crit_chance,
        main_critical_damage: w.main.crit_damage,
        secondary_attack_type: w.secondary.kind,
        secondary_weapon_upgrade: w.secondary.upgrade,
        secondary_min_damage: w.secondary.min,
        secondary_max_damage: w.secondary.max,
        secondary_hit_rate: w.secondary.hit,
        secondary_critical_chance: w.secondary.crit_chance,
        secondary_critical_damage: w.secondary.crit_damage,
        armor_upgrade: w.armor_upgrade,
        melee_defense: w.melee_defence,
        melee_dodge: w.melee_dodge,
        ranged_defense: w.ranged_defence,
        ranged_dodge: w.ranged_dodge,
        magic_defense: w.magic_defence,
        fire_resistance: fire,
        water_resistance: water,
        light_resistance: light,
        shadow_resistance: shadow,
    }
}

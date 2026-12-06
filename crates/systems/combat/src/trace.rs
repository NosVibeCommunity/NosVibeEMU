//! The hit trace (`docs/spec/combat/trace.md`, plan D93): while a game master traces a player, each hit it deals or
//! takes is kept with its full breakdown (the last [`game_api::TRACE_HITS`]) and followed by one short chat line to the
//! game master; a refused skill use gets a line too. `combat.explain` renders the same breakdown as JSON.

use crate::cast::Refusal;
use game_api::{Ctx, Entity, HitLog, PlayerKey, World};
use packets::chat::{ChatColor, ChatText, Speech};
use packets::entity::EntityRef;
use rules::combat::{Event, HitOutcome, Recorded};
use std::fmt::Write as _;

/// The most characters of a trace's chat line (the chat window's width; ours).
pub const LINE_WIDTH: usize = 100;

/// Whether `entity` is a traced player.
#[must_use]
pub fn is_traced(ctx: &Ctx<'_>, entity: Entity) -> bool {
    match entity {
        Entity::Player(key) => ctx.player(key).is_some_and(|p| p.fight.trace.is_some()),
        _ => false,
    }
}

/// Starts tracing `player` for `watcher` (a fresh log), or stops (`None` frees it). Whether it traced before.
pub fn set(ctx: &mut Ctx<'_>, player: PlayerKey, on: bool, watcher: Option<PlayerKey>) -> bool {
    let Some(p) = ctx.player_mut(player) else {
        return false;
    };
    let was = p.fight.trace.is_some();
    p.fight.trace = on.then(|| {
        Box::new(HitLog {
            watcher,
            ..HitLog::default()
        })
    });
    was
}

/// Keeps a traced hit in the log of each traced side, and sends each log's watcher its short line.
pub fn record(ctx: &mut Ctx<'_>, attacker: Entity, target: Entity, outcome: &HitOutcome, trace: &Recorded) {
    let names = format!("{} -> {}", name(ctx.world(), attacker), name(ctx.world(), target));
    let full = breakdown(&names, outcome, trace);
    for side in [attacker, target] {
        let Entity::Player(key) = side else {
            continue;
        };
        let Some(log) = ctx.player_mut(key).and_then(|p| p.fight.trace.as_mut()) else {
            continue;
        };
        let number = log.push(full.clone());
        let watcher = log.watcher;
        let line = short(number, &names, outcome);
        if let Some(watcher) = watcher {
            say(ctx, watcher, &line);
        }
    }
}

/// A refused skill use of a traced player: one line to its watcher.
pub fn refused(ctx: &mut Ctx<'_>, player: PlayerKey, cast_id: u16, refusal: Refusal) {
    let Some(watcher) = ctx
        .player(player)
        .and_then(|p| p.fight.trace.as_ref())
        .and_then(|log| log.watcher)
    else {
        return;
    };
    let line = format!(
        "{}: skill {cast_id} refused ({})",
        name(ctx.world(), Entity::Player(player)),
        refusal.name()
    );
    say(ctx, watcher, &line);
}

/// A chat line to `watcher`, said by itself in yellow, cut to [`LINE_WIDTH`].
fn say(ctx: &mut Ctx<'_>, watcher: PlayerKey, line: &str) {
    let Some(character) = ctx.player(watcher).map(game_api::Player::character) else {
        return;
    };
    let end = line.char_indices().nth(LINE_WIDTH).map_or(line.len(), |(at, _)| at);
    let text = line.get(..end).unwrap_or(line);
    ctx.send(
        watcher,
        &Speech {
            speaker: EntityRef::player(character),
            color: ChatColor::YELLOW,
            message: ChatText::new(text),
        },
    );
}

/// How a side is named in a trace: a player by its name, a monster as `#<vnum>(<client id>)`.
#[must_use]
pub fn name(world: &World, entity: Entity) -> String {
    match entity {
        Entity::Player(key) => world.player(key).map_or_else(|| "?".to_owned(), |p| p.name.to_string()),
        Entity::Monster(key) => world.monster(key).map_or_else(
            || "?".to_owned(),
            |m| format!("#{}({})", m.vnum.get(), m.client_id().get()),
        ),
        Entity::Npc(_) | Entity::Ground(_) => "?".to_owned(),
    }
}

/// The short line of a hit: `#<n> <attacker> -> <target> <damage> <landing>: base .. def .. phys .. el .. total ..`.
#[must_use]
pub fn short(number: u32, names: &str, outcome: &HitOutcome) -> String {
    let v = outcome.values;
    format!(
        "#{number} {names} {} {}: base {} def {} phys {} el {} total {}",
        outcome.damage,
        outcome.landing.name(),
        v.base,
        v.defence,
        v.physical,
        v.element,
        v.total
    )
}

/// The full breakdown of a hit, one line per stage, modifier and roll (the form of `damage-lab explain`).
#[must_use]
pub fn breakdown(names: &str, outcome: &HitOutcome, trace: &Recorded) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{names}: {} {}", outcome.landing.name(), outcome.damage);
    for event in &trace.events {
        match event {
            Event::Stage(stage) => {
                let _ = write!(
                    out,
                    "{} {} ({})",
                    stage.step.name(),
                    stage.output,
                    stage.rounding.name()
                );
                for input in &stage.inputs {
                    let _ = write!(out, " {}={}", input.name, input.value);
                }
                out.push('\n');
            }
            Event::Modifier(modifier) => {
                let mark = modifier.status.map_or("-", effects::Verification::name);
                let _ = writeln!(
                    out,
                    "  + {} {} {} via {} [{mark}]",
                    modifier.source.side.name(),
                    modifier.target.name(),
                    modifier.value,
                    modifier.via.name()
                );
            }
            Event::Roll(roll) => {
                let _ = writeln!(
                    out,
                    "  roll {} {}..{} -> {}",
                    roll.kind.name(),
                    roll.low,
                    roll.high,
                    roll.value
                );
            }
        }
    }
    out
}

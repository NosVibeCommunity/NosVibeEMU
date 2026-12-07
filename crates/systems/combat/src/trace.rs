//! The hit trace (`docs/spec/combat/trace.md`, plan D93): while a game master traces a player, each hit it deals or
//! takes is kept with its full breakdown (the last [`game_api::TRACE_HITS`]) and followed by one short chat line to the
//! game master; a refused skill use gets a line too. `combat.explain` renders the same breakdown as JSON.

use crate::Reads;
use crate::cast::Refusal;
use content::Lang;
use effects::Origin;
use game_api::{Ctx, Entity, HitLog, PlayerKey, World};
use ids::SkillVnum;
use packets::chat::{ChatColor, ChatText, Speech};
use packets::entity::EntityRef;
use rules::combat::{Event, HitOutcome, Recorded, Side, SourceRef};
use rules::stats::{Contribution, Source, SpecialistPart, StatSheet, TextRef, explain};
use std::fmt::Write as _;

/// The most characters of a trace's chat line (the chat window's width; ours).
pub const LINE_WIDTH: usize = 100;

/// Whether `entity` is a traced player, or the companion of one (its hits go to its owner's trace).
#[must_use]
pub fn is_traced(ctx: &Ctx<'_>, entity: Entity) -> bool {
    traced_player(ctx, entity).is_some_and(|key| ctx.player(key).is_some_and(|p| p.fight.trace.is_some()))
}

/// The player whose trace a side's hits go to: itself, or a companion's owner (D120).
fn traced_player(ctx: &Ctx<'_>, entity: Entity) -> Option<game_api::PlayerKey> {
    match entity {
        Entity::Player(key) => Some(key),
        Entity::Mate(key) => ctx.mate(key).map(game_api::Mate::owner),
        _ => None,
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
pub fn record(
    ctx: &mut Ctx<'_>,
    attacker: Entity,
    target: Entity,
    skill: Option<SkillVnum>,
    outcome: &HitOutcome,
    trace: &Recorded,
) {
    let names = format!("{} -> {}", name(ctx.world(), attacker), name(ctx.world(), target));
    let sources = Sources {
        ctx,
        attacker,
        target,
        skill,
    };
    let full = breakdown(&names, outcome, trace, &sources);
    for side in [attacker, target] {
        let Some(key) = traced_player(ctx, side) else {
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
            speaker: EntityRef::player(character).into(),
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
        Entity::Mate(key) => world.mate_record(key).map_or_else(
            || "?".to_owned(),
            |(m, record)| format!("mate #{}({})", record.vnum.get(), m.client_id().get()),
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

/// What a traced hit's modifiers are resolved against: the two sides as they are right after the hit, and its skill.
pub struct Sources<'s, 'c> {
    /// The context.
    pub ctx: &'s Ctx<'c>,
    /// The attacker.
    pub attacker: Entity,
    /// The target.
    pub target: Entity,
    /// The skill (`None`: a monster's basic attack).
    pub skill: Option<SkillVnum>,
}

/// A modifier's source and its text in the client's words (our own where the client has none).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// What gave it: `base`, `item <slot> <part>[ <line>] (<vnum>)`, `tattoo <skill> <level>`, `passive <skill>`,
    /// `buff <card>`, `skill <skill>`.
    pub source: String,
    /// Its text.
    pub text: String,
}

impl Sources<'_, '_> {
    /// A modifier's source and text: the contribution of the side's layer it names (a player's or a companion's
    /// sheet, a monster's buff overlay), or the skill's effect. `None` when it names nothing that is there.
    ///
    /// Source: plan §8.2 (every modifier with its source and client text); the stats API's texts
    /// (`rules::stats::explain`).
    #[must_use]
    pub fn resolve(&self, source: SourceRef) -> Option<Resolved> {
        let view = self.ctx.view::<Reads>();
        if source.side == Side::Skill {
            let skill = self.skill?;
            let def = view.skill(skill)?;
            let effect = def
                .effects
                .iter()
                .flat_map(|slot| slot.decoded.effects())
                .nth(usize::from(source.index))?;
            let level = self.level(self.attacker);
            let contribution = Contribution {
                source: Source::Passive { skill, effect: 0 },
                target: rules::stats::Target::Unknown,
                value: 0,
                condition: effect.condition,
                text: match effect.origin {
                    Origin::BCard(raw) => TextRef::BCard { raw, level },
                    Origin::Shell { .. } | Origin::Cellon { .. } => TextRef::Ours,
                },
                status: Some(effect.status),
            };
            return Some(Resolved {
                source: format!("skill {}", skill.get()),
                text: explain(&contribution, &view, Lang::Uk).text,
            });
        }
        let entity = if source.side == Side::Target {
            self.target
        } else {
            self.attacker
        };
        let world = self.ctx.world();
        let layer: &StatSheet = match (entity, source.layer) {
            (Entity::Player(key), 0) => &world.player(key)?.stats.sheet,
            (Entity::Monster(_), 0) => world.effects(entity)?.overlay.as_deref()?,
            (Entity::Mate(key), 0) => world.mate_sheet(key)?,
            _ => return None,
        };
        let contribution = layer.contributions().get(usize::from(source.index))?;
        Some(Resolved {
            source: source_name(contribution.source),
            text: explain(contribution, &view, Lang::Uk).text,
        })
    }

    fn level(&self, entity: Entity) -> u8 {
        match entity {
            Entity::Player(key) => self.ctx.player(key).map_or(1, |p| p.levels.level),
            Entity::Monster(key) => self
                .ctx
                .monster(key)
                .and_then(|m| self.ctx.view::<Reads>().monster(m.vnum))
                .map_or(1, |def| def.level),
            Entity::Mate(key) => self.ctx.world().mate_record(key).map_or(1, |(_, record)| record.level),
            Entity::Npc(_) | Entity::Ground(_) => 1,
        }
    }
}

/// A source in words.
fn source_name(source: Source) -> String {
    match source {
        Source::Base { .. } => "base".to_owned(),
        Source::Item { slot, vnum, part, .. } => match part.line() {
            Some(line) => format!("item {} {} {line} ({})", slot.name(), part.name(), vnum.get()),
            None => format!("item {} {} ({})", slot.name(), part.name(), vnum.get()),
        },
        Source::Tattoo { skill, level, .. } => format!("tattoo {} {level}", skill.get()),
        Source::Passive { skill, .. } => format!("passive {}", skill.get()),
        Source::Buff { card, .. } => format!("buff {}", card.get()),
        Source::Specialist { vnum, part, .. } => match part {
            SpecialistPart::Points { kind } => format!("specialist {} ({})", kind.name(), vnum.get()),
            SpecialistPart::Bonus { kind, level } => {
                format!("specialist {} bonus {level} ({})", kind.name(), vnum.get())
            }
            SpecialistPart::Effect { index } => format!("specialist effect {index} ({})", vnum.get()),
            other => format!("specialist {} ({})", other.name(), vnum.get()),
        },
        _ => source.kind_name().to_owned(),
    }
}

/// The full breakdown of a hit, one line per stage, modifier and roll, a modifier and a proc's roll with its source and
/// text (the form of `damage-lab explain`).
#[must_use]
pub fn breakdown(names: &str, outcome: &HitOutcome, trace: &Recorded, sources: &Sources<'_, '_>) -> String {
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
                let _ = write!(
                    out,
                    "  + {} {} {} via {} [{mark}]",
                    modifier.source.side.name(),
                    modifier.target.name(),
                    modifier.value,
                    modifier.via.name()
                );
                if let Some(resolved) = sources.resolve(modifier.source) {
                    let _ = write!(out, " {}: {}", resolved.source, resolved.text);
                }
                out.push('\n');
            }
            Event::Roll(roll) => {
                let _ = write!(
                    out,
                    "  roll {} {}..{} -> {}",
                    roll.kind.name(),
                    roll.low,
                    roll.high,
                    roll.value
                );
                if let Some(resolved) = roll.source.and_then(|source| sources.resolve(source)) {
                    let _ = write!(out, " {}: {}", resolved.source, resolved.text);
                }
                out.push('\n');
            }
        }
    }
    out
}

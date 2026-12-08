//! The combat system's commands (`docs/spec/toolkit/commands.md`; plan, "GM commands"): `skill.learn` (`$skill`),
//! `player.heal` (`$heal`), `player.kill`, `mate.kill`, `monster.kill` (`$kill`), `combat.trace` (`$trace`),
//! `combat.explain`.

use crate::hit::{self, Draw, Weapon};
use crate::{Reads, skills, trace};
use content::SkillKind;
use core::fmt::Write as _;
use game_api::{
    Access, Caller, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Entity, EntityKinds, Param, ParamKind,
    PlayerKey, Reach, Registrar, Role,
};
use ids::SkillVnum;
use rules::combat::{Event, Forced};
use rules::position::octile_distance;

/// Registers the commands.
pub fn register(r: &mut Registrar<'_>) {
    r.command(LEARN);
    r.command(HEAL);
    r.command(DIE);
    r.command(MATE_KILL);
    r.command(KILL);
    r.command(TRACE);
    r.command(EXPLAIN);
}

const GM: Access = Access {
    role: Role::GameMaster,
    changes_state: true,
};

const LEARN_USAGE: &str = "skill.learn <vnum>|all|forget [<vnum>] [<player>]";

/// `skill.learn <vnum>|all|forget <vnum> [<player>]`: learns a skill, every skill of the player's class, or forgets
/// one; `ski` is sent again and the sheet rebuilt (`SkillsChanged`). "All" is every player and passive skill whose
/// class is the player's (a specialist's skills are never learned: they come with its card).
///
/// Source: plan (`docs/plan/phase-5.md`, "GM commands").
pub const LEARN: CommandSpec = CommandSpec {
    name: "skill.learn",
    aliases: &["skill"],
    summary: "Learns a skill (or every skill of the class), or forgets one; sends ski again.",
    params: const {
        &[
            Param::required("skill", ParamKind::Word, "a skill's number, `all`, or `forget`"),
            Param::optional("vnum", ParamKind::Integer, "the skill to forget"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Generic,
    handler: learn,
};

fn learn(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(LEARN_USAGE);
    let args = call.args();
    let player = target_player(ctx, args.required("player").map_err(usage)?)?;
    let what = args.required("skill").map_err(usage)?;
    let view = ctx.view::<Reads>();
    let mut changed: Vec<u16> = Vec::new();
    match what {
        "forget" => {
            let vnum = SkillVnum::new(args.required_number::<u16>("vnum").map_err(usage)?);
            let known = ctx.player(player).is_some_and(|p| p.progress().knows(vnum));
            if !known {
                return Err(CommandError::NotFound("learned skill"));
            }
            skills::forget(ctx, player, vnum);
            return Ok(format!("{{\"forgotten\":{}}}", vnum.get()));
        }
        "all" => {
            let class = ctx.player(player).map_or(0, |p| p.appearance.class.code());
            let all: Vec<SkillVnum> = view
                .all_skills()
                .filter(|def| def.class == class && matches!(def.kind, SkillKind::Player | SkillKind::Passive))
                .map(|def| def.id)
                .collect();
            let Some(p) = ctx.player_mut(player) else {
                return Err(CommandError::NotFound("player"));
            };
            for skill in all {
                if p.progress_mut().learn(skill) {
                    changed.push(skill.get());
                }
            }
        }
        number => {
            let vnum = SkillVnum::new(number.parse::<u16>().map_err(|_| CommandError::Usage(LEARN_USAGE))?);
            if view.skill(vnum).is_none() {
                return Err(CommandError::NotFound("skill"));
            }
            let Some(p) = ctx.player_mut(player) else {
                return Err(CommandError::NotFound("player"));
            };
            if p.progress_mut().learn(vnum) {
                changed.push(vnum.get());
            }
        }
    }
    if !changed.is_empty() {
        skills::changed(ctx, player);
    }
    let mut answer = String::from("{\"learned\":[");
    for (index, skill) in changed.iter().enumerate() {
        if index > 0 {
            answer.push(',');
        }
        let _ = write!(answer, "{skill}");
    }
    answer.push_str("]}");
    Ok(answer)
}

const HEAL_USAGE: &str = "player.heal [<player>]";

/// `player.heal [<player>]`: full HP and MP through the heal path (refused for the dead: a revival is no heal).
///
/// Source: plan (`docs/plan/phase-5.md`, "GM commands").
pub const HEAL: CommandSpec = CommandSpec {
    name: "player.heal",
    aliases: &["heal"],
    summary: "Gives a player its full HP and MP.",
    params: const { &[Param::optional("player", ParamKind::Player, "who (in game: yourself)")] },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Generic,
    handler: heal,
};

fn heal(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(HEAL_USAGE);
    let player = target_player(ctx, call.args().required("player").map_err(usage)?)?;
    if ctx.player(player).is_some_and(|p| p.fight.is_dead()) {
        return Err(CommandError::Refused("the player is dead"));
    }
    let (hp_max, mp_max) = hit::maxima_of_player(ctx, player);
    hit::heal(ctx, Entity::Player(player), hp_max, mp_max);
    let (hp, mp) = ctx.player(player).map_or((0, 0), |p| (p.hp, p.mp));
    Ok(format!("{{\"hp\":{hp},\"mp\":{mp}}}"))
}

const DIE_USAGE: &str = "player.kill [<player>]";

/// `player.kill [<player>]`: takes all of a living player's HP through the damage path, without a dealer: it dies and
/// its revival starts as after any death (for testing deaths and revivals: scenarios, the probe).
///
/// Source: ours (not in the plan's list: a death on demand, so every revival choice can be tested without a fight).
pub const DIE: CommandSpec = CommandSpec {
    name: "player.kill",
    aliases: &["die"],
    summary: "Kills a player through the damage path (for testing deaths and revivals).",
    params: const { &[Param::optional("player", ParamKind::Player, "who (in game: yourself)")] },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Generic,
    handler: die,
};

fn die(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(DIE_USAGE);
    let player = target_player(ctx, call.args().required("player").map_err(usage)?)?;
    let hp = ctx
        .player(player)
        .filter(|p| !p.fight.is_dead() && p.location().is_some())
        .map(|p| p.hp)
        .ok_or(CommandError::Refused("the player is dead or on no map"))?;
    hit::damage(ctx, Entity::Player(player), None, hp.max(1));
    Ok("{\"dead\":true}".to_owned())
}

const MATE_KILL_USAGE: &str = "mate.kill <pet|partner> [<player>]";

/// `mate.kill <pet|partner> [<player>]`: takes all of a player's living team member's HP of that kind through the
/// damage path, without a dealer: it dies and its fate follows as after any death (a saver or the kennel; for testing
/// deaths and revivals: scenarios, the probe).
///
/// Source: ours (not in the plan's list: `player.kill`'s counterpart for companions, D122).
pub const MATE_KILL: CommandSpec = CommandSpec {
    name: "mate.kill",
    aliases: &[],
    summary: "Kills a player's pet or partner through the damage path (for testing its death and revival).",
    params: const {
        &[
            Param::required("kind", ParamKind::Choice(&["pet", "partner"]), "the team member's kind"),
            Param::optional("player", ParamKind::Player, "whose (in game: yourself)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Generic,
    handler: mate_kill,
};

fn mate_kill(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(MATE_KILL_USAGE);
    let args = call.args();
    let player = target_player(ctx, args.required("player").map_err(usage)?)?;
    let kind = game_api::CompanionKind::from_name(args.required("kind").map_err(usage)?)
        .ok_or(CommandError::Usage(MATE_KILL_USAGE))?;
    let (mate, hp) = ctx
        .player(player)
        .and_then(game_api::Player::companions)
        .and_then(|c| c.team(kind))
        .filter(|record| record.is_alive())
        .and_then(|record| Some((record.mate()?, record.hp)))
        .filter(|&(mate, _)| ctx.mate(mate).is_some())
        .ok_or(CommandError::Refused("no living team member of that kind on the map"))?;
    hit::damage(ctx, Entity::Mate(mate), None, hp.max(1));
    Ok("{\"dead\":true}".to_owned())
}

const KILL_USAGE: &str = "monster.kill [<radius>] [<player>]";

/// The widest `monster.kill`, in cells.
pub const MAX_KILL_RADIUS: u16 = 30;

/// `monster.kill [<radius>] [<player>]`: kills every living monster within `radius` cells of the player (default 1,
/// at most [`MAX_KILL_RADIUS`]) through the damage path, the player as the dealer (its rewards are the player's).
///
/// Source: plan (`docs/plan/phase-5.md`, "GM commands").
pub const KILL: CommandSpec = CommandSpec {
    name: "monster.kill",
    aliases: &["kill"],
    summary: "Kills the monsters around a player through the damage path; the player gets the kills.",
    params: const {
        &[
            Param::optional(
                "radius",
                ParamKind::Integer,
                "how far, in cells (default 1, at most 30)",
            ),
            Param::optional("player", ParamKind::Player, "around whom (in game: yourself)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Generic,
    handler: kill,
};

fn kill(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(KILL_USAGE);
    let args = call.args();
    let player = target_player(ctx, args.required("player").map_err(usage)?)?;
    let radius = args.number::<u16>("radius").map_err(usage)?.unwrap_or(1);
    if radius > MAX_KILL_RADIUS {
        return Err(CommandError::Usage(KILL_USAGE));
    }
    let at = ctx
        .player(player)
        .and_then(game_api::Player::location)
        .ok_or(CommandError::Refused("the player stands on no map"))?;
    let mut found = Vec::new();
    ctx.for_each_within(at.instance, at.cell, radius, EntityKinds::MONSTERS, |entity, cell| {
        if octile_distance(at.cell, cell) <= u32::from(radius) {
            found.push(entity);
        }
    });
    let mut answer = String::from("{\"killed\":[");
    let mut killed = 0;
    for entity in found {
        let Entity::Monster(key) = entity else {
            continue;
        };
        let Some((hp, id)) = ctx.monster(key).map(|m| (m.hp, m.client_id().get())) else {
            continue;
        };
        if hit::damage(ctx, entity, Some(Entity::Player(player)), hp).is_some_and(|taken| taken.killed) {
            if killed > 0 {
                answer.push(',');
            }
            let _ = write!(answer, "{id}");
            killed += 1;
        }
    }
    answer.push_str("]}");
    Ok(answer)
}

const TRACE_USAGE: &str = "combat.trace on|off|<hit> [<player>]";

/// `combat.trace on|off|<hit> [<player>]`: traces a player's hits (each hit it deals or takes is kept, the last 16,
/// and followed by one chat line to the game master who asked), stops (the log is freed), or shows a kept hit's full
/// breakdown (the answer's lines).
///
/// Source: plan D93.
pub const TRACE: CommandSpec = CommandSpec {
    name: "combat.trace",
    aliases: &["trace"],
    summary: "Traces a player's hits in the chat, stops, or shows one hit's full breakdown.",
    params: const {
        &[
            Param::required("mode", ParamKind::Word, "`on`, `off`, or a hit's number"),
            Param::optional("player", ParamKind::Player, "whose hits (in game: yourself)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Generic,
    handler: trace_command,
};

fn trace_command(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(TRACE_USAGE);
    let args = call.args();
    let player = target_player(ctx, args.required("player").map_err(usage)?)?;
    let watcher = match call.caller {
        Caller::Player(key) => Some(key),
        Caller::Operator => None,
    };
    match args.required("mode").map_err(usage)? {
        "on" => {
            trace::set(ctx, player, true, watcher);
            Ok("{\"trace\":true}".to_owned())
        }
        "off" => {
            trace::set(ctx, player, false, None);
            Ok("{\"trace\":false}".to_owned())
        }
        number => {
            let number = number.parse::<u32>().map_err(|_| CommandError::Usage(TRACE_USAGE))?;
            let log = ctx
                .player(player)
                .and_then(|p| p.fight.trace.as_ref())
                .ok_or(CommandError::Refused("the player is not traced"))?;
            let text = log.get(number).ok_or(CommandError::NotFound("hit"))?;
            let mut answer = String::from("[");
            for (index, line) in text.lines().enumerate() {
                if index > 0 {
                    answer.push(',');
                }
                quote(&mut answer, line);
            }
            answer.push(']');
            Ok(answer)
        }
    }
}

const EXPLAIN_USAGE: &str = "combat.explain <attacker> <target> <skill> [<rolls>] [<mate>]";

/// `combat.explain <attacker> <target> <skill> [<rolls>]`: one hit of a player on a monster of its instance (`target`:
/// its client ID) or on another player (`target`: a name), with a skill it may or may not know, run on the live world
/// without changing it, answered as JSON (`"schema": 1`: the outcome, the named values, every stage, modifier and
/// roll). `rolls`: `expected` (default: lands, no crit, no procs, the middle of every range), `min`, `max`, `crit`
/// (expected with a crit), `seeded` (drawn from a copy of the shard's generator). `mate` (`pet` or `partner`): the
/// attacker's team member of that kind on its map hits instead (D120; skill `0`: its basic attack), a monster only.
///
/// Source: plan D93.
pub const EXPLAIN: CommandSpec = CommandSpec {
    name: "combat.explain",
    aliases: &[],
    summary: "Explains one hit on the live world as JSON, without changing anything.",
    params: const {
        &[
            Param::required("attacker", ParamKind::Player, "the attacking player"),
            Param::required(
                "target",
                ParamKind::Word,
                "a monster's client ID on its map, or a player's name",
            ),
            Param::required("skill", ParamKind::Integer, "the skill's number"),
            Param::optional(
                "rolls",
                ParamKind::Choice(&["expected", "min", "max", "crit", "seeded"]),
                "how the rolls go (default expected)",
            ),
            Param::optional(
                "mate",
                ParamKind::Choice(&["pet", "partner"]),
                "the attacker's companion of this kind hits instead (skill 0: its basic attack)",
            ),
        ]
    },
    access: Access {
        role: Role::GameMaster,
        changes_state: false,
    },
    reach: Reach::Find,
    chat: ChatForm::Generic,
    handler: explain,
};

fn explain(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(EXPLAIN_USAGE);
    let args = call.args();
    let attacker = target_player(ctx, args.required("attacker").map_err(usage)?)?;
    let instance = ctx
        .player(attacker)
        .and_then(game_api::Player::instance)
        .ok_or(CommandError::Refused("the attacker stands on no map"))?;
    let named = args.required("target").map_err(usage)?;
    let target = match named.parse::<u32>() {
        Ok(id) => ctx
            .world()
            .entity_by_client_id(instance, game_api::EntityKind::Monster, game_api::ClientId::new(id))
            .ok_or(CommandError::NotFound("monster"))?,
        Err(_) => Entity::Player(by_name(ctx, named).ok_or(CommandError::NotFound("target"))?),
    };
    let skill = SkillVnum::new(args.required_number::<u16>("skill").map_err(usage)?);
    let hitter = match args.get("mate") {
        Some(kind) => {
            let kind = game_api::CompanionKind::from_name(kind).ok_or(CommandError::Usage(EXPLAIN_USAGE))?;
            let mate = ctx
                .player(attacker)
                .and_then(game_api::Player::companions)
                .and_then(|c| c.team(kind))
                .and_then(game_api::Companion::mate)
                .filter(|&mate| ctx.mate(mate).is_some())
                .ok_or(CommandError::NotFound("mate"))?;
            if !matches!(target, Entity::Monster(_)) {
                return Err(CommandError::Refused("a companion hits monsters only"));
            }
            Entity::Mate(mate)
        }
        None => Entity::Player(attacker),
    };
    let basic = matches!(hitter, Entity::Mate(_)) && skill.get() == 0;
    if !basic && ctx.view::<Reads>().skill(skill).is_none() {
        return Err(CommandError::NotFound("skill"));
    }
    let weapon = if basic { Weapon::Basic } else { Weapon::Skill(skill) };
    let rolls = args.get("rolls").unwrap_or("expected");
    let draw = match rolls {
        "min" => Draw::Forced(Forced::MIN),
        "max" => Draw::Forced(Forced::MAX),
        "crit" => Draw::Forced(Forced {
            crit: true,
            ..Forced::EXPECTED
        }),
        "seeded" => Draw::Copy,
        _ => Draw::Forced(Forced::EXPECTED),
    };
    let struck = hit::strike(ctx, hitter, target, weapon, draw, true)
        .ok_or(CommandError::Refused("no hit between these two"))?;
    let outcome = struck.outcome;
    let names = format!(
        "{} -> {}",
        trace::name(ctx.world(), hitter),
        trace::name(ctx.world(), target)
    );
    let sources = trace::Sources {
        ctx,
        attacker: hitter,
        target,
        skill: (!basic).then_some(skill),
    };
    let v = outcome.values;
    let mut out = String::from("{\"schema\":1,\"hit\":");
    quote(&mut out, &names);
    let _ = write!(out, ",\"skill\":{},\"rolls\":", skill.get());
    quote(&mut out, rolls);
    out.push_str(",\"landing\":");
    quote(&mut out, outcome.landing.name());
    let _ = write!(
        out,
        ",\"damage\":{},\"hp_loss\":{},\"values\":{{\"roll\":{},\"base\":{},\"defence\":{},\"physical\":{},\
         \"level_correction\":{},\"morale\":{},\"physical_after_b\":{},\"element\":{},\"sum\":{},\"total\":{}}}",
        outcome.damage,
        outcome.hp_loss,
        v.roll,
        v.base,
        v.defence,
        v.physical,
        v.level_correction,
        v.morale,
        v.physical_after_b,
        v.element,
        v.sum,
        v.total
    );
    let (mut stages, mut modifiers, mut rolled) = (String::new(), String::new(), String::new());
    for event in struck.trace.iter().flat_map(|trace| trace.events.iter()) {
        match event {
            Event::Stage(stage) => {
                comma(&mut stages);
                stages.push_str("{\"step\":");
                quote(&mut stages, stage.step.name());
                let _ = write!(stages, ",\"output\":{},\"rounding\":", stage.output);
                quote(&mut stages, stage.rounding.name());
                stages.push_str(",\"inputs\":{");
                for (index, input) in stage.inputs.iter().enumerate() {
                    if index > 0 {
                        stages.push(',');
                    }
                    quote(&mut stages, input.name);
                    let _ = write!(stages, ":{}", input.value);
                }
                stages.push_str("}}");
            }
            Event::Modifier(modifier) => {
                comma(&mut modifiers);
                modifiers.push_str("{\"step\":");
                quote(&mut modifiers, modifier.step.name());
                modifiers.push_str(",\"side\":");
                quote(&mut modifiers, modifier.source.side.name());
                let _ = write!(
                    modifiers,
                    ",\"layer\":{},\"index\":{},\"target\":",
                    modifier.source.layer, modifier.source.index
                );
                quote(&mut modifiers, modifier.target.name());
                let _ = write!(modifiers, ",\"value\":{},\"via\":", modifier.value);
                quote(&mut modifiers, modifier.via.name());
                modifiers.push_str(",\"verification\":");
                quote(&mut modifiers, modifier.status.map_or("-", effects::Verification::name));
                if let Some(resolved) = sources.resolve(modifier.source) {
                    modifiers.push_str(",\"source\":");
                    quote(&mut modifiers, &resolved.source);
                    modifiers.push_str(",\"text\":");
                    quote(&mut modifiers, &resolved.text);
                }
                modifiers.push('}');
            }
            Event::Roll(roll) => {
                comma(&mut rolled);
                rolled.push_str("{\"kind\":");
                quote(&mut rolled, roll.kind.name());
                let _ = write!(
                    rolled,
                    ",\"low\":{},\"high\":{},\"value\":{}",
                    roll.low, roll.high, roll.value
                );
                // A proc's roll names what rolled, as a modifier does.
                if let Some(resolved) = roll.source.and_then(|source| sources.resolve(source)) {
                    rolled.push_str(",\"source\":");
                    quote(&mut rolled, &resolved.source);
                    rolled.push_str(",\"text\":");
                    quote(&mut rolled, &resolved.text);
                }
                rolled.push('}');
            }
        }
    }
    let _ = write!(
        out,
        ",\"stages\":[{stages}],\"modifiers\":[{modifiers}],\"rolls_drawn\":[{rolled}]}}"
    );
    Ok(out)
}

/// A comma before every element but the first.
fn comma(out: &mut String) {
    if !out.is_empty() {
        out.push(',');
    }
}

/// `text` as a JSON string.
fn quote(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// The player a command names: its shard's player of that name, else [`CommandError::NotFound`].
fn target_player(ctx: &Ctx<'_>, name: &str) -> Result<PlayerKey, CommandError> {
    by_name(ctx, name).ok_or(CommandError::NotFound("player"))
}

/// The player of the shard named `name`, without case.
fn by_name(ctx: &Ctx<'_>, name: &str) -> Option<PlayerKey> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
}

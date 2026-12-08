//! The rewards system's commands (`docs/spec/toolkit/commands.md`; plan, "GM commands"): `player.level` (`$level`),
//! `player.xp` (`$xp`), `player.hero_level` (`$hlvl`) and `player.job_level` (`$jlvl`)
//! (`docs/spec/rewards/experience.md` §5).

use crate::Reads;
use crate::experience::{self, Experience, Gains};
use game_api::{
    Access, Audience, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Entity, Event, Param, ParamKind,
    PlayerKey, Reach, Registrar, Role,
};
use packets::entity::EntityRef;
use packets::monsters::EntityEffect;

/// Registers the commands.
pub fn register(r: &mut Registrar<'_>) {
    r.command(LEVEL);
    r.command(XP);
    r.command(HERO_LEVEL);
    r.command(JOB_LEVEL);
    crate::economy::register(r);
}

const GM: Access = Access {
    role: Role::GameMaster,
    changes_state: true,
};

const LEVEL_USAGE: &str = "player.level <level> [<job level>] [<player>]";

/// `player.level <level> [<job level>] [<player>]`: sets the level (and the job level), each from 1 to its highest,
/// with no experience towards the next; `LevelChanged` (the sheet rebuilds), full HP and MP, `lev`.
///
/// Source: plan (`docs/plan/phase-5.md`, "GM commands").
pub const LEVEL: CommandSpec = CommandSpec {
    name: "player.level",
    aliases: &["level", "lvl"],
    summary: "Sets a player's level and job level.",
    params: const {
        &[
            Param::required("level", ParamKind::Integer, "the level"),
            Param::optional("job", ParamKind::Integer, "the job level"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Template("{player} is level {level}, job {job}."),
    handler: set_level,
};

fn set_level(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(LEVEL_USAGE);
    let args = call.args();
    let player = target_player(ctx, args.required("player").map_err(usage)?)?;
    let level = args.required_number::<u8>("level").map_err(usage)?;
    let job = args.number::<u8>("job").map_err(usage)?;
    let table = ctx.view::<Reads>().progression().experience();
    let adventurer = ctx
        .player(player)
        .is_some_and(|p| p.appearance.class == ids::Class::Adventurer);
    let max_job = if adventurer {
        table.max_adventurer_job_level
    } else {
        table.max_job_level
    };
    if !(1..=table.max_level).contains(&level) || job.is_some_and(|job| !(1..=max_job).contains(&job)) {
        return Err(CommandError::Refused("a level is outside 1 and the highest"));
    }
    let p = ctx.player_mut(player).ok_or(CommandError::NotFound("player"))?;
    p.levels.level = level;
    if let Some(job) = job {
        p.levels.job = job;
    }
    let (level, job_level) = (p.levels.level, p.levels.job);
    let earned = &mut p.progress_mut().earned;
    earned.level_xp = 0;
    if job.is_some() {
        earned.job_xp = 0;
    }
    experience::announce(
        ctx,
        player,
        Gains {
            levels: 1,
            ..Gains::default()
        },
    );
    Ok(format!(
        "{{\"player\":\"{}\",\"level\":{level},\"job\":{job_level}}}",
        name_of(ctx, player)
    ))
}

const XP_USAGE: &str = "player.xp <amount> [level|job|hero|card] [<player>]";

/// `player.xp <amount> [level|job|hero|card] [<player>]`: gives experience of one kind (level by default; `card`: to
/// the specialist card it is transformed with, task 6.3), with no rate, penalty or multiplier; levels up as a kill
/// would.
///
/// Source: plan (`docs/plan/phase-5.md`, "GM commands").
pub const XP: CommandSpec = CommandSpec {
    name: "player.xp",
    aliases: &["xp", "addxp"],
    summary: "Gives a player experience, job, hero or specialist card experience.",
    params: const {
        &[
            Param::required("amount", ParamKind::Integer, "how much"),
            Param::optional(
                "kind",
                ParamKind::Choice(&["level", "job", "hero", "card"]),
                "level (default), job, hero or card",
            ),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Template("{player} got {amount:n} {kind} XP: level {level}, job {job}, hero {hero}."),
    handler: give_xp,
};

fn give_xp(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(XP_USAGE);
    let args = call.args();
    let player = target_player(ctx, args.required("player").map_err(usage)?)?;
    let amount = args.required_number::<u64>("amount").map_err(usage)?;
    let kind = args.get("kind").unwrap_or("level");
    let gained = match kind {
        "level" => Experience {
            level: amount,
            ..Experience::default()
        },
        "job" => Experience {
            job: amount,
            ..Experience::default()
        },
        "hero" => Experience {
            hero: amount,
            ..Experience::default()
        },
        "card" => Experience {
            card: amount,
            ..Experience::default()
        },
        _ => return Err(CommandError::Usage(XP_USAGE)),
    };
    if ctx.player(player).is_some_and(|p| p.fight.is_dead()) {
        return Err(CommandError::Refused("the player is dead"));
    }
    // Card experience goes to the card the player is transformed with, found as a kill finds it.
    let view = ctx.view::<Reads>();
    if gained.card > 0
        && ctx
            .player(player)
            .is_none_or(|p| experience::card_level(view, p).is_none())
    {
        return Err(CommandError::Refused(
            "the player is not transformed with a specialist card",
        ));
    }
    experience::give(ctx, player, gained);
    let p = ctx.player(player).ok_or(CommandError::NotFound("player"))?;
    let earned = p.progress().earned;
    // Names hold only letters, digits, `_`, `*` and `-` (`persistence`), nothing JSON escapes; `kind` is one of four
    // words.
    Ok(format!(
        "{{\"player\":\"{}\",\"amount\":{amount},\"kind\":\"{kind}\",\"level\":{},\"level_xp\":{},\"job\":{},\
         \"job_xp\":{},\"hero\":{},\"hero_xp\":{}}}",
        p.name, p.levels.level, earned.level_xp, p.levels.job, earned.job_xp, p.levels.hero, earned.hero_xp
    ))
}

const HERO_LEVEL_USAGE: &str = "player.hero_level <level> [<player>]";

/// `player.hero_level <level> [<player>]`: sets the hero level, 0 to the content's highest, with no hero experience
/// towards the next; `LevelChanged` (the sheet rebuilds: `sc`, `stat`), full HP and MP, `lev`.
///
/// Source: reference server, its `hlevel` command (the hero level, its experience 0, full HP and MP, `stat`, `st`,
/// `sc`, `lev`; no message, no effect). It takes any byte: ours 0 to the content's highest hero level. Its role is a
/// game administrator's: ours a game master's, as every progress setter (D174).
pub const HERO_LEVEL: CommandSpec = CommandSpec {
    name: "player.hero_level",
    aliases: &["hlvl", "hlevel", "herolevel"],
    summary: "Sets a player's hero level (0 to the highest), its hero experience 0, full HP and MP.",
    params: const {
        &[
            Param::required("level", ParamKind::Integer, "the hero level, 0 to the highest"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Template("{player} is hero level {hero}."),
    handler: set_hero_level,
};

fn set_hero_level(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(HERO_LEVEL_USAGE);
    let args = call.args();
    let player = target_player(ctx, args.required("player").map_err(usage)?)?;
    let hero = args.required_number::<u8>("level").map_err(usage)?;
    let max = ctx.view::<Reads>().progression().experience().max_hero_level;
    if hero > max {
        return Err(CommandError::Refused("the hero level is above the highest"));
    }
    let p = ctx.player_mut(player).ok_or(CommandError::NotFound("player"))?;
    p.levels.hero = hero;
    p.progress_mut().earned.hero_xp = 0;
    ctx.emit(Event::LevelChanged { player });
    ctx.emit(Event::HealRequested {
        target: Entity::Player(player),
        hp: u32::MAX,
        mp: u32::MAX,
        healer: None,
    });
    experience::send_levels(ctx, player);
    Ok(format!("{{\"player\":\"{}\",\"hero\":{hero}}}", name_of(ctx, player)))
}

const JOB_LEVEL_USAGE: &str = "player.job_level <level> [<player>]";

/// `player.job_level <level> [<player>]`: sets the job level, 1 to the highest (an adventurer's own highest), with no
/// job experience towards the next; `LevelChanged` (the sheet rebuilds), `lev`, the job level-up effect to the map
/// (to the player alone when the others do not see it).
///
/// Source: reference server, its `jlevel` command (refuses 0 and, for an adventurer, above 20; the job level, its
/// experience 0, `lev`, `in` to the others, `gidx`, effect 8 in range). Not copied: it removes every learned skill and
/// gives back the class's first ones (the skills are the combat system's, `../combat/skills.md`); the `in` and `gidx`
/// (neither shows the job level).
pub const JOB_LEVEL: CommandSpec = CommandSpec {
    name: "player.job_level",
    aliases: &["jlvl", "jlevel", "joblvl", "joblevel"],
    summary: "Sets a player's job level (1 to the highest; an adventurer's at most its own highest), its job \
              experience 0.",
    params: const {
        &[
            Param::required("level", ParamKind::Integer, "the job level"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Template("{player} is job level {job}."),
    handler: set_job_level,
};

fn set_job_level(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(JOB_LEVEL_USAGE);
    let args = call.args();
    let player = target_player(ctx, args.required("player").map_err(usage)?)?;
    let job = args.required_number::<u8>("level").map_err(usage)?;
    let table = ctx.view::<Reads>().progression().experience();
    let adventurer = ctx
        .player(player)
        .is_some_and(|p| p.appearance.class == ids::Class::Adventurer);
    let max = if adventurer {
        table.max_adventurer_job_level
    } else {
        table.max_job_level
    };
    if !(1..=max).contains(&job) {
        return Err(CommandError::Refused("the job level is outside 1 and the highest"));
    }
    let p = ctx.player_mut(player).ok_or(CommandError::NotFound("player"))?;
    p.levels.job = job;
    p.progress_mut().earned.job_xp = 0;
    let (character, seen_on) = (p.character(), p.instance().filter(|_| !p.flags.invisible));
    ctx.emit(Event::LevelChanged { player });
    experience::send_levels(ctx, player);
    let effect = EntityEffect {
        entity: EntityRef::player(character),
        effect: experience::JOB_LEVEL_UP_EFFECT,
    };
    match seen_on {
        Some(instance) => ctx.broadcast(Audience::Map(instance), &effect),
        None => ctx.send(player, &effect),
    }
    Ok(format!("{{\"player\":\"{}\",\"job\":{job}}}", name_of(ctx, player)))
}

/// The player's name, for an answer. Names hold only letters, digits, `_`, `*` and `-` (`persistence`), nothing
/// JSON escapes.
fn name_of<'c>(ctx: &'c Ctx<'_>, player: PlayerKey) -> &'c str {
    ctx.player(player).map_or("", |p| &*p.name)
}

/// The player of the shard named `name`, without case.
fn target_player(ctx: &Ctx<'_>, name: &str) -> Result<PlayerKey, CommandError> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
        .ok_or(CommandError::NotFound("player"))
}

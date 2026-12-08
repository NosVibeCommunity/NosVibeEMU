//! The rewards system's commands (`docs/spec/toolkit/commands.md`; plan, "GM commands"): `player.level` (`$level`)
//! and `player.xp` (`$xp`).

use crate::Reads;
use crate::experience::{self, Experience, Gains};
use game_api::{
    Access, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Param, ParamKind, PlayerKey, Reach, Registrar, Role,
};

/// Registers the commands.
pub fn register(r: &mut Registrar<'_>) {
    r.command(LEVEL);
    r.command(XP);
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
    aliases: &["level"],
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
    chat: ChatForm::Generic,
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
    Ok(format!("{{\"level\":{level},\"job\":{job_level}}}"))
}

const XP_USAGE: &str = "player.xp <amount> [level|job|hero|card] [<player>]";

/// `player.xp <amount> [level|job|hero|card] [<player>]`: gives experience of one kind (level by default; `card`: to
/// the specialist card it is transformed with, task 6.3), with no rate, penalty or multiplier; levels up as a kill
/// would.
///
/// Source: plan (`docs/plan/phase-5.md`, "GM commands").
pub const XP: CommandSpec = CommandSpec {
    name: "player.xp",
    aliases: &["xp"],
    summary: "Gives a player experience, job, hero or specialist card experience.",
    params: const {
        &[
            Param::required("amount", ParamKind::Integer, "how much"),
            Param::optional("kind", ParamKind::Word, "level (default), job, hero or card"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Generic,
    handler: give_xp,
};

fn give_xp(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(XP_USAGE);
    let args = call.args();
    let player = target_player(ctx, args.required("player").map_err(usage)?)?;
    let amount = args.required_number::<u64>("amount").map_err(usage)?;
    let gained = match args.get("kind").unwrap_or("level") {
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
    Ok(format!(
        "{{\"level\":{},\"level_xp\":{},\"job\":{},\"job_xp\":{},\"hero\":{},\"hero_xp\":{}}}",
        p.levels.level, earned.level_xp, p.levels.job, earned.job_xp, p.levels.hero, earned.hero_xp
    ))
}

/// The player of the shard named `name`, without case.
fn target_player(ctx: &Ctx<'_>, name: &str) -> Result<PlayerKey, CommandError> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
        .ok_or(CommandError::NotFound("player"))
}

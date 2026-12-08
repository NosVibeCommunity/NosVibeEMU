//! The companions system's commands (`docs/spec/toolkit/commands.md`; plan D127): `mate.add` (`$mate`), `mate.remove`
//! and `mate.level`. A companion is named by its kind and slot (`pet 0`, `partner 2`): slots are per kind.

use crate::{Reads, look, team};
use game_api::{
    Access, ChatForm, ChatList, CommandCall, CommandError, CommandSpec, Companion, CompanionKind, CompanionRef, Ctx,
    Event, Param, ParamKind, Player, PlayerKey, Reach, Registrar, Role,
};
use ids::MonsterVnum;

/// Registers the commands.
pub fn register(r: &mut Registrar<'_>) {
    r.command(ADD);
    r.command(REMOVE);
    r.command(LEVEL);
    r.command(LIST);
}

const LIST_USAGE: &str = "mate.list [<player>]";

/// `mate.list [<player>]`: a player's companions, by kind then slot, each as `mate.add` answers it (its mate's client
/// ID on the map, `null` in the kennel). Changes nothing (the scenarios' `p:mate(kind)`).
pub const LIST: CommandSpec = CommandSpec {
    name: "mate.list",
    aliases: &[],
    summary: "Lists a player's pets and partners.",
    params: const { &[Param::optional("player", ParamKind::Player, "who (in game: yourself)")] },
    access: Access {
        role: Role::GameMaster,
        changes_state: false,
    },
    reach: Reach::Find,
    chat: ChatForm::List(ChatList::new(
        "{kind} {slot}: monster {vnum} lv {level}, team {in_team:yesno}",
        "No companion.",
    )),
    handler: list,
};

fn list(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let args = call.args();
    let player = by_name(
        ctx,
        args.required("player").map_err(|_| CommandError::Usage(LIST_USAGE))?,
    )
    .ok_or(CommandError::NotFound("player"))?;
    let all: Vec<CompanionRef> = ctx
        .player(player)
        .and_then(Player::companions)
        .map(|c| c.all().iter().map(Companion::at).collect())
        .unwrap_or_default();
    let answers: Vec<String> = all.into_iter().map(|at| answer(ctx, player, at)).collect();
    Ok(format!("[{}]", answers.join(",")))
}

const KINDS: &[&str] = &["pet", "partner"];

const ADD_USAGE: &str = "mate.add <vnum> [<level>] [pet|partner] [team|kennel] [<player>]";

/// `mate.add <vnum> [<level>] [pet|partner] [team|kennel] [<player>]`: gives a player a companion of a monster, in
/// the lowest free slot of its kind, at full loyalty, HP and MP (its monster's maxima until the companion's own
/// sheet exists, task 6.5). It joins the team unless `kennel` is asked, another of its kind is in the team, or its
/// level is above its owner's; `team` refuses then. Refused past the character's limit of its kind.
///
/// Source: plan (`docs/plan/phase-6.md`, "GM commands"; companions come only from this command until the Miniland
/// exists).
pub const ADD: CommandSpec = CommandSpec {
    name: "mate.add",
    aliases: &["mate", "addmate"],
    summary: "Gives a player a pet or a partner.",
    params: const {
        &[
            Param::required("vnum", ParamKind::Integer, "the monster"),
            Param::optional("level", ParamKind::Integer, "1 to the content's highest (default 1)"),
            Param::optional("kind", ParamKind::Choice(KINDS), "`pet` (default) or `partner`"),
            Param::optional(
                "where",
                ParamKind::Choice(&["team", "kennel"]),
                "`team` or `kennel` (default: the team when it may join)",
            ),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: Access {
        role: Role::GameMaster,
        changes_state: true,
    },
    reach: Reach::Find,
    chat: ChatForm::Template("{player} got {kind} {vnum} lv {level} (slot {slot})."),
    handler: add,
};

fn add(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(ADD_USAGE);
    let args = call.args();
    let player = by_name(ctx, args.required("player").map_err(usage)?).ok_or(CommandError::NotFound("player"))?;
    let vnum = MonsterVnum::new(args.required_number("vnum").map_err(usage)?);
    let level: u8 = args.number("level").map_err(usage)?.unwrap_or(1);
    let kind = kind_of(args.get("kind").unwrap_or("pet")).ok_or(CommandError::Usage(ADD_USAGE))?;
    let place = args.get("where");
    let view = ctx.view::<Reads>();
    let limits = *view.companions().limits();
    if level == 0 || level > limits.max_level {
        return Err(CommandError::Usage(ADD_USAGE));
    }
    if view.monster(vnum).is_none() {
        return Err(CommandError::NotFound("monster"));
    }
    let (hp, mp) = crate::sheet::starting_vitals(ctx, vnum, kind == CompanionKind::Partner, level);
    let p = ctx.player(player).ok_or(CommandError::NotFound("player"))?;
    let mate_limits = p.progress().mate_limits;
    let owner_level = p.levels.level;
    let slot = p
        .companions()
        .map_or(Some(0), |c| c.free_slot(kind, mate_limits))
        .filter(|&slot| slot < mate_limits.of(kind))
        .ok_or(CommandError::Refused("every slot of its kind is taken"))?;
    let team_free = p.companions().is_none_or(|c| c.team(kind).is_none());
    let may_join = team_free && level <= owner_level;
    let join = match place {
        Some("team") if !team_free => return Err(CommandError::Refused("another of its kind is in the team")),
        Some("team") if !may_join => return Err(CommandError::Refused("its level is above its owner's")),
        Some("team") => true,
        Some(_) => false,
        None => may_join,
    };
    let at = CompanionRef::new(kind, slot);
    let record = Companion::new(at, vnum, level, 0, limits.max_loyalty, (hp, mp), None, false, 0);
    let companions = ctx
        .player_mut(player)
        .map(Player::companions_mut)
        .ok_or(CommandError::NotFound("player"))?;
    companions
        .insert(record, mate_limits)
        .map_err(|_| CommandError::Refused("the slot is taken"))?;
    ctx.emit(Event::CompanionChanged { player, companion: at });
    if join {
        team::join_team(ctx, player, at);
    } else {
        look::send_window(ctx, player, at);
    }
    Ok(answer(ctx, player, at))
}

const REMOVE_USAGE: &str = "mate.remove <pet|partner> <slot> [<player>]";

/// `mate.remove <pet|partner> <slot> [<player>]`: takes a companion away (off the map first, `out 2`). Refused
/// while a partner wears equipment (taken off first: task 6.5's rules).
///
/// Source: plan (`docs/plan/phase-6.md`, "GM commands").
pub const REMOVE: CommandSpec = CommandSpec {
    name: "mate.remove",
    aliases: &[],
    summary: "Takes a pet or a partner away from a player.",
    params: const {
        &[
            Param::required("kind", ParamKind::Choice(KINDS), "`pet` or `partner`"),
            Param::required("slot", ParamKind::Integer, "its slot"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: Access {
        role: Role::GameMaster,
        changes_state: true,
    },
    reach: Reach::Find,
    chat: ChatForm::Template("Removed {player}'s {kind} {slot}."),
    handler: remove,
};

fn remove(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let (player, at) = named(ctx, &call, REMOVE_USAGE)?;
    let p = ctx.player(player).ok_or(CommandError::NotFound("player"))?;
    let record = p
        .companions()
        .and_then(|c| c.get(at))
        .ok_or(CommandError::NotFound("companion"))?;
    if record.is_partner() && p.items().partner(at.slot).next().is_some() {
        return Err(CommandError::Refused("its equipment is worn: take it off first"));
    }
    let in_team = record.in_team;
    let answer = answer(ctx, player, at);
    if in_team {
        team::leave_team(ctx, player, at);
    }
    if let Some(companions) = ctx.player_mut(player).map(Player::companions_mut) {
        companions.remove(at);
    }
    ctx.emit(Event::CompanionChanged { player, companion: at });
    look::send_windows(ctx, player, None);
    Ok(answer)
}

const LEVEL_USAGE: &str = "mate.level <pet|partner> <slot> <level> [<player>]";

/// `mate.level <pet|partner> <slot> <level> [<player>]`: sets a companion's level (its experience to 0); its window
/// and the party list again.
///
/// Source: plan (`docs/plan/phase-6.md`, "GM commands").
pub const LEVEL: CommandSpec = CommandSpec {
    name: "mate.level",
    aliases: &[],
    summary: "Sets a pet's or a partner's level.",
    params: const {
        &[
            Param::required("kind", ParamKind::Choice(KINDS), "`pet` or `partner`"),
            Param::required("slot", ParamKind::Integer, "its slot"),
            Param::required("level", ParamKind::Integer, "1 to the content's highest"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: Access {
        role: Role::GameMaster,
        changes_state: true,
    },
    reach: Reach::Find,
    chat: ChatForm::Template("{player}'s {kind} {slot} is level {level}."),
    handler: level,
};

fn level(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let (player, at) = named(ctx, &call, LEVEL_USAGE)?;
    let level: u8 = call
        .args()
        .required_number("level")
        .map_err(|_| CommandError::Usage(LEVEL_USAGE))?;
    if level == 0 || level > ctx.view::<Reads>().companions().limits().max_level {
        return Err(CommandError::Usage(LEVEL_USAGE));
    }
    let record = ctx
        .player_mut(player)
        .map(Player::companions_mut)
        .and_then(|c| c.get_mut(at))
        .ok_or(CommandError::NotFound("companion"))?;
    record.level = level;
    record.xp = 0;
    let on_map = record.mate().is_some();
    crate::sheet::rebuild_companion(ctx, player, at);
    ctx.emit(Event::CompanionChanged { player, companion: at });
    look::send_window(ctx, player, at);
    if on_map {
        look::send_party(ctx, player);
    }
    Ok(answer(ctx, player, at))
}

/// The player and the companion a command names.
fn named(
    ctx: &Ctx<'_>,
    call: &CommandCall<'_>,
    usage: &'static str,
) -> Result<(PlayerKey, CompanionRef), CommandError> {
    let args = call.args();
    let bad = |_| CommandError::Usage(usage);
    let player = by_name(ctx, args.required("player").map_err(bad)?).ok_or(CommandError::NotFound("player"))?;
    let kind = kind_of(args.required("kind").map_err(bad)?).ok_or(CommandError::Usage(usage))?;
    let slot: u8 = args.required_number("slot").map_err(bad)?;
    Ok((player, CompanionRef::new(kind, slot)))
}

fn kind_of(name: &str) -> Option<CompanionKind> {
    CompanionKind::from_name(name)
}

/// A companion as JSON: its player's name, its kind, slot, monster, level, experience, loyalty, HP, MP, team mark and its mate's client
/// ID on the map (`null` off it).
fn answer(ctx: &Ctx<'_>, player: PlayerKey, at: CompanionRef) -> String {
    let world = ctx.world();
    let Some(record) = world
        .player(player)
        .and_then(Player::companions)
        .and_then(|c| c.get(at))
    else {
        return "null".to_owned();
    };
    let mate = record
        .mate()
        .and_then(|mate| world.mate(mate))
        .map_or_else(|| "null".to_owned(), |mate| mate.client_id().get().to_string());
    // Names hold only letters, digits, `_`, `*` and `-` (`persistence`), nothing JSON escapes.
    let name = world.player(player).map_or("", |p| &*p.name);
    format!(
        "{{\"player\":\"{name}\",\"kind\":\"{}\",\"slot\":{},\"vnum\":{},\"level\":{},\"xp\":{},\"loyalty\":{},\"hp\":{},\"mp\":{},\
         \"in_team\":{},\"mate\":{mate}}}",
        at.kind.name(),
        at.slot,
        record.vnum,
        record.level,
        record.xp,
        record.loyalty,
        record.hp,
        record.mp,
        record.in_team
    )
}

/// The player of the shard named `name`, without case.
fn by_name(ctx: &Ctx<'_>, name: &str) -> Option<PlayerKey> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
}

//! The specialists system's commands (`docs/spec/toolkit/commands.md`; plan D127): `sp.set` (`$sp`) and `sp.points`
//! (`$sppoints`).

use crate::{Reads, points};
use game_api::items::{
    ItemEvent, ItemEventKind, ItemPlace, MAX_SPECIALIST_LEVEL, MIN_SPECIALIST_LEVEL, PointKind, SpecialistProgress,
};
use game_api::{
    Access, Caller, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Event, Param, ParamKind, PlayerKey, Reach,
    Registrar, Role,
};
use ids::{EquipSlot, ItemKind};

/// Registers the commands.
pub fn register(r: &mut Registrar<'_>) {
    r.command(SET);
    r.command(POINTS);
}

const SET_USAGE: &str = "sp.set level <1-99> | xp <n> | points <attack> <defence> <element> <hp> | wings <design> | \
                         agility <0-100> [<player>] [mate=<partner slot>]";

/// `sp.set <what> <values...> [<player>]`: changes the worn specialist card's progress: its level, its experience,
/// the points spent on each kind, its wings' design. The card's item event `changed` is logged and
/// [`Event::ItemChanged`] emitted (the sheet, the look, `slinfo`). Spending is not checked against the free points:
/// a game master sets what it wants (`docs/spec/specialists/cards.md` §3).
///
/// `agility <n>` sets a partner card's agility (0 to 100): the card of the partner of `mate` (its slot; the team
/// partner's without it), task 6.5.
///
/// Source: plan (`docs/plan/phase-6.md`, "GM commands").
pub const SET: CommandSpec = CommandSpec {
    name: "sp.set",
    aliases: &["sp"],
    summary: "Sets the worn specialist card's level, experience, spent points or wings.",
    params: const {
        &[
            Param::required("what", ParamKind::Word, "`level`, `xp`, `points`, `wings` or `agility`"),
            Param::required(
                "value",
                ParamKind::Integer,
                "the level, experience, design, or attack points",
            ),
            Param::optional("defence", ParamKind::Integer, "`points`: defence points"),
            Param::optional("element", ParamKind::Integer, "`points`: element points"),
            Param::optional("hp", ParamKind::Integer, "`points`: HP and MP points"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
            Param::optional(
                "mate",
                ParamKind::Integer,
                "`agility`: the partner's slot (default: the team partner)",
            ),
        ]
    },
    access: Access {
        role: Role::GameMaster,
        changes_state: true,
    },
    reach: Reach::Find,
    chat: ChatForm::Generic,
    handler: set,
};

fn set(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(SET_USAGE);
    let args = call.args();
    let player = by_name(ctx, args.required("player").map_err(usage)?).ok_or(CommandError::NotFound("player"))?;
    if args.required("what").map_err(usage)? == "agility" {
        return set_agility(ctx, &call, player);
    }
    let place = ItemPlace::Worn(EquipSlot::Specialist);
    let view = ctx.view::<Reads>();
    let card = ctx
        .player(player)
        .and_then(|p| p.items().get(place))
        .ok_or(CommandError::Refused("no specialist card worn"))?;
    let stats = view
        .item(card.vnum)
        .ok_or(CommandError::Refused("the card's definition is gone (inert)"))?;
    if stats.kind != ItemKind::Specialist || stats.specialist.is_some_and(|s| s.partner) {
        return Err(CommandError::Refused("not a player's specialist card"));
    }
    let mut progress = card.specialist();
    match args.required("what").map_err(usage)? {
        "level" => {
            let level: u8 = args.required_number("value").map_err(usage)?;
            if !(MIN_SPECIALIST_LEVEL..=MAX_SPECIALIST_LEVEL).contains(&level) {
                return Err(CommandError::Usage(SET_USAGE));
            }
            progress.level = level;
            progress.xp = 0;
        }
        "xp" => progress.xp = args.required_number("value").map_err(usage)?,
        "points" => {
            for (kind, name) in PointKind::ALL.into_iter().zip(["value", "defence", "element", "hp"]) {
                progress.points[kind as usize] = args.required_number(name).map_err(usage)?;
            }
        }
        "wings" => progress.wings = args.required_number("value").map_err(usage)?,
        _ => return Err(CommandError::Usage(SET_USAGE)),
    }
    write(ctx, player, place, progress, call.caller);
    Ok(answer(&progress))
}

/// Writes a card's progress, logs its item event and emits [`Event::ItemChanged`].
fn write(ctx: &mut Ctx<'_>, player: PlayerKey, place: ItemPlace, progress: SpecialistProgress, caller: Caller) {
    let source: Box<str> = match caller {
        Caller::Player(key) => match ctx.player(key) {
            Some(p) => format!("command sp.set by {}", p.character()).into(),
            None => "command sp.set by operator".into(),
        },
        Caller::Operator => "command sp.set by operator".into(),
    };
    let now = ctx.now();
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    let Some(card) = p.items_mut().get_mut(place) else {
        return;
    };
    card.set_specialist(progress);
    let (instance, vnum, amount) = (card.id, card.vnum, card.amount);
    p.items_mut().log(ItemEvent {
        at: now,
        kind: ItemEventKind::Changed,
        item: Some(instance),
        vnum,
        amount,
        source,
        detail: Some(answer(&progress).into()),
    });
    ctx.emit(Event::ItemChanged { player, instance });
}

/// `sp.set agility <n> [mate=<slot>]`: a partner card's agility, at most 100.
fn set_agility(ctx: &mut Ctx<'_>, call: &CommandCall<'_>, player: PlayerKey) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(SET_USAGE);
    let args = call.args();
    let agility: u8 = args.required_number("value").map_err(usage)?;
    let p = ctx.player(player).ok_or(CommandError::NotFound("player"))?;
    let slot = match args.number::<u8>("mate").map_err(usage)? {
        Some(slot) => slot,
        None => p
            .companions()
            .and_then(|c| c.team(game_api::CompanionKind::Partner))
            .map(|record| record.at().slot)
            .ok_or(CommandError::Refused("no partner in the team"))?,
    };
    let place = ItemPlace::Partner {
        mate: slot,
        part: ids::PartnerPart::Specialist,
    };
    let card = p
        .items()
        .get(place)
        .ok_or(CommandError::Refused("the partner wears no card"))?;
    let mut progress = card.partner();
    progress.agility = agility.min(game_api::items::MAX_AGILITY);
    let source: Box<str> = match call.caller {
        Caller::Player(key) => match ctx.player(key) {
            Some(p) => format!("command sp.set by {}", p.character()).into(),
            None => "command sp.set by operator".into(),
        },
        Caller::Operator => "command sp.set by operator".into(),
    };
    let now = ctx.now();
    let p = ctx.player_mut(player).ok_or(CommandError::NotFound("player"))?;
    let card = p
        .items_mut()
        .get_mut(place)
        .ok_or(CommandError::Refused("the partner wears no card"))?;
    card.set_partner(progress);
    let (instance, vnum, amount) = (card.id, card.vnum, card.amount);
    let detail = format!("{{\"agility\":{}}}", progress.agility);
    p.items_mut().log(ItemEvent {
        at: now,
        kind: ItemEventKind::Changed,
        item: Some(instance),
        vnum,
        amount,
        source,
        detail: Some(detail.clone().into()),
    });
    ctx.emit(Event::ItemChanged { player, instance });
    Ok(detail)
}

/// A card's progress as JSON.
fn answer(progress: &SpecialistProgress) -> String {
    let [a, d, e, h] = progress.points;
    format!(
        "{{\"level\":{},\"xp\":{},\"points\":[{a},{d},{e},{h}],\"wings\":{}}}",
        progress.level, progress.xp, progress.wings
    )
}

const POINTS_USAGE: &str = "sp.points <normal> [<additional>] [<player>]";

/// `sp.points <normal> [<additional>] [<player>]`: sets the specialist point pools (the additional one kept when not
/// given), `sp` after it.
///
/// Source: plan (`docs/plan/phase-6.md`, "GM commands").
pub const POINTS: CommandSpec = CommandSpec {
    name: "sp.points",
    aliases: &["sppoints"],
    summary: "Sets a player's specialist point pools.",
    params: const {
        &[
            Param::required(
                "normal",
                ParamKind::Integer,
                "the daily points, 0 to the content's most",
            ),
            Param::optional(
                "additional",
                ParamKind::Integer,
                "the additional points, 0 to the content's most (default: unchanged)",
            ),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: Access {
        role: Role::GameMaster,
        changes_state: true,
    },
    reach: Reach::Find,
    chat: ChatForm::Generic,
    handler: set_points,
};

fn set_points(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(POINTS_USAGE);
    let args = call.args();
    let player = by_name(ctx, args.required("player").map_err(usage)?).ok_or(CommandError::NotFound("player"))?;
    let normal: u32 = args.required_number("normal").map_err(usage)?;
    let additional: Option<u32> = args.number("additional").map_err(usage)?;
    let limits = ctx.view::<Reads>().specialists().points();
    if normal > limits.max_normal || additional.is_some_and(|a| a > limits.max_additional) {
        return Err(CommandError::Usage(POINTS_USAGE));
    }
    let p = ctx.player_mut(player).ok_or(CommandError::NotFound("player"))?;
    let pool = &mut p.progress_mut().points;
    pool.normal = normal;
    if let Some(additional) = additional {
        pool.additional = additional;
    }
    let pool = *pool;
    points::send(ctx, player);
    Ok(format!(
        "{{\"normal\":{},\"additional\":{},\"refilled_day\":{}}}",
        pool.normal, pool.additional, pool.refilled_day
    ))
}

/// The player of the shard named `name`, without case.
fn by_name(ctx: &Ctx<'_>, name: &str) -> Option<PlayerKey> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
}

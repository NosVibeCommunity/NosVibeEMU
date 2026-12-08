//! The specialists system's commands (`docs/spec/toolkit/commands.md`; plan D127): `sp.set` (`$sp`), `sp.points`
//! (`$sppoints`), and the reference server's `sp.level` (`$splvl`), `sp.perfection` (`$perf`) and `sp.cooldown`
//! (`$spcd`) (`docs/spec/specialists/cards.md` §3).

use crate::{Reads, points};
use game_api::items::{
    ItemEvent, ItemEventKind, ItemPlace, MAX_SPECIALIST_LEVEL, MIN_SPECIALIST_LEVEL, Perfection, PointKind,
    SpecialistProgress,
};
use game_api::{
    Access, Caller, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Event, Param, ParamKind, PlayerKey, Reach,
    Registrar, Role,
};
use ids::{EquipSlot, ItemKind};
use packets::entity::EntityRef;
use packets::monsters::EntityEffect;
use packets::specialists::SpecialistCooldown;

/// Registers the commands.
pub fn register(r: &mut Registrar<'_>) {
    r.command(SET);
    r.command(POINTS);
    r.command(LEVEL);
    r.command(PERFECTION);
    r.command(COOLDOWN);
}

const GM: Access = Access {
    role: Role::GameMaster,
    changes_state: true,
};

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
    // The progress (`level`, `xp`, `points`, `wings`), or a partner card's `agility`.
    chat: ChatForm::Template(
        "{player}'s card[: level {level}, XP {xp:n}, points {points:list}, wings {wings}][: agility {agility}].",
    ),
    handler: set,
};

fn set(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(SET_USAGE);
    let args = call.args();
    let player = by_name(ctx, args.required("player").map_err(usage)?).ok_or(CommandError::NotFound("player"))?;
    if args.required("what").map_err(usage)? == "agility" {
        return set_agility(ctx, &call, player);
    }
    let (place, mut progress) = worn_card(ctx, player)?;
    match args.required("what").map_err(usage)? {
        "level" => {
            let level: u8 = args.required_number("value").map_err(usage)?;
            progress = with_level(progress, level).ok_or(CommandError::Usage(SET_USAGE))?;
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
    write(ctx, player, place, progress, call.caller, SET.name);
    Ok(with_player(ctx, player, &answer(&progress)))
}

/// The player's worn specialist card (not a partner's, its definition present): its place and progress.
fn worn_card(ctx: &Ctx<'_>, player: PlayerKey) -> Result<(ItemPlace, SpecialistProgress), CommandError> {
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
    Ok((place, card.specialist()))
}

/// `progress` at `level` with no experience towards the next; `None` outside [`MIN_SPECIALIST_LEVEL`] and
/// [`MAX_SPECIALIST_LEVEL`].
#[must_use]
pub fn with_level(progress: SpecialistProgress, level: u8) -> Option<SpecialistProgress> {
    (MIN_SPECIALIST_LEVEL..=MAX_SPECIALIST_LEVEL)
        .contains(&level)
        .then_some(SpecialistProgress {
            level,
            xp: 0,
            ..progress
        })
}

/// `json` (an object) with the player's name first: `{"player":"<name>",...}`. Names hold only letters, digits, `_`,
/// `*` and `-` (`persistence`), nothing JSON escapes.
fn with_player(ctx: &Ctx<'_>, player: PlayerKey, json: &str) -> String {
    let name = ctx.player(player).map_or("", |p| &*p.name);
    let rest = json.strip_prefix('{').unwrap_or(json);
    if rest.starts_with('}') {
        format!("{{\"player\":\"{name}\"{rest}")
    } else {
        format!("{{\"player\":\"{name}\",{rest}")
    }
}

/// Writes a card's progress, logs its item event (from `command`) and emits [`Event::ItemChanged`].
fn write(
    ctx: &mut Ctx<'_>,
    player: PlayerKey,
    place: ItemPlace,
    progress: SpecialistProgress,
    caller: Caller,
    command: &str,
) {
    let source: Box<str> = match caller {
        Caller::Player(key) => match ctx.player(key) {
            Some(p) => format!("command {command} by {}", p.character()).into(),
            None => format!("command {command} by operator").into(),
        },
        Caller::Operator => format!("command {command} by operator").into(),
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
    Ok(with_player(ctx, player, &detail))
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
    aliases: &["sppoints", "setsp"],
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
    chat: ChatForm::Template("{player}'s SP points: {normal:n} + {additional:n}."),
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
    let json = format!(
        "{{\"normal\":{},\"additional\":{},\"refilled_day\":{}}}",
        pool.normal, pool.additional, pool.refilled_day
    );
    Ok(with_player(ctx, player, &json))
}

const LEVEL_USAGE: &str = "sp.level <1-99> [<player>]";

/// `sp.level <level> [<player>]`: the worn card's level, its experience 0 (`sp.set level`'s code); the job level-up
/// effect to the map (to the player alone when the others do not see it). The card's `ItemChanged` sends the rest
/// (`lev` while transformed with it, the sheet, `slinfo`).
///
/// Source: reference server, its `splevel` command (refuses 0 and a player without a card; the card's level, its
/// experience 0, `lev`, the card's skills, the skills' cooldowns ended, `in` to the others, `gidx`, effect 8 in range).
/// Not copied: the cooldowns ended (`sp.cooldown` and `skill.reset_cooldowns` do it), the `in` and `gidx` (neither
/// shows the card's level); the card's skills follow its level through `ItemChanged` (`../combat/skills.md`).
pub const LEVEL: CommandSpec = CommandSpec {
    name: "sp.level",
    aliases: &["splvl", "splevel"],
    summary: "Sets the worn specialist card's level (1 to 99), its experience 0.",
    params: const {
        &[
            Param::required("level", ParamKind::Integer, "the card's level, 1 to 99"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Template("{player}'s card {vnum} is level {level}."),
    handler: set_level,
};

fn set_level(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(LEVEL_USAGE);
    let args = call.args();
    let player = by_name(ctx, args.required("player").map_err(usage)?).ok_or(CommandError::NotFound("player"))?;
    let level: u8 = args.required_number("level").map_err(usage)?;
    let (place, progress) = worn_card(ctx, player)?;
    let progress = with_level(progress, level).ok_or(CommandError::Usage(LEVEL_USAGE))?;
    write(ctx, player, place, progress, call.caller, LEVEL.name);
    let p = ctx.player(player).ok_or(CommandError::NotFound("player"))?;
    let vnum = p.items().get(place).map_or(0, |card| card.vnum.get());
    let effect = EntityEffect {
        entity: EntityRef::player(p.character()),
        effect: JOB_LEVEL_UP_EFFECT,
    };
    match crate::points::audience(p, player) {
        Some(audience) => ctx.broadcast(audience, &effect),
        None => ctx.send(player, &effect),
    }
    Ok(with_player(
        ctx,
        player,
        &format!("{{\"vnum\":{vnum},\"level\":{level}}}"),
    ))
}

/// The job level-up effect a card's level change plays.
///
/// Source: reference server, its `splevel` command (`JobLevelUp`, 8).
pub const JOB_LEVEL_UP_EFFECT: u32 = 8;

const PERFECTION_USAGE: &str = "sp.perfection <count> <attack> <defence> <element> <hp_mp> <fire> <water> <light> \
                                <shadow> [<player>]";

/// The value names of `sp.perfection`, in the card's order ([`game_api::items::PerfectionKind`]).
const PERFECTION_VALUES: [&str; 8] = [
    "attack", "defence", "element", "hp_mp", "fire", "water", "light", "shadow",
];

/// `sp.perfection <count> <8 values> [<player>]`: the worn card's perfection: how many perfections succeeded (0 to
/// 100) and each value (0 to 50), in the card's order.
///
/// Source: reference server, its `sp perf` command (the stone upgrade count then the eight values, on the worn card,
/// refused without one; the card's stats refreshed); its values unchecked: ours within the content's perfection limits
/// (D139, `content::PERFECTION_LIMITS`). Its role: a game master on oneself, a game administrator on a target; ours a
/// game master either way (D174).
pub const PERFECTION: CommandSpec = CommandSpec {
    name: "sp.perfection",
    aliases: &["perf", "perfection"],
    summary: "Sets the worn specialist card's perfection: the count (0 to 100) and the eight values (0 to 50 each): \
              attack, defence, element, HP/MP, fire, water, light, shadow.",
    params: const {
        &[
            Param::required("count", ParamKind::Integer, "the perfections that succeeded, 0 to 100"),
            Param::required("attack", ParamKind::Integer, "attack, 0 to 50"),
            Param::required("defence", ParamKind::Integer, "defence, 0 to 50"),
            Param::required("element", ParamKind::Integer, "element, 0 to 50"),
            Param::required("hp_mp", ParamKind::Integer, "HP and MP, 0 to 50"),
            Param::required("fire", ParamKind::Integer, "fire resistance, 0 to 50"),
            Param::required("water", ParamKind::Integer, "water resistance, 0 to 50"),
            Param::required("light", ParamKind::Integer, "light resistance, 0 to 50"),
            Param::required("shadow", ParamKind::Integer, "shadow resistance, 0 to 50"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Template("{player}'s card {vnum} perfection: {count} done, values {values:list}."),
    handler: set_perfection,
};

/// A perfection from its count and values, each within the content's limits (`content::PERFECTION_LIMITS`: at most
/// 100 perfections, no value past 50); `None` past them.
#[must_use]
pub fn perfection(count: u16, values: [u16; 8]) -> Option<Perfection> {
    let [max_count, max_value] = content::PERFECTION_LIMITS;
    if count > max_count || values.iter().any(|&value| value > max_value) {
        return None;
    }
    Some(Perfection {
        count: u8::try_from(count).ok()?,
        values: values.map(|value| u8::try_from(value).unwrap_or(u8::MAX)),
    })
}

fn set_perfection(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(PERFECTION_USAGE);
    let args = call.args();
    let player = by_name(ctx, args.required("player").map_err(usage)?).ok_or(CommandError::NotFound("player"))?;
    let count: u16 = args.required_number("count").map_err(usage)?;
    let mut values = [0_u16; 8];
    for (value, name) in values.iter_mut().zip(PERFECTION_VALUES) {
        *value = args.required_number(name).map_err(usage)?;
    }
    let wanted = perfection(count, values).ok_or(CommandError::Usage(PERFECTION_USAGE))?;
    let (place, progress) = worn_card(ctx, player)?;
    let progress = SpecialistProgress {
        perfection: wanted,
        ..progress
    };
    write(ctx, player, place, progress, call.caller, PERFECTION.name);
    let vnum = ctx
        .player(player)
        .and_then(|p| p.items().get(place))
        .map_or(0, |card| card.vnum.get());
    let [a, d, e, h, f, w, l, s] = wanted.values;
    Ok(with_player(
        ctx,
        player,
        &format!(
            "{{\"vnum\":{vnum},\"count\":{},\"values\":[{a},{d},{e},{h},{f},{w},{l},{s}]}}",
            wanted.count
        ),
    ))
}

/// `sp.cooldown [<player>]`: the transformation's cooldown ended at once; `sd 0` to the player.
///
/// Source: reference server, its `spcd` command (the cooldown's end set to now, `sd 0`; on the caller only: a target is
/// ours). No chat line: the reference's tick that ends a cooldown says it, the command does not.
pub const COOLDOWN: CommandSpec = CommandSpec {
    name: "sp.cooldown",
    aliases: &["spcd"],
    summary: "Ends a player's specialist cooldown: it may transform again at once.",
    params: const { &[Param::optional("player", ParamKind::Player, "who (in game: yourself)")] },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Template("{player} may transform again."),
    handler: end_cooldown,
};

fn end_cooldown(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let args = call.args();
    let player = by_name(
        ctx,
        args.required("player")
            .map_err(|_| CommandError::Usage("sp.cooldown [<player>]"))?,
    )
    .ok_or(CommandError::NotFound("player"))?;
    let p = ctx.player_mut(player).ok_or(CommandError::NotFound("player"))?;
    let was = p.fight.specialist_ready.take().is_some();
    ctx.send(player, &SpecialistCooldown { seconds: 0 });
    Ok(with_player(ctx, player, &format!("{{\"was_cooling\":{was}}}")))
}

/// The player of the shard named `name`, without case.
fn by_name(ctx: &Ctx<'_>, name: &str) -> Option<PlayerKey> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
}

//! The game masters' item commands (`docs/spec/items/commands.md`; plan D68): `item.create` (`$item`), `item.shell`
//! (`$shell`), `item.runes` (`$runes`), `item.cellon` (`$cellon`) and `player.tattoo` (`$tattoo`), instead of the
//! upgrade systems until Phase 6; `player.items` (`$items`); and (`docs/plan/commands.md`, C.3) `item.clear`
//! (`$clearinv`), `item.remove` (`$removeitem`), `item.fairy` (`$fairylevel`) and `item.search` (`$searchitem`).
//!
//! Every command's target is the caller (in game) or `player=<name>`, always the last parameter, so a `$` line's
//! words fill the others by position. Draws use the shard's generator, so a scenario is deterministic; the answer
//! lists what was drawn. Every change is an item event (`created` or `changed`, with the command and the caller) in
//! the character's next save; a change of an item emits [`Event::ItemChanged`], of a tattoo [`Event::TattooChanged`]
//! (the stats system rebuilds the sheet), and the client gets the item's line again (`ivn`, or `equip` when worn).

use crate::{Reads, listing};
use content::{CellonOptionDef, ItemStats, Lang, Runes, ShellGrade, ShellKind, View};
use core::fmt::Write as _;
use game_api::items::{
    Added, CellonLine, ItemEvent, ItemEventKind, ItemInstance, ItemPlace, Lines, MAX_EQUIPMENT_UPGRADE, NoItemId,
    RuneLine, RuneLines, ShellLine, ShellLines, TATTOO_SLOTS, Tattoo,
};
use game_api::{
    Access, Audience, Caller, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Event, Param, ParamKind,
    PlayerKey, Reach, Registrar, Request, Rng, Role, search,
};
use ids::{
    CellonOptionId, EquipSlot, ItemKind, ItemVnum, Pocket, Rarity, ShellOptionId, SkillVnum, TextKey, TextTable,
};
use packets::world::FairyLook;
use rules::items::rarity;
use rules::items::{runes as rune_rules, shells as shell_rules};

/// The most upgrade of a specialist card: +20 (D138; the client's "Dragon Card Protection Scroll … level 15-19").
pub const MAX_SPECIALIST_UPGRADE: u8 = content::MAX_CARD_UPGRADE;

const GAME_MASTER: Access = Access {
    role: Role::GameMaster,
    changes_state: true,
};

const PLAYER: Param = Param::optional("player", ParamKind::Player, "the character's name (in game: yourself)");

const CREATE_USAGE: &str = "item.create <vnum> [amount] [rarity] [upgrade] [player=<name>]";
const SHELL_USAGE: &str = "item.shell <slot> random|clear|set [grade] [level] [option:value,...] [player=<name>]";
const RUNES_USAGE: &str = "item.runes <slot> <level>|random|clear [player=<name>]";
const CELLON_USAGE: &str = "item.cellon <slot> <option> <value> | <slot> clear [player=<name>]";
const TATTOO_USAGE: &str = "player.tattoo <skill> <level> | clear [<skill>] [player=<name>]";

const GRADES: &[&str] = &["c", "b", "a", "s", "pvp"];

/// Registers the item commands.
pub fn register(r: &mut Registrar<'_>) {
    r.command(CommandSpec {
        name: "item.create",
        aliases: &["item"],
        summary: "Creates an item in the first free slot of its pocket (onto an equal stack first), its rarity bonus \
                  rolled; answers the item's number, pocket and slot.",
        params: const {
            &[
                Param::required("vnum", ParamKind::Integer, "the item's number"),
                Param::optional("amount", ParamKind::Integer, "how many (default 1; wearables 1)"),
                Param::optional("rarity", ParamKind::Integer, "-2 to 8 (default 0)"),
                Param::optional("upgrade", ParamKind::Integer, "the upgrade (default the item's own)"),
                PLAYER,
            ]
        },
        access: GAME_MASTER,
        reach: Reach::Find,
        chat: ChatForm::Template(
            "Created {added} × {name} ({vnum})[ +{upgrade}][ r{rarity}] for {player}: {pocket} slot {slot}.",
        ),
        handler: create,
    });
    r.command(CommandSpec {
        name: "item.shell",
        aliases: &["shell"],
        summary: "Sets the shell lines of a weapon or armour: drawn from the content's draw table (random), cleared, \
                  or set option by option (set option:value,...).",
        params: const {
            &[
                Param::required(
                    "slot",
                    ParamKind::Word,
                    "a worn slot's name or an equipment pocket slot",
                ),
                Param::required(
                    "action",
                    ParamKind::Choice(&["random", "clear", "set"]),
                    "random, clear or set",
                ),
                Param::optional("grade", ParamKind::Choice(GRADES), "c, b, a, s or pvp"),
                Param::optional("level", ParamKind::Integer, "the shell's level (default the item's)"),
                Param::optional("lines", ParamKind::Pairs, "set: option:value,option:value,..."),
                PLAYER,
            ]
        },
        access: GAME_MASTER,
        reach: Reach::Find,
        chat: ChatForm::Field("text"),
        handler: shell,
    });
    r.command(CommandSpec {
        name: "item.runes",
        aliases: &["runes"],
        summary: "Sets the carved rune level of a weapon or armour and draws the lines carving gives at each level \
                  (random draws the level too), or clears them.",
        params: const {
            &[
                Param::required(
                    "slot",
                    ParamKind::Word,
                    "a worn slot's name or an equipment pocket slot",
                ),
                Param::required("level", ParamKind::Word, "a carved level, random or clear"),
                PLAYER,
            ]
        },
        access: GAME_MASTER,
        reach: Reach::Find,
        chat: ChatForm::Field("text"),
        handler: runes,
    });
    r.command(CommandSpec {
        name: "item.cellon",
        aliases: &["cellon"],
        summary: "Adds a cellon line to a jewel (ring, necklace, bracelet), or clears its lines.",
        params: const {
            &[
                Param::required(
                    "slot",
                    ParamKind::Word,
                    "a worn slot's name or an equipment pocket slot",
                ),
                Param::required("option", ParamKind::Word, "the option's name or number, or clear"),
                Param::optional("value", ParamKind::Integer, "the line's value"),
                PLAYER,
            ]
        },
        access: GAME_MASTER,
        reach: Reach::Find,
        chat: ChatForm::Field("text"),
        handler: cellon,
    });
    r.command(CommandSpec {
        name: "player.items",
        aliases: &["items"],
        summary: "A player's items, pocket by pocket then worn, with their values and lines, and its tattoos.",
        params: const { &[PLAYER] },
        access: Access {
            role: Role::GameMaster,
            changes_state: false,
        },
        reach: Reach::Find,
        chat: ChatForm::Field("text"),
        handler: list,
    });
    r.command(CommandSpec {
        name: "player.tattoo",
        aliases: &["tattoo", "addtattoo"],
        summary: "Gives a tattoo skill at a level 0 to 9 (a tattoo of the same design is replaced), or clears one \
                  tattoo or both.",
        params: const {
            &[
                Param::required("skill", ParamKind::Word, "the tattoo skill, or clear"),
                Param::optional("level", ParamKind::Integer, "its level (clear: the skill to clear)"),
                PLAYER,
            ]
        },
        access: GAME_MASTER,
        reach: Reach::Find,
        chat: ChatForm::Field("text"),
        handler: tattoo,
    });
    r.command(CLEAR);
    r.command(REMOVE);
    r.command(FAIRY);
    r.command(SEARCH);
}

/// The target player: every shard but its own answers `NotFound` before anything else (`Reach::Find`).
fn target(ctx: &Ctx<'_>, call: &CommandCall<'_>, usage: &'static str) -> Result<PlayerKey, CommandError> {
    let name = call.args().required("player").map_err(|_| CommandError::Usage(usage))?;
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
        .ok_or(CommandError::NotFound("player"))
}

/// Who ran a command, as an item event's source says it: `command <name> by <character>`, or `by operator`.
fn source_of(ctx: &Ctx<'_>, command: &str, caller: Caller) -> Box<str> {
    match caller {
        Caller::Player(key) => match ctx.player(key) {
            Some(p) => format!("command {command} by {}", p.character()).into(),
            None => format!("command {command} by operator").into(),
        },
        Caller::Operator => format!("command {command} by operator").into(),
    }
}

/// A worn slot's name in a command: the content's (`main_weapon`, ...) or the short one (`main`, `secondary`, `sp`,
/// `costume`).
#[must_use]
pub fn slot_named(name: &str) -> Option<EquipSlot> {
    match name {
        "main" => Some(EquipSlot::MainWeapon),
        "secondary" => Some(EquipSlot::SecondaryWeapon),
        "sp" => Some(EquipSlot::Specialist),
        "costume" => Some(EquipSlot::CostumeSuit),
        _ => EquipSlot::from_name(name),
    }
}

/// A command's `slot`: a worn slot's name, or a number, the equipment pocket's slot.
fn place_named(name: &str) -> Option<ItemPlace> {
    match name.parse::<u8>() {
        Ok(slot) => Some(ItemPlace::Pocket(Pocket::Equipment, slot)),
        Err(_) => slot_named(name).map(ItemPlace::Worn),
    }
}

/// The highest upgrade an item may have: +13 for weapons and armour (official), +20 for a specialist card, a shell's
/// most level for a shell, none for anything else.
#[must_use]
pub fn max_upgrade(stats: &ItemStats) -> u8 {
    match stats.kind {
        ItemKind::Weapon | ItemKind::Armor => MAX_EQUIPMENT_UPGRADE,
        ItemKind::Specialist => MAX_SPECIALIST_UPGRADE,
        ItemKind::Shell => stats
            .shell
            .map_or(0, |shell| u8::try_from(shell.max_level).unwrap_or(u8::MAX)),
        _ => stats.upgrade,
    }
}

/// Whether an item of this kind may have a rarity other than 0: wearables (weapons, armour, fashion, jewellery,
/// specialist cards) and shells.
#[must_use]
pub const fn takes_rarity(kind: ItemKind) -> bool {
    kind.is_wearable() || matches!(kind, ItemKind::Shell)
}

/// `item.create`.
fn create(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let player = target(ctx, &call, CREATE_USAGE)?;
    let args = call.args();
    let usage = |_| CommandError::Usage(CREATE_USAGE);
    let vnum = ItemVnum::new(args.required_number::<u32>("vnum").map_err(usage)?);
    let view = ctx.view::<Reads>();
    let (stats, attributes) = view
        .item(vnum)
        .zip(view.item_attributes(vnum))
        .ok_or(CommandError::Refused("no item has that number"))?;
    let most = if stats.kind.is_wearable() {
        1
    } else {
        attributes.stack.max(1)
    };
    let amount = args.number::<u16>("amount").map_err(usage)?.unwrap_or(1);
    if amount == 0 || amount > most {
        return Err(CommandError::Refused(
            "the amount is 0 or above the item's stack (1 for wearables)",
        ));
    }
    let rarity = args.number::<i8>("rarity").map_err(usage)?.unwrap_or(0);
    let rarity = Rarity::new(rarity).ok_or(CommandError::Refused("the rarity is outside -2..8"))?;
    if rarity.get() != 0 && !takes_rarity(stats.kind) {
        return Err(CommandError::Refused("an item of this kind has no rarity"));
    }
    let upgrade = args.number::<u8>("upgrade").map_err(usage)?.unwrap_or(stats.upgrade);
    if upgrade > max_upgrade(stats).max(stats.upgrade) {
        return Err(CommandError::Refused("the upgrade is above the item's highest"));
    }
    let pocket = attributes.pocket;
    let stack = most;
    let bonus = rarity::roll(stats, rarity.get(), ctx.rng());
    let id = ctx.new_item_id(vnum).map_err(|refused| match refused {
        NoItemId::Exhausted => CommandError::Refused("the shard has no item number left; try again"),
        NoItemId::Removing => CommandError::Refused("a content change removes that item now; try again"),
    })?;
    let mut item = ItemInstance::new(id, vnum, amount);
    item.rarity = rarity;
    item.upgrade = upgrade;
    item.bonus = bonus;
    let source = source_of(ctx, "item.create", call.caller);
    let now = ctx.now();
    let p = ctx.player_mut(player).ok_or(CommandError::NotFound("player"))?;
    let added = p
        .items_mut()
        .add(item, pocket, stack)
        .map_err(|_| CommandError::Refused("the item's pocket is full"))?;
    let (place, instance, stacked) = match added {
        Added::Stacked { place, item } => (place, item, true),
        Added::New { place } => (place, id, false),
    };
    let held = p.items().get(place).map_or(amount, |item| item.amount);
    let mut detail = format!("{{\"rarity\":{},\"upgrade\":{upgrade}", rarity.get());
    bonus_json(&mut detail, &bonus);
    detail.push('}');
    // A new item is `created` with its amount; one that went onto a stack made nothing new: the stack is `changed`
    // by the amount added (council P4B, Y14).
    let (kind, logged, event_detail) = if stacked {
        (
            ItemEventKind::Changed,
            amount,
            format!("{{\"added\":{amount},\"amount\":{held}}}"),
        )
    } else {
        (ItemEventKind::Created, held, detail.clone())
    };
    p.items_mut().log(ItemEvent {
        at: now,
        kind,
        item: Some(instance),
        vnum,
        amount: logged,
        source,
        detail: Some(event_detail.into()),
    });
    listing::send_slot(ctx, player, place);
    let mut answer = player_answer(ctx, player);
    let ItemPlace::Pocket(pocket, slot) = place else {
        return Err(CommandError::Refused("the item went to no pocket"));
    };
    let _ = write!(
        answer,
        ",\"instance\":{},\"vnum\":{},\"amount\":{held},\"pocket\":\"{}\",\"slot\":{slot},\"stacked\":{stacked},\
         \"values\":{detail},\"added\":{amount},\"name\":",
        instance.get(),
        vnum.get(),
        pocket.name()
    );
    search::quote(&mut answer, item_name(ctx.view::<Reads>(), vnum));
    // The chat's marks: none when 0 (`[ +{upgrade}]` drops).
    let shown = |value: i64| {
        if value == 0 {
            "null".to_owned()
        } else {
            value.to_string()
        }
    };
    let _ = write!(
        answer,
        ",\"upgrade\":{},\"rarity\":{}}}",
        shown(i64::from(upgrade)),
        shown(i64::from(rarity.get()))
    );
    Ok(answer)
}

/// Writes a rarity bonus as `,"bonus":{...}` (its non-zero values).
fn bonus_json(out: &mut String, bonus: &game_api::items::RarityBonus) {
    out.push_str(",\"bonus\":{");
    let mut first = true;
    for (name, value) in [
        ("min_damage", bonus.min_damage),
        ("max_damage", bonus.max_damage),
        ("hit_rate", bonus.hit_rate),
        ("melee_defence", bonus.melee_defence),
        ("ranged_defence", bonus.ranged_defence),
        ("magic_defence", bonus.magic_defence),
        ("dodge", bonus.dodge),
    ] {
        if value != 0 {
            if !first {
                out.push(',');
            }
            first = false;
            let _ = write!(out, "\"{name}\":{value}");
        }
    }
    out.push('}');
}

/// The start of an answer about a player: `{"player":"<name>","character":<id>`, without the closing brace. Names
/// hold only letters, digits, `_`, `*` and `-` (`persistence`): nothing JSON escapes.
fn player_answer(ctx: &Ctx<'_>, player: PlayerKey) -> String {
    match ctx.player(player) {
        Some(p) => format!("{{\"player\":\"{}\",\"character\":{}", p.name, p.character()),
        None => "{\"player\":null".to_owned(),
    }
}

/// The item a command changes: the player, the place and the item's definition.
fn item_at<'v>(
    ctx: &Ctx<'_>,
    view: View<'v, Reads>,
    player: PlayerKey,
    slot: &str,
    usage: &'static str,
) -> Result<(ItemPlace, &'v ItemStats), CommandError> {
    let place = place_named(slot).ok_or(CommandError::Usage(usage))?;
    let item = ctx
        .player(player)
        .and_then(|p| p.items().get(place))
        .ok_or(CommandError::Refused("no item there"))?;
    let stats = view
        .item(item.vnum)
        .ok_or(CommandError::Refused("the item's definition is gone (inert)"))?;
    Ok((place, stats))
}

/// Records a command's change of an item: the item event `changed` with what it is now, the item's line again to the
/// client, and [`Event::ItemChanged`].
fn changed(ctx: &mut Ctx<'_>, player: PlayerKey, place: ItemPlace, command: &str, caller: Caller, detail: String) {
    let source = source_of(ctx, command, caller);
    let now = ctx.now();
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    let Some(item) = p.items().get(place) else {
        return;
    };
    let (instance, vnum, amount) = (item.id, item.vnum, item.amount);
    p.items_mut().log(ItemEvent {
        at: now,
        kind: ItemEventKind::Changed,
        item: Some(instance),
        vnum,
        amount,
        source,
        detail: Some(detail.into()),
    });
    match place {
        ItemPlace::Worn(_) => listing::send_equipment(ctx, player),
        ItemPlace::Pocket(..) => listing::send_slot(ctx, player, place),
        // A partner's window (`sc_n`) is the companions system's, which follows `ItemChanged` (task 6.5).
        ItemPlace::Partner { .. } => {}
    }
    ctx.emit(Event::ItemChanged { player, instance });
}

/// The item's lines, to change (made when it has none).
fn lines_mut<'c>(ctx: &'c mut Ctx<'_>, player: PlayerKey, place: ItemPlace) -> Option<&'c mut Lines> {
    let item = ctx.player_mut(player)?.items_mut().get_mut(place)?;
    Some(item.lines.get_or_insert_with(Box::default))
}

/// Drops an item's lines when nothing is left in them.
fn tidy(ctx: &mut Ctx<'_>, player: PlayerKey, place: ItemPlace) {
    if let Some(item) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(place))
        && item.lines.as_deref().is_some_and(Lines::is_empty)
    {
        item.lines = None;
    }
}

/// A grade by its name.
fn grade_named(name: &str) -> Option<ShellGrade> {
    ShellGrade::ALL
        .into_iter()
        .zip(GRADES)
        .find(|(_, n)| **n == name)
        .map(|(grade, _)| grade)
}

/// A grade's name.
fn grade_name(grade: ShellGrade) -> &'static str {
    ShellGrade::ALL
        .iter()
        .zip(GRADES)
        .find(|(g, _)| **g == grade)
        .map_or("c", |(_, name)| name)
}

/// Whether a value fits a range at a level (`least × level / 100` to `most × level / 100`, at least 1).
fn fits_range([least, most]: [i32; 2], level: u16, value: i32) -> bool {
    let at = |v: i32| {
        i32::try_from((i64::from(v) * i64::from(level)).div_euclid(100))
            .unwrap_or(i32::MAX)
            .max(1)
    };
    (at(least)..=at(most)).contains(&value)
}

/// `item.shell`.
fn shell(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let player = target(ctx, &call, SHELL_USAGE)?;
    let args = call.args();
    let usage = |_| CommandError::Usage(SHELL_USAGE);
    let view = ctx.view::<Reads>();
    let (place, stats) = item_at(ctx, view, player, args.required("slot").map_err(usage)?, SHELL_USAGE)?;
    let armor = match stats.kind {
        ItemKind::Weapon => false,
        ItemKind::Armor => true,
        _ => return Err(CommandError::Refused("only a weapon or an armour takes a shell")),
    };
    let grade = args
        .get("grade")
        .map(|name| grade_named(name).ok_or(CommandError::Usage(SHELL_USAGE)))
        .transpose()?;
    let level = args
        .number::<u16>("level")
        .map_err(usage)?
        .unwrap_or(u16::from(stats.level).max(1));
    if level == 0 {
        return Err(CommandError::Refused("a shell's level is at least 1"));
    }
    let shells = view.shells();
    // The most lines a shell can have: the longest draw table of the side.
    let most_lines = shells
        .draws()
        .iter()
        .filter(|d| d.armor == armor)
        .map(|d| d.lines.len())
        .max()
        .unwrap_or(0);
    let rarity = ctx
        .player(player)
        .and_then(|p| p.items().get(place))
        .map_or(0, |item| item.rarity.get());
    let mut drawn: Vec<ShellLine> = Vec::new();
    match args.required("action").map_err(usage)? {
        "clear" => {}
        "random" => {
            let draw = shells
                .draw(ShellKind::Full, armor, rarity)
                .ok_or(CommandError::Refused(
                    "the content has no shell draw for this item's side and rarity",
                ))?;
            // Refused before anything changes (the item, the generator) when no line can draw anything: a grade
            // without options of this side (PvP in the content today) would otherwise erase the shell (council Y4).
            if !shell_rules::drawable(shells, draw, armor, grade) {
                return Err(CommandError::Refused(
                    "no shell option can be drawn at that grade for this item's side: the shell is unchanged",
                ));
            }
            let rng = ctx.rng();
            for line in shell_rules::draw(shells, draw, armor, level, grade, &mut |n| rng.below(n)) {
                drawn.push(ShellLine {
                    grade: line.grade,
                    option: line.option,
                    value: line.value,
                    weight: 0,
                });
            }
        }
        "set" => {
            let lines = args.required("lines").map_err(usage)?;
            for pair in lines.split(',') {
                let (name, value) = pair.split_once(':').ok_or(CommandError::Usage(SHELL_USAGE))?;
                let option = name
                    .parse::<u8>()
                    .ok()
                    .and_then(|id| shells.option(ShellOptionId::new(id)))
                    .or_else(|| shells.option_named(name))
                    .ok_or(CommandError::Refused("no shell option has that name"))?;
                if option.armor != armor {
                    return Err(CommandError::Refused("that shell option is not for this item's side"));
                }
                let value: i32 = value.parse().map_err(|_| CommandError::Usage(SHELL_USAGE))?;
                // Each line's own grade: the one asked for, else the lowest whose range at the level holds the value.
                let at = match grade {
                    Some(grade) => {
                        let range = option
                            .range(grade)
                            .ok_or(CommandError::Refused("that shell option has no range at that grade"))?;
                        fits_range(range, level, value).then_some(grade)
                    }
                    None => ShellGrade::ALL
                        .into_iter()
                        .find(|&g| option.range(g).is_some_and(|range| fits_range(range, level, value))),
                }
                .ok_or(CommandError::Refused(
                    "a value is outside its option's range at the shell's level",
                ))?;
                if drawn.iter().any(|line| line.option == option.id) {
                    return Err(CommandError::Refused("a shell has each option once"));
                }
                drawn.push(ShellLine {
                    grade: at,
                    option: option.id,
                    value,
                    weight: 0,
                });
            }
            if drawn.len() > most_lines {
                return Err(CommandError::Refused("more lines than a shell of this side can have"));
            }
        }
        _ => return Err(CommandError::Usage(SHELL_USAGE)),
    }
    let shell = (!drawn.is_empty()).then(|| ShellLines::new(level, drawn.clone().into_boxed_slice()));
    let mut detail = String::from("{\"shell\":");
    match &shell {
        None => detail.push_str("null"),
        Some(shell) => {
            let _ = write!(detail, "{{\"level\":{},\"lines\":[", shell.level);
            for (index, line) in shell.lines.iter().enumerate() {
                let name = shells.option(line.option).map_or("", |o| o.option.name());
                let comma = if index > 0 { "," } else { "" };
                let _ = write!(
                    detail,
                    "{comma}{{\"grade\":\"{}\",\"option\":{},\"name\":\"{name}\",\"value\":{}}}",
                    grade_name(line.grade),
                    line.option.get(),
                    line.value
                );
            }
            detail.push_str("]}");
        }
    }
    detail.push('}');
    if let Some(lines) = lines_mut(ctx, player, place) {
        lines.shell = shell.clone();
    }
    tidy(ctx, player, place);
    changed(ctx, player, place, "item.shell", call.caller, detail.clone());
    let mut text = format!("{}'s {place}: ", name_of(ctx, player));
    match &shell {
        None => text.push_str("shell cleared."),
        Some(shell) => {
            let _ = write!(text, "shell level {}, {} lines.", shell.level, shell.lines.len());
            for line in &shell.lines {
                let name = shells.option(line.option).map_or("", |o| o.option.name());
                let _ = write!(text, "\n{} {name} {}", grade_name(line.grade), line.value);
            }
        }
    }
    let mut answer = player_answer(ctx, player);
    let body = detail
        .strip_prefix('{')
        .and_then(|d| d.strip_suffix('}'))
        .unwrap_or(&detail);
    let _ = write!(answer, ",\"place\":\"{place}\",{body}");
    with_text(&mut answer, &text);
    Ok(answer)
}

/// Whether a weapon is a wand: a main weapon for mages only (the rune table's wand rule).
fn is_wand(stats: &ItemStats) -> bool {
    stats.slot == Some(EquipSlot::MainWeapon)
        && stats.classes.iter().all(|&class| class == ids::Class::Mage)
        && !stats.classes.is_empty()
}

/// `item.runes`.
fn runes(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let player = target(ctx, &call, RUNES_USAGE)?;
    let args = call.args();
    let usage = |_| CommandError::Usage(RUNES_USAGE);
    let view = ctx.view::<Reads>();
    let (place, stats) = item_at(ctx, view, player, args.required("slot").map_err(usage)?, RUNES_USAGE)?;
    let armor = match stats.kind {
        ItemKind::Weapon => false,
        ItemKind::Armor => true,
        _ => return Err(CommandError::Refused("only a weapon or an armour takes carved runes")),
    };
    let table = view.runes();
    let highest = table.max_level();
    let level = match args.required("level").map_err(usage)? {
        "clear" => 0,
        "random" => {
            if highest == 0 {
                return Err(CommandError::Refused("the content has no carving levels"));
            }
            u8::try_from(ctx.rng().between(1, u64::from(highest))).unwrap_or(1)
        }
        number => number.parse::<u8>().map_err(|_| CommandError::Usage(RUNES_USAGE))?,
    };
    if level > highest {
        return Err(CommandError::Refused(
            "the level is above the content's highest carving level",
        ));
    }
    let lines = carve(table, armor, is_wand(stats), level, ctx.rng());
    let carved = (level > 0).then(|| RuneLines::new(level, lines.clone().into_boxed_slice()));
    let mut detail = format!("{{\"runes\":{{\"level\":{level},\"lines\":[");
    for (index, line) in lines.iter().enumerate() {
        let comma = if index > 0 { "," } else { "" };
        let bcard = table
            .rune(line.rune)
            .map(|rune| rune.bcard.to_string())
            .unwrap_or_default();
        let _ = write!(
            detail,
            "{comma}{{\"rune\":{},\"bcard\":\"{bcard}\",\"tier\":{}}}",
            line.rune.get(),
            line.tier
        );
    }
    detail.push_str("]}}");
    if let Some(item_lines) = lines_mut(ctx, player, place) {
        item_lines.runes = carved;
    }
    tidy(ctx, player, place);
    changed(ctx, player, place, "item.runes", call.caller, detail.clone());
    let mut text = format!("{}'s {place}: ", name_of(ctx, player));
    if level == 0 {
        text.push_str("runes cleared.");
    } else {
        let _ = write!(text, "runes level {level}, {} lines.", lines.len());
        for line in &lines {
            let bcard = table
                .rune(line.rune)
                .map(|rune| rune.bcard.to_string())
                .unwrap_or_default();
            let _ = write!(text, "\nrune {} ({bcard}) tier {}", line.rune.get(), line.tier);
        }
    }
    let mut answer = player_answer(ctx, player);
    let body = detail
        .strip_prefix('{')
        .and_then(|d| d.strip_suffix('}'))
        .unwrap_or(&detail);
    let _ = write!(answer, ",\"place\":\"{place}\",{body}");
    with_text(&mut answer, &text);
    Ok(answer)
}

/// Carves runes to `level` on an item of a side (`armor`; `wand` for a mage's main weapon): the carving rules of
/// [`rules::items::runes::carve`] with the shard's generator.
pub fn carve(table: &Runes, armor: bool, wand: bool, level: u8, rng: &mut Rng) -> Vec<RuneLine> {
    rune_rules::carve(table, armor, wand, level, &mut |n| rng.below(n))
        .into_iter()
        .map(|(rune, tier)| RuneLine { rune, tier })
        .collect()
}

/// The most a cellon line of `def` may hold on a jewel whose highest cellon level is `jewel_level`: the top of its
/// range at the highest level it has up to the jewel's; `None` when the option starts above the jewel's level
/// (council P4B, Y6). Source: reference server, cellon application (a jewel takes cellons up to its level; each level
/// its own range).
#[must_use]
pub fn cellon_most(def: &CellonOptionDef, jewel_level: u8) -> Option<i32> {
    let last = def
        .from_level
        .saturating_add(u8::try_from(def.ranges.len()).unwrap_or(u8::MAX))
        .checked_sub(1)?;
    def.range(jewel_level.min(last)).map(|[_, most]| most)
}

/// `item.cellon`.
fn cellon(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let player = target(ctx, &call, CELLON_USAGE)?;
    let args = call.args();
    let usage = |_| CommandError::Usage(CELLON_USAGE);
    let view = ctx.view::<Reads>();
    let (place, stats) = item_at(ctx, view, player, args.required("slot").map_err(usage)?, CELLON_USAGE)?;
    let jewel = matches!(
        stats.slot,
        Some(EquipSlot::Ring | EquipSlot::Necklace | EquipSlot::Bracelet)
    );
    let Some(slots) = stats.cellons.filter(|_| jewel) else {
        return Err(CommandError::Refused("only a jewel with cellon slots takes cellons"));
    };
    let held: Box<[CellonLine]> = ctx
        .player(player)
        .and_then(|p| p.items().get(place))
        .and_then(|item| item.lines.as_deref())
        .map(|lines| lines.cellons.clone())
        .unwrap_or_default();
    let option = args.required("option").map_err(usage)?;
    let cellons: Box<[CellonLine]> = if option == "clear" {
        Box::default()
    } else {
        let table = view.cellons();
        let def: &CellonOptionDef = option
            .parse::<u8>()
            .ok()
            .and_then(|id| table.option(CellonOptionId::new(id)))
            .or_else(|| table.options().iter().find(|def| def.option.name() == option))
            .ok_or(CommandError::Refused("no cellon option has that name"))?;
        let value = args.required_number::<i32>("value").map_err(usage)?;
        let most = cellon_most(def, slots.level).ok_or(CommandError::Refused(
            "that cellon option starts above the jewel's cellon level",
        ))?;
        if value < 1 || value > most {
            return Err(CommandError::Refused(
                "the value is outside the option's range at the jewel's cellon level",
            ));
        }
        if held.len() >= usize::from(slots.slots) {
            return Err(CommandError::Refused("the jewel's cellon slots are full"));
        }
        let mut lines = held.into_vec();
        lines.push(CellonLine { option: def.id, value });
        lines.into_boxed_slice()
    };
    let mut detail = String::from("{\"cellons\":[");
    for (index, line) in cellons.iter().enumerate() {
        let comma = if index > 0 { "," } else { "" };
        let name = view.cellons().option(line.option).map_or("", |def| def.option.name());
        let _ = write!(
            detail,
            "{comma}{{\"option\":{},\"name\":\"{name}\",\"value\":{}}}",
            line.option.get(),
            line.value
        );
    }
    detail.push_str("]}");
    if let Some(lines) = lines_mut(ctx, player, place) {
        lines.cellons = cellons.clone();
    }
    tidy(ctx, player, place);
    changed(ctx, player, place, "item.cellon", call.caller, detail.clone());
    let mut text = format!("{}'s {place}: {} cellon lines.", name_of(ctx, player), cellons.len());
    for line in &cellons {
        let name = view.cellons().option(line.option).map_or("", |def| def.option.name());
        let _ = write!(text, "\n{name} {}", line.value);
    }
    let mut answer = player_answer(ctx, player);
    let body = detail
        .strip_prefix('{')
        .and_then(|d| d.strip_suffix('}'))
        .unwrap_or(&detail);
    let _ = write!(answer, ",\"place\":\"{place}\",{body}");
    with_text(&mut answer, &text);
    Ok(answer)
}

/// `player.tattoo`.
fn tattoo(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let player = target(ctx, &call, TATTOO_USAGE)?;
    let args = call.args();
    let usage = |_| CommandError::Usage(TATTOO_USAGE);
    let view = ctx.view::<Reads>();
    let current: [Option<Tattoo>; TATTOO_SLOTS] = {
        let p = ctx.player(player).ok_or(CommandError::NotFound("player"))?;
        core::array::from_fn(|index| p.items().tattoos().get(index).copied().flatten())
    };
    let mut next = current;
    match args.required("skill").map_err(usage)? {
        "clear" => match args.number::<u16>("level").map_err(usage)? {
            None => next = [None; TATTOO_SLOTS],
            Some(skill) => {
                let slot = next
                    .iter_mut()
                    .find(|t| t.is_some_and(|t| t.skill.get() == skill))
                    .ok_or(CommandError::Refused("the player has no tattoo of that skill"))?;
                *slot = None;
            }
        },
        skill => {
            let skill = SkillVnum::new(skill.parse::<u16>().map_err(|_| CommandError::Usage(TATTOO_USAGE))?);
            let level = args.required_number::<u8>("level").map_err(usage)?;
            if level > Tattoo::MAX_LEVEL {
                return Err(CommandError::Refused("a tattoo's level is 0 to 9"));
            }
            let design = view
                .tattoo_of_skill(skill)
                .ok_or(CommandError::Refused("that skill is not a tattoo"))?
                .item;
            let same = next
                .iter()
                .position(|t| t.is_some_and(|t| view.tattoo_of_skill(t.skill).is_some_and(|d| d.item == design)));
            let index = same
                .or_else(|| next.iter().position(Option::is_none))
                .ok_or(CommandError::Refused("the player has two tattoos of other designs"))?;
            if let Some(slot) = next.get_mut(index) {
                *slot = Some(Tattoo { skill, level });
            }
        }
    }
    let source = source_of(ctx, "player.tattoo", call.caller);
    let now = ctx.now();
    // Each slot that changed is an item event of no item, saved with the tattoos (PR #12 P2, `commands.md` §6): its
    // design's item (after, else before; 0 when the content no longer has it), 1 while a tattoo is held, 0 once
    // cleared, and the tattoo before and after.
    let design = |tattoo: Option<Tattoo>| {
        tattoo
            .and_then(|t| view.tattoo_of_skill(t.skill))
            .map_or(ItemVnum::new(0), |d| d.item)
    };
    let p = ctx.player_mut(player).ok_or(CommandError::NotFound("player"))?;
    for (index, (before, after)) in current.iter().zip(&next).enumerate() {
        if before == after {
            continue;
        }
        p.items_mut().set_tattoo(index, *after);
        let mut detail = format!("{{\"slot\":{index},\"before\":");
        tattoo_json(&mut detail, *before);
        detail.push_str(",\"after\":");
        tattoo_json(&mut detail, *after);
        detail.push('}');
        p.items_mut().log(ItemEvent {
            at: now,
            kind: ItemEventKind::Tattoo,
            item: None,
            vnum: design(after.or(*before)),
            amount: u16::from(after.is_some()),
            source: source.clone(),
            detail: Some(detail.into()),
        });
    }
    if next != current {
        ctx.emit(Event::TattooChanged { player });
    }
    let mut text = format!("{}'s tattoos: ", name_of(ctx, player));
    for (index, tattoo) in next.iter().enumerate() {
        if index > 0 {
            text.push_str(", ");
        }
        match tattoo {
            Some(t) => {
                let _ = write!(text, "{} ({}) lv {}", skill_name(view, t.skill), t.skill.get(), t.level);
            }
            None => text.push_str("none"),
        }
    }
    text.push('.');
    let mut answer = player_answer(ctx, player);
    answer.push_str(",\"tattoos\":[");
    for (index, tattoo) in next.iter().enumerate() {
        if index > 0 {
            answer.push(',');
        }
        tattoo_json(&mut answer, *tattoo);
    }
    answer.push(']');
    with_text(&mut answer, &text);
    Ok(answer)
}

/// Writes a tattoo as `{"skill":<skill>,"level":<level>}`, or `null`.
fn tattoo_json(out: &mut String, tattoo: Option<Tattoo>) {
    match tattoo {
        Some(t) => {
            let _ = write!(out, "{{\"skill\":{},\"level\":{}}}", t.skill.get(), t.level);
        }
        None => out.push_str("null"),
    }
}

/// `player.items`: every item in place order (pockets by code and slot, then worn slots), with its values and lines,
/// then the tattoos.
fn list(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let player = target(ctx, &call, "player.items [player=<name>]")?;
    let p = ctx.player(player).ok_or(CommandError::NotFound("player"))?;
    let view = ctx.view::<Reads>();
    let mut text = format!("{}'s items ({}):", p.name, p.items().len());
    for (place, item) in p.items().items() {
        let _ = write!(
            text,
            "\n{place}: {} × {} ({})",
            item.amount,
            item_name(view, item.vnum),
            item.vnum.get()
        );
        if item.upgrade > 0 {
            let _ = write!(text, " +{}", item.upgrade);
        }
        if item.rarity.get() != 0 {
            let _ = write!(text, " r{}", item.rarity.get());
        }
    }
    let mut answer = player_answer(ctx, player);
    answer.push_str(",\"items\":[");
    for (index, (place, item)) in p.items().items().enumerate() {
        if index > 0 {
            answer.push(',');
        }
        let (pocket, slot) = match place {
            ItemPlace::Pocket(pocket, slot) => (pocket.name(), i64::from(slot)),
            ItemPlace::Worn(slot) => ("worn", i64::from(slot.code())),
            ItemPlace::Partner { part, .. } => ("partner", i64::from(part.code())),
        };
        let _ = write!(
            answer,
            "{{\"pocket\":\"{pocket}\",\"slot\":{slot},\"place\":\"{place}\",\"instance\":{},\"vnum\":{},\"amount\":{},\
             \"rarity\":{},\"upgrade\":{}",
            item.id.get(),
            item.vnum.get(),
            item.amount,
            item.rarity.get(),
            item.upgrade
        );
        bonus_json(&mut answer, &item.bonus);
        match item.bound {
            Some(character) => {
                let _ = write!(answer, ",\"bound\":{}", character.get());
            }
            None => answer.push_str(",\"bound\":null"),
        }
        let lines = item.lines.as_deref();
        match lines.and_then(|lines| lines.shell.as_ref()) {
            Some(shell) => {
                let _ = write!(answer, ",\"shell\":{{\"level\":{},\"lines\":[", shell.level);
                for (n, line) in shell.lines.iter().enumerate() {
                    let comma = if n > 0 { "," } else { "" };
                    let _ = write!(
                        answer,
                        "{comma}[\"{}\",{},{}]",
                        grade_name(line.grade),
                        line.option.get(),
                        line.value
                    );
                }
                answer.push_str("]}");
            }
            None => answer.push_str(",\"shell\":null"),
        }
        match lines.and_then(|lines| lines.runes.as_ref()) {
            Some(runes) => {
                let _ = write!(answer, ",\"runes\":{{\"level\":{},\"lines\":[", runes.level);
                for (n, line) in runes.lines.iter().enumerate() {
                    let comma = if n > 0 { "," } else { "" };
                    let _ = write!(answer, "{comma}[{},{}]", line.rune.get(), line.tier);
                }
                answer.push_str("]}");
            }
            None => answer.push_str(",\"runes\":null"),
        }
        answer.push_str(",\"cellons\":[");
        for (n, line) in lines.map_or(&[][..], |lines| &lines.cellons).iter().enumerate() {
            let comma = if n > 0 { "," } else { "" };
            let _ = write!(answer, "{comma}[{},{}]", line.option.get(), line.value);
        }
        answer.push(']');
        match lines.and_then(|lines| lines.fairy_rate) {
            Some(rate) => {
                let _ = write!(answer, ",\"fairy_rate\":{rate}");
            }
            None => answer.push_str(",\"fairy_rate\":null"),
        }
        answer.push('}');
    }
    answer.push_str("],\"tattoos\":[");
    for (index, tattoo) in p.items().tattoos().iter().enumerate() {
        if index > 0 {
            answer.push(',');
        }
        tattoo_json(&mut answer, *tattoo);
    }
    answer.push(']');
    with_text(&mut answer, &text);
    Ok(answer)
}

/// The player's name, for an answer. Names hold only letters, digits, `_`, `*` and `-` (`persistence`), nothing
/// JSON escapes.
fn name_of<'c>(ctx: &'c Ctx<'_>, player: PlayerKey) -> &'c str {
    ctx.player(player).map_or("", |p| &*p.name)
}

/// An item's name (`uk`, the language the server writes in), or `""`.
fn item_name<'v>(view: View<'v, Reads>, vnum: ItemVnum) -> &'v str {
    view.item_attributes(vnum)
        .and_then(|attributes| view.text(Lang::Uk, TextKey::new(TextTable::Item, attributes.name)))
        .unwrap_or("")
}

/// A skill's name (`uk`), or `""`.
fn skill_name<'v>(view: View<'v, Reads>, skill: SkillVnum) -> &'v str {
    view.skill(skill)
        .and_then(|def| view.text(Lang::Uk, TextKey::new(TextTable::Skill, def.name)))
        .unwrap_or("")
}

/// Ends an object answer (without its closing brace) with `,"text":<text>}`: the chat's lines (`ChatForm::Field`).
fn with_text(answer: &mut String, text: &str) {
    answer.push_str(",\"text\":");
    search::quote(answer, text);
    answer.push('}');
}

/// Refuses a command that takes items from a player who is trading, or whose earlier answer waits for its save.
fn free_to_change(ctx: &Ctx<'_>, player: PlayerKey) -> Result<(), CommandError> {
    if crate::messages::trading(ctx, player) {
        return Err(CommandError::Refused("the player is trading"));
    }
    if ctx.busy(player) {
        return Err(CommandError::Refused("an earlier answer waits for its save; try again"));
    }
    Ok(())
}

const ADMIN: Access = Access {
    role: Role::Administrator,
    changes_state: true,
};

/// The pockets `item.clear` and `item.remove` name.
const POCKETS: &[&str] = &["equipment", "main", "etc", "miniland", "specialist", "costume", "all"];

const CLEAR_USAGE: &str = "item.clear [equipment|main|etc|miniland|specialist|costume|all] [yes|no] [player=<name>]";

/// `item.clear [pocket] [worn] [player]`: destroys every item of a pocket (default every pocket) and, with `worn`
/// (default yes), every worn item; each a `destroyed` item event (source `command item.clear by …`), the emptied slots'
/// `ivn`, `equip` and [`Event::TakenOff`] per worn slot (the sheet and the look follow); the player saved. A partner's
/// equipment stays. Refused while the player trades, while its answer waits for a save, and for worn items while
/// it is transformed (its card is worn).
///
/// Source: reference server, its `clearinv` (takes off and deletes everything the caller holds; a game
/// administrator's); the pocket and worn choices and the target are ours (D174: `admin`).
pub const CLEAR: CommandSpec = CommandSpec {
    name: "item.clear",
    aliases: &["clearinv"],
    summary: "Destroys every item of a player's pocket (or all) and, unless worn=no, what it wears; saved.",
    params: const {
        &[
            Param::optional("pocket", ParamKind::Choice(POCKETS), "which pocket (default all)"),
            Param::optional(
                "worn",
                ParamKind::Choice(&["yes", "no"]),
                "the worn items too (default yes)",
            ),
            PLAYER,
        ]
    },
    access: ADMIN,
    reach: Reach::Find,
    chat: ChatForm::Template("Cleared {items} items from {player}."),
    handler: clear,
};

fn clear(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let player = target(ctx, &call, CLEAR_USAGE)?;
    let args = call.args();
    let pocket = match args.get("pocket").unwrap_or("all") {
        "all" => None,
        name => Some(Pocket::from_name(name).ok_or(CommandError::Usage(CLEAR_USAGE))?),
    };
    let worn = args.get("worn") != Some("no");
    free_to_change(ctx, player)?;
    let p = ctx.player(player).ok_or(CommandError::NotFound("player"))?;
    if worn && p.specialist.is_some() {
        return Err(CommandError::Refused("the player is transformed: turn back first"));
    }
    let places: Vec<ItemPlace> = p
        .items()
        .items()
        .map(|(place, _)| place)
        .filter(|place| match place {
            ItemPlace::Pocket(at, _) => pocket.is_none_or(|pocket| pocket == *at),
            ItemPlace::Worn(_) => worn,
            ItemPlace::Partner { .. } => false,
        })
        .collect();
    let source = source_of(ctx, "item.clear", call.caller);
    let now = ctx.now();
    let mut taken_off = Vec::new();
    let mut removed = 0_usize;
    for place in places {
        let Some(items) = ctx.player_mut(player).map(game_api::Player::items_mut) else {
            break;
        };
        let Some(item) = items.remove(place) else {
            continue;
        };
        items.log(ItemEvent {
            at: now,
            kind: ItemEventKind::Destroyed,
            item: Some(item.id),
            vnum: item.vnum,
            amount: item.amount,
            source: source.clone(),
            detail: None,
        });
        removed += 1;
        match place {
            ItemPlace::Worn(slot) => taken_off.push(slot),
            _ => listing::send_slot(ctx, player, place),
        }
    }
    if !taken_off.is_empty() {
        listing::send_equipment(ctx, player);
        for slot in taken_off {
            ctx.emit(Event::TakenOff { player, slot });
        }
    }
    if removed > 0 {
        ctx.request(Request::Save { player });
    }
    Ok(format!(
        "{{\"player\":\"{}\",\"items\":{removed}}}",
        name_of(ctx, player)
    ))
}

const REMOVE_USAGE: &str = "item.remove <pocket|worn> <slot> [amount] [player=<name>]";

/// `item.remove <pocket> <slot> [amount] [player]`: destroys an item of a pocket slot, or a worn one (`worn` and the
/// slot's name or code), whole or `amount` of its stack: `destroyed` (whole) or `changed` (part, detail
/// `{"removed", "amount"}`), the slot's `ivn` (`equip` and [`Event::TakenOff`] for a worn one); saved. Refused while
/// the player trades or its answer waits for a save, for an amount above the stack, and for any worn item while
/// transformed.
///
/// Source: reference server, its `removeitem <target> <slot> <type> [amount]` and `removeitem-equipped` (one command
/// here, the pocket first as the client names a slot; a game administrator's).
pub const REMOVE: CommandSpec = CommandSpec {
    name: "item.remove",
    aliases: &["removeitem"],
    summary: "Destroys an item of a player's pocket slot (or a worn one), whole or part of its stack; saved.",
    params: const {
        &[
            Param::required(
                "pocket",
                ParamKind::Choice(&["equipment", "main", "etc", "miniland", "specialist", "costume", "worn"]),
                "the pocket, or worn",
            ),
            Param::required("slot", ParamKind::Word, "the slot: a number, or a worn slot's name"),
            Param::optional("amount", ParamKind::Integer, "how many (default the whole stack)"),
            PLAYER,
        ]
    },
    access: ADMIN,
    reach: Reach::Find,
    chat: ChatForm::Template("Removed {removed} × {name} ({vnum}) from {player}'s {place}."),
    handler: remove,
};

fn remove(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let player = target(ctx, &call, REMOVE_USAGE)?;
    let args = call.args();
    let usage = |_| CommandError::Usage(REMOVE_USAGE);
    let slot = args.required("slot").map_err(usage)?;
    let place = match args.required("pocket").map_err(usage)? {
        "worn" => ItemPlace::Worn(
            slot.parse::<u8>()
                .ok()
                .and_then(EquipSlot::from_code)
                .or_else(|| slot_named(slot))
                .ok_or(CommandError::Usage(REMOVE_USAGE))?,
        ),
        name => ItemPlace::Pocket(
            Pocket::from_name(name).ok_or(CommandError::Usage(REMOVE_USAGE))?,
            slot.parse::<u8>().map_err(|_| CommandError::Usage(REMOVE_USAGE))?,
        ),
    };
    free_to_change(ctx, player)?;
    let p = ctx.player(player).ok_or(CommandError::NotFound("player"))?;
    // No worn item while transformed, as `item.clear` (`docs/spec/items/commands.md`; council R1-11): the card's
    // form reads the whole worn set.
    if matches!(place, ItemPlace::Worn(_)) && p.specialist.is_some() {
        return Err(CommandError::Refused("the player is transformed: turn back first"));
    }
    let item = p.items().get(place).ok_or(CommandError::Refused("no item there"))?;
    let (id, vnum, held) = (item.id, item.vnum, item.amount);
    let amount = args.number::<u16>("amount").map_err(usage)?.unwrap_or(held);
    if amount == 0 || amount > held {
        return Err(CommandError::Refused("the amount is 0 or above the stack"));
    }
    let source = source_of(ctx, "item.remove", call.caller);
    let now = ctx.now();
    let items = ctx
        .player_mut(player)
        .ok_or(CommandError::NotFound("player"))?
        .items_mut();
    let left = held - amount;
    let event = if left > 0 {
        if let Some(item) = items.get_mut(place) {
            item.amount = left;
        }
        ItemEvent {
            at: now,
            kind: ItemEventKind::Changed,
            item: Some(id),
            vnum,
            amount,
            source,
            detail: Some(format!("{{\"removed\":{amount},\"amount\":{left}}}").into()),
        }
    } else {
        items.remove(place);
        ItemEvent {
            at: now,
            kind: ItemEventKind::Destroyed,
            item: Some(id),
            vnum,
            amount,
            source,
            detail: None,
        }
    };
    items.log(event);
    match place {
        ItemPlace::Worn(slot) => {
            listing::send_equipment(ctx, player);
            ctx.emit(Event::TakenOff { player, slot });
        }
        _ => listing::send_slot(ctx, player, place),
    }
    ctx.request(Request::Save { player });
    let mut answer = player_answer(ctx, player);
    let _ = write!(
        answer,
        ",\"place\":\"{place}\",\"vnum\":{},\"removed\":{amount},\"left\":{left},\"name\":",
        vnum.get()
    );
    search::quote(&mut answer, item_name(ctx.view::<Reads>(), vnum));
    answer.push('}');
    Ok(answer)
}

const FAIRY_USAGE: &str = "item.fairy <rate> [player=<name>]";

/// `item.fairy <rate> [player]`: the worn fairy's element rate, from its definition's rate to its highest
/// (`element.max_rate`; its own rate when that is lower): what it gains beyond its definition is kept on the item
/// (`fairy_rate`, saved with it), an item event `changed`, `equip` again, [`Event::ItemChanged`] (the sheet follows),
/// and `pairy` to the player's map (to the player alone when the others do not see it).
///
/// Source: reference server, its `fairy-level`/`flevel`/`flvl`/`fairylevel` (the worn fairy's rate, `pairy`;
/// refused without a fairy; it takes any number and sends `pairy` to the caller alone: ours keeps the content's range
/// and shows the map, which otherwise sees the old rate until the next `in`: open question 3 of
/// `docs/plan/commands.md`).
pub const FAIRY: CommandSpec = CommandSpec {
    name: "item.fairy",
    aliases: &["fairylevel", "flvl", "flevel"],
    summary: "Sets the element rate of a player's worn fairy, within its definition's range.",
    params: const {
        &[
            Param::required("rate", ParamKind::Integer, "the rate, in percent"),
            PLAYER,
        ]
    },
    access: GAME_MASTER,
    reach: Reach::Find,
    chat: ChatForm::Template("{player}'s fairy {name}: {rate}%."),
    handler: fairy,
};

fn fairy(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let player = target(ctx, &call, FAIRY_USAGE)?;
    let rate = call
        .args()
        .required_number::<u16>("rate")
        .map_err(|_| CommandError::Usage(FAIRY_USAGE))?;
    let view = ctx.view::<Reads>();
    let place = ItemPlace::Worn(EquipSlot::Fairy);
    let p = ctx.player(player).ok_or(CommandError::NotFound("player"))?;
    let item = p.items().get(place).ok_or(CommandError::Refused("no fairy is worn"))?;
    let vnum = item.vnum;
    let element = view
        .item(vnum)
        .and_then(|stats| stats.element)
        .ok_or(CommandError::Refused("the fairy's definition has no element"))?;
    let most = element.max_rate.max(element.rate);
    if !(element.rate..=most).contains(&rate) {
        return Err(CommandError::Refused("the rate is outside the fairy's range"));
    }
    let extra = rate - element.rate;
    if let Some(lines) = lines_mut(ctx, player, place) {
        lines.fairy_rate = (extra > 0).then_some(extra);
    }
    tidy(ctx, player, place);
    changed(
        ctx,
        player,
        place,
        "item.fairy",
        call.caller,
        format!("{{\"fairy_rate\":{extra}}}"),
    );
    let morph = view
        .item_attributes(vnum)
        .map_or(0, |attributes| u16::try_from(attributes.morph).unwrap_or(0));
    let p = ctx.player(player).ok_or(CommandError::NotFound("player"))?;
    let packet = FairyLook {
        kind: 1,
        character: p.character(),
        fairy: FAIRY_FLAG,
        element: element.element as u8,
        rate,
        morph,
    };
    let audience = match p.instance() {
        Some(instance) if !p.flags.invisible => Audience::Map(instance),
        _ => Audience::Player(player),
    };
    ctx.broadcast(audience, &packet);
    let mut answer = player_answer(ctx, player);
    let _ = write!(
        answer,
        ",\"vnum\":{},\"rate\":{rate},\"extra\":{extra},\"name\":",
        vnum.get()
    );
    search::quote(&mut answer, item_name(view, vnum));
    answer.push('}');
    Ok(answer)
}

/// What `pairy` shows of a worn fairy: `4`.
///
/// Source: reference server, fairy packet (fairy flag `4`).
const FAIRY_FLAG: u8 = 4;

const SEARCH_USAGE: &str = "item.search [page] [limit] <text>";

/// `item.search [page] [limit] <text>`: the items whose English name holds the text (without case), or whose number
/// it is, by number, a page at a time (`game_api::search`, D177).
///
/// Source: reference server, its `searchitem`/`findItem`.
pub const SEARCH: CommandSpec = CommandSpec {
    name: "item.search",
    aliases: &["searchitem", "finditem"],
    summary: "Finds items by a part of their name, or their number.",
    params: search::PARAMS,
    access: Access {
        role: Role::GameMaster,
        changes_state: false,
    },
    reach: Reach::Find,
    chat: search::CHAT,
    handler: item_search,
};

fn item_search(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let query = search::Query::of(&call, SEARCH_USAGE)?;
    let view = ctx.view::<Reads>();
    let matches = view
        .all_item_attributes()
        .filter_map(|(vnum, attributes)| {
            let name = view
                .text(Lang::Uk, TextKey::new(TextTable::Item, attributes.name))
                .unwrap_or("");
            let number = u64::from(vnum.get());
            query.matches(number, name).then_some((number, name))
        })
        .collect();
    Ok(query.answer(matches))
}

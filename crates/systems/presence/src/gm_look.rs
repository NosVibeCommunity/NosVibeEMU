//! A game master's commands on how a character looks (`docs/spec/world/visibility.md` §5,
//! `docs/plan/commands.md` C.2): its gender (`player.gender`, `$sex`), hair colour and style (`player.hair_color`,
//! `player.hair_style`), size (`player.size`), camera zoom (`player.zoom`), and an effect played on it
//! (`effect.play`, `$eff`).
//!
//! The gender and hair are the character's appearance, saved with it (the save snapshot's looks, `visibility.md`
//! §5); the size and zoom are game master overrides (D175: not saved,
//! kept across map changes, gone when the player leaves the world), read where the packets are written: the size by
//! `in` and `c_mode` ([`crate::character::shown_size`]), the zoom at each map join ([`on_joined`]).

use crate::look::{appearance, mode, send_look};
use crate::visibility::{PRESENT_TO_JOINER, family_of, is_seen, mark_across_the_link, player_in};
use game_api::{
    Access, Audience, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Event, GmOverride, GmOverrideKind, Param,
    ParamKind, PlayerKey, Reach, Registrar, Role,
};
use ids::{Class, Gender, HairColor, HairStyle};
use packets::chat::{ChatText, MessageKind, ScreenMessage};
use packets::entity::EntityRef;
use packets::monsters::EntityEffect;
use packets::world::{CameraZoom, CharacterScale, GenderChanged};

/// The message the player reads in the middle of its screen after a gender change.
///
/// Source: reference server, its `sex` command (`INFORMATION_SHOUTMESSAGE_SEX_CHANGED`, in the middle); the English
/// text is ours: the key's text is not in the reference's sources (`visibility.md`, open questions).
pub const GENDER_CHANGED: &str = "Your gender has been changed.";

/// The effect a gender change plays on the player (the transformation's).
///
/// Source: reference server, its `sex` command (`Transform`, 196, in range).
pub const GENDER_EFFECT: u32 = 196;

/// The highest hair colour: the client's palette.
///
/// Source: reference server, the hair colour enum (0 to 127), which its `haircolor` command checks.
pub const MAX_HAIR_COLOR: u8 = 127;

/// The hair styles a character may wear.
///
/// Source: reference server, the hair style enum (0 to 4, 10 to 15).
pub const HAIR_STYLES: [u8; 11] = [0, 1, 2, 3, 4, 10, 11, 12, 13, 14, 15];

/// The highest effect number `effect.play` takes.
///
/// Source: reference server, its `eff` command (a 16-bit signed number).
pub const MAX_EFFECT: u32 = 32_767;

const GM: Access = Access {
    role: Role::GameMaster,
    changes_state: true,
};

const GENDER_USAGE: &str = "player.gender [male|female] [<player>]";
const HAIR_COLOR_USAGE: &str = "player.hair_color <0-127> [<player>]";
const HAIR_STYLE_USAGE: &str = "player.hair_style <0-4|10-15> [<player>]";
const SIZE_USAGE: &str = "player.size <1-255|off> [<player>]";
const ZOOM_USAGE: &str = "player.zoom <1-255|off> [<player>]";
const EFFECT_USAGE: &str = "effect.play <effect> [<player>]";

/// `player.gender`.
pub const GENDER: CommandSpec = CommandSpec {
    name: "player.gender",
    aliases: &["sex", "gender"],
    summary: "Changes a player's gender (the other one without a value). Refused while transformed.",
    params: const {
        &[
            Param::optional(
                "gender",
                ParamKind::Choice(&["male", "female"]),
                "male or female (default: the other)",
            ),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Template("{player} is now {gender}."),
    handler: gender,
};

/// `player.hair_color`.
pub const HAIR_COLOR: CommandSpec = CommandSpec {
    name: "player.hair_color",
    aliases: &["haircolor"],
    summary: "Changes a player's hair colour (0 to 127, the client's palette).",
    params: const {
        &[
            Param::required("color", ParamKind::Integer, "the colour, 0 to 127"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Template("{player}'s hair colour: {color}."),
    handler: hair_color,
};

/// `player.hair_style`.
pub const HAIR_STYLE: CommandSpec = CommandSpec {
    name: "player.hair_style",
    aliases: &["hairstyle"],
    summary: "Changes a player's hair style (0 to 4, 10 to 15; an adventurer 0 or 1); saved with the character.",
    params: const {
        &[
            Param::required("style", ParamKind::Integer, "the style: 0 to 4, 10 to 15"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Template("{player}'s hair style: {style}."),
    handler: hair_style,
};

/// `player.size`.
pub const SIZE: CommandSpec = CommandSpec {
    name: "player.size",
    aliases: &["size"],
    summary: "Draws a player bigger or smaller (1 to 255, 100 normal) until it leaves the world, or at its normal \
              size again (`off`). Not saved; kept across map changes.",
    params: const {
        &[
            Param::required("size", ParamKind::NumberOr(&["off"]), "1 to 255 (100 normal), or off"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Template("{player}'s size: {size}."),
    handler: size,
};

/// `player.zoom`.
pub const ZOOM: CommandSpec = CommandSpec {
    name: "player.zoom",
    aliases: &["zoom"],
    summary: "Sets a player's camera zoom (1 to 255) until it leaves the world, or the client's own again (`off`). \
              Not saved; kept across map changes.",
    params: const {
        &[
            Param::required("zoom", ParamKind::NumberOr(&["off"]), "1 to 255, or off"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Template("{player}'s zoom: {zoom}."),
    handler: zoom,
};

/// `effect.play`.
pub const EFFECT: CommandSpec = CommandSpec {
    name: "effect.play",
    aliases: &["eff"],
    summary: "Plays an effect on a player, seen by its map (by itself alone when it is an invisible game master).",
    params: const {
        &[
            Param::required("effect", ParamKind::Integer, "the effect's number, 0 to 32767"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Template("Effect {effect} on {player}."),
    handler: play_effect,
};

/// Registers the commands.
pub fn register(r: &mut Registrar<'_>) {
    for spec in [GENDER, HAIR_COLOR, HAIR_STYLE, SIZE, ZOOM, EFFECT] {
        r.command(spec);
    }
}

/// A gender by its word.
#[must_use]
pub fn parse_gender(word: &str) -> Option<Gender> {
    match word {
        "male" => Some(Gender::Male),
        "female" => Some(Gender::Female),
        _ => None,
    }
}

/// A gender's word.
#[must_use]
pub const fn gender_name(gender: Gender) -> &'static str {
    match gender {
        Gender::Male => "male",
        Gender::Female => "female",
    }
}

/// The value of a `size` or `zoom` word: `Some(Some(n))` for 1 to 255, `Some(None)` for `off`, `None` for anything
/// else.
#[must_use]
pub fn parse_override(word: &str) -> Option<Option<u8>> {
    if word == "off" {
        return Some(None);
    }
    match word.parse::<u8>() {
        Ok(0) | Err(_) => None,
        Ok(value) => Some(Some(value)),
    }
}

/// Whether `style` is a hair style `class` may wear: one of [`HAIR_STYLES`], an adventurer's at most style 1.
///
/// Source: reference server, the hair style enum, and its class change (an adventurer's style above 1 becomes 0).
#[must_use]
pub fn hair_style_allowed(class: Class, style: u8) -> bool {
    HAIR_STYLES.contains(&style) && (class != Class::Adventurer || style <= crate::class::ADVENTURER_MAX_HAIR)
}

/// The player named by the call's `player` argument (`Reach::Find`: looked for before anything else).
fn target(ctx: &Ctx<'_>, call: &CommandCall<'_>, usage: &'static str) -> Result<PlayerKey, CommandError> {
    let name = call.args().required("player").map_err(|_| CommandError::Usage(usage))?;
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
        .ok_or(CommandError::NotFound("player"))
}

/// Who sees `player`'s look change: its map (and the linked map), or itself alone when the others do not see it (an
/// invisible game master) or it stands on no map.
fn audience(ctx: &Ctx<'_>, player: PlayerKey) -> Audience {
    match ctx.player(player) {
        Some(p) if is_seen(p) => p.instance().map_or(Audience::Player(player), Audience::Map),
        _ => Audience::Player(player),
    }
}

/// The player's name, for an answer. Names hold only letters, digits, `_`, `*` and `-` (`persistence`), nothing
/// JSON escapes.
fn name_of<'c>(ctx: &'c Ctx<'_>, player: PlayerKey) -> &'c str {
    ctx.player(player).map_or("", |p| &*p.name)
}

/// `player.gender [male|female] [<player>]`: the gender set (the other one without a value), then the reference's
/// redraw: the message, `eq` and `p_sex` to the player, its `in` to the others of its map, `c_mode` to the map, the
/// transformation's effect to the map (to the player alone when the others do not see it).
///
/// Source: reference server, its `sex` command (toggles only: taking the gender is ours; `msg 0`, `eq`, `p_sex`, `in`
/// to the others, `gidx`, `c_mode`, effect 196 in range). Not sent: `gidx` (the family's name tag does not show the
/// gender). Its `c_mode` always sends morph 200 (a defect): ours draws the player's form. Refused while transformed
/// (ours, as `player.class`: the form is the card's, D111). The realm's directory is told (as a level change is).
fn gender(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let key = target(ctx, &call, GENDER_USAGE)?;
    let wanted = match call.args().get("gender") {
        None => None,
        Some(word) => Some(parse_gender(word).ok_or(CommandError::Usage(GENDER_USAGE))?),
    };
    let p = ctx.player_mut(key).ok_or(CommandError::NotFound("player"))?;
    if p.specialist.is_some() {
        return Err(CommandError::Refused("the player is transformed: turn back first"));
    }
    let now = wanted.unwrap_or(match p.appearance.gender {
        Gender::Male => Gender::Female,
        Gender::Female => Gender::Male,
    });
    p.appearance.gender = now;
    // Saved with the snapshot's looks (`saves.md`): a progress change sends the next save.
    p.progress_mut();
    // The realm's directory keeps the gender (D154): what a family reads of its members (their records at their next
    // entry, a new member's, the head's shown gender) is the new one (council R1-12).
    ctx.presence_changed(key);
    show_gender(ctx, key);
    Ok(format!(
        "{{\"player\":\"{}\",\"gender\":\"{}\"}}",
        name_of(ctx, key),
        gender_name(now)
    ))
}

/// The new gender drawn (see [`gender`]).
fn show_gender(ctx: &mut Ctx<'_>, key: PlayerKey) {
    let Some(p) = ctx.player(key) else {
        return;
    };
    let gender = p.appearance.gender;
    let me = EntityRef::player(p.character());
    let seen_on = p.instance().filter(|_| is_seen(p));
    ctx.send(
        key,
        &ScreenMessage {
            kind: MessageKind::Middle,
            message: ChatText::new(GENDER_CHANGED),
        },
    );
    send_look(ctx, key);
    ctx.send(key, &GenderChanged { gender });
    let size = crate::character::shown_size(ctx.world(), key);
    let form = ctx.player(key).map(|p| mode(p, size));
    let effect = EntityEffect {
        entity: me,
        effect: GENDER_EFFECT,
    };
    let Some(instance) = seen_on else {
        if let Some(form) = form {
            ctx.send(key, &form);
        }
        ctx.send(key, &effect);
        return;
    };
    let view = ctx.view::<crate::Reads>();
    ctx.broadcast_with(Audience::MapExcept(instance, key), |world, out| {
        if let Some((shown, at)) = world.player(key).and_then(|p| Some((p, p.location()?))) {
            out.packet(&player_in(
                view,
                shown,
                at,
                PRESENT_TO_JOINER,
                family_of(world, key),
                crate::character::shown_size(world, key),
            ));
        }
    });
    mark_across_the_link(ctx, instance, key);
    if let Some(form) = form {
        ctx.broadcast(Audience::Map(instance), &form);
    }
    ctx.broadcast(Audience::Map(instance), &effect);
}

/// `player.hair_color <colour> [<player>]`: the colour set, `eq` to the map.
///
/// Source: reference server, its `haircolor` command (the hair colour enum checked, `eq` to the map; on the caller
/// only: a target is ours).
fn hair_color(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let key = target(ctx, &call, HAIR_COLOR_USAGE)?;
    let color: u8 = call
        .args()
        .required_number("color")
        .map_err(|_| CommandError::Usage(HAIR_COLOR_USAGE))?;
    if color > MAX_HAIR_COLOR {
        return Err(CommandError::Usage(HAIR_COLOR_USAGE));
    }
    let p = ctx.player_mut(key).ok_or(CommandError::NotFound("player"))?;
    p.appearance.hair_color = HairColor::new(color);
    // Saved with the snapshot's looks, as the gender.
    p.progress_mut();
    show_look(ctx, key);
    Ok(format!("{{\"player\":\"{}\",\"color\":{color}}}", name_of(ctx, key)))
}

/// `player.hair_style <style> [<player>]`: the style set, `eq` to the map.
///
/// Source: *here* (the reference server has no such command): the hair style enum's codes, an adventurer's at most 1
/// (its class change), `eq` to the map as its `haircolor`.
fn hair_style(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let key = target(ctx, &call, HAIR_STYLE_USAGE)?;
    let style: u8 = call
        .args()
        .required_number("style")
        .map_err(|_| CommandError::Usage(HAIR_STYLE_USAGE))?;
    let p = ctx.player_mut(key).ok_or(CommandError::NotFound("player"))?;
    if !HAIR_STYLES.contains(&style) {
        return Err(CommandError::Usage(HAIR_STYLE_USAGE));
    }
    if !hair_style_allowed(p.appearance.class, style) {
        return Err(CommandError::Refused("an adventurer wears hair style 0 or 1"));
    }
    p.appearance.hair_style = HairStyle::new(style);
    // Saved with the snapshot's looks (`saves.md`): a progress change sends the next save.
    p.progress_mut();
    show_look(ctx, key);
    Ok(format!("{{\"player\":\"{}\",\"style\":{style}}}", name_of(ctx, key)))
}

/// `eq` of `player` to whoever sees it.
fn show_look(ctx: &mut Ctx<'_>, key: PlayerKey) {
    let to = audience(ctx, key);
    if let Some(packet) = ctx.player(key).map(appearance) {
        ctx.broadcast(to, &packet);
    }
}

/// `player.size <size|off> [<player>]`: the size override set or cleared, `char_sc` to the map. The players who come
/// later see it in its `in`, the player itself in its `c_mode` at each join.
///
/// Source: reference server, its `size` command (the entity's size, `char_sc` to the map; any byte, unchecked); the
/// player entity's normal size 100 (`visibility.md` §5). Not saved, kept across maps (D175). 0 is refused (ours).
fn size(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let key = target(ctx, &call, SIZE_USAGE)?;
    let word = call
        .args()
        .required("size")
        .map_err(|_| CommandError::Usage(SIZE_USAGE))?;
    match parse_override(word).ok_or(CommandError::Usage(SIZE_USAGE))? {
        Some(size) => {
            ctx.set_gm_override(key, GmOverride::Size(size))
                .map_err(|_| CommandError::NotFound("player"))?;
        }
        None => {
            ctx.clear_gm_override(key, GmOverrideKind::Size);
        }
    }
    let size = crate::character::shown_size(ctx.world(), key);
    let to = audience(ctx, key);
    if let Some(character) = ctx.player(key).map(game_api::Player::character) {
        ctx.broadcast(
            to,
            &CharacterScale {
                entity: EntityRef::player(character),
                size,
            },
        );
    }
    Ok(format!("{{\"player\":\"{}\",\"size\":{size}}}", name_of(ctx, key)))
}

/// `player.zoom <zoom|off> [<player>]`: the zoom override set or cleared, `guri 15` to the player (`0` when cleared:
/// the client's own).
///
/// Source: reference server, its `zoom` command (the zoom kept on the player, `guri 15 <zoom> 0 0` to it; any byte)
/// and its map join (the zoom sent again at every join). Not saved, kept across maps (D175).
fn zoom(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let key = target(ctx, &call, ZOOM_USAGE)?;
    let word = call
        .args()
        .required("zoom")
        .map_err(|_| CommandError::Usage(ZOOM_USAGE))?;
    let zoom = match parse_override(word).ok_or(CommandError::Usage(ZOOM_USAGE))? {
        Some(zoom) => {
            ctx.set_gm_override(key, GmOverride::Zoom(zoom))
                .map_err(|_| CommandError::NotFound("player"))?;
            zoom
        }
        None => {
            ctx.clear_gm_override(key, GmOverrideKind::Zoom);
            0
        }
    };
    ctx.send(key, &CameraZoom::new(zoom));
    Ok(format!("{{\"player\":\"{}\",\"zoom\":{zoom}}}", name_of(ctx, key)))
}

/// `effect.play <effect> [<player>]`: `eff 1 <id> <effect>` to the player's map (to the player alone when the others
/// do not see it).
///
/// Source: reference server, its `eff` command (the effect in range of the caller; a target is ours).
fn play_effect(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let key = target(ctx, &call, EFFECT_USAGE)?;
    let effect: u32 = call
        .args()
        .required_number("effect")
        .map_err(|_| CommandError::Usage(EFFECT_USAGE))?;
    if effect > MAX_EFFECT {
        return Err(CommandError::Usage(EFFECT_USAGE));
    }
    let to = audience(ctx, key);
    let character = ctx
        .player(key)
        .map(game_api::Player::character)
        .ok_or(CommandError::NotFound("player"))?;
    ctx.broadcast(
        to,
        &EntityEffect {
            entity: EntityRef::player(character),
            effect,
        },
    );
    Ok(format!("{{\"player\":\"{}\",\"effect\":{effect}}}", name_of(ctx, key)))
}

/// On [`Event::JoinedMap`]: a player with a game master's size or zoom gets its `char_sc` and `guri 15` again (the
/// others see the size in its `in`).
///
/// Source: reference server, map join (the joiner's scale and zoom sent at every join; ours only while set).
pub fn on_joined(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::JoinedMap { player } = *event else {
        return;
    };
    let overrides = ctx.world().gm_overrides().of(player);
    if overrides.size.is_none() && overrides.zoom.is_none() {
        return;
    }
    let Some(character) = ctx.player(player).map(game_api::Player::character) else {
        return;
    };
    if let Some(size) = overrides.size {
        ctx.send(
            player,
            &CharacterScale {
                entity: EntityRef::player(character),
                size,
            },
        );
    }
    if let Some(zoom) = overrides.zoom {
        ctx.send(player, &CameraZoom::new(zoom));
    }
}

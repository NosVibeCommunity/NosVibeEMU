//! `player.class` (`$class`): a game master changes a character's class (`docs/spec/toolkit/commands.md`).
//!
//! Presence sets the class and draws the new look; the other systems answer [`Event::ClassChanged`]: the stats
//! system rebuilds the sheet (`stat`), combat resets the skills and the quick bar (`ski`, `qslot`), rewards sends
//! `lev`. No `c_info`: the client takes it for a map entry and drops its map (the owner's play test 6).

use crate::look::{mode, send_look};
use crate::visibility::{PRESENT_TO_JOINER, is_seen, mark_across_the_link, player_in};
use game_api::{
    Access, Audience, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Entity, Event, Param, ParamKind,
    PlayerKey, Reach, Registrar, Role,
};
use ids::{Class, HairStyle};
use packets::chat::{ChatText, MessageKind, ScreenMessage};
use packets::entity::EntityRef;
use packets::monsters::EntityEffect;

const USAGE: &str = "player.class <0-4 | adventurer|swordsman|archer|mage|martial_artist> [<player>]";

/// `INFORMATION_SHOUTMESSAGE_CLASS_CHANGED` (reference server, English): shown in the middle of the screen.
pub const CLASS_CHANGED: &str = "Your class has been changed.";

/// The effects a class change plays on the player, in order: the job level up's, the transformation's, then the level
/// up's two.
///
/// Source: reference server, the class change (`JobLevelUp` 8, `Transform` 196, then `NormalLevelUp` 6 and its sub
/// effect 198).
pub const CLASS_EFFECTS: ([u32; 2], [u32; 2]) = ([8, 196], [6, 198]);

/// The highest job level an adventurer reaches: a change to adventurer lowers a higher one to it.
///
/// Source: reference server, the class change (a job level above 20 becomes 20 for an adventurer).
pub const ADVENTURER_MAX_JOB: u8 = 20;

/// The highest hair style an adventurer wears: a change to adventurer resets a higher one to style 0.
///
/// Source: reference server, the class change (a hair style above 1 becomes 0 for an adventurer).
pub const ADVENTURER_MAX_HAIR: u8 = 1;

/// Registers `player.class`.
pub fn register(r: &mut Registrar<'_>) {
    r.command(CommandSpec {
        name: "player.class",
        aliases: &["class", "changeclass"],
        summary: "Changes a player's class: 0 adventurer, 1 swordsman, 2 archer, 3 mage, 4 martial artist (or the \
                  name). Its skills become the new class's base skills, its quick bar is emptied. Refused while \
                  transformed.",
        params: const {
            &[
                Param::required(
                    "class",
                    ParamKind::Word,
                    "the class: 0 adventurer, 1 swordsman, 2 archer, 3 mage, 4 martial artist (or its name)",
                ),
                Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
            ]
        },
        access: Access {
            role: Role::GameMaster,
            changes_state: true,
        },
        reach: Reach::Find,
        chat: ChatForm::Template("{player}'s class: {class} (was {from})."),
        handler: change_class,
    });
}

/// The class a word names: its game code (`0` to `4`) or its name (`martial_artist`, `swordsman`, ...).
#[must_use]
pub fn parse_class(word: &str) -> Option<Class> {
    if let Ok(code) = word.parse::<u8>() {
        return Class::from_code(code);
    }
    [
        Class::Adventurer,
        Class::Swordsman,
        Class::Archer,
        Class::Mage,
        Class::MartialArtist,
    ]
    .into_iter()
    .find(|&class| content::class_name(class).eq_ignore_ascii_case(word))
}

/// `player.class <class> [<player>]`: sets the class (an adventurer's job level at most 20 and hair style at most 1),
/// the job experience 0; `ClassChanged`, then full HP and MP. The player is sent `eq`, the message and the effects,
/// its map its `c_mode`, the others of its map its `in` again ([`show_class`]).
///
/// Source: reference server, the game master's class command (no starting items, no faction, the job level kept) and
/// the class change it runs: the job experience 0, an adventurer's job level and hair capped, the class, full HP and
/// MP after the new maxima, `stat`, `lev`, `eq`, the effects and the message, `c_mode` to the map, `in` to the others,
/// the skills and quick bar; never `c_info`. It refuses nothing; refusing a transformed player is ours (the card's
/// skills and form are the card's, D111).
fn change_class(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let args = call.args();
    let usage = |_| CommandError::Usage(USAGE);
    // The player first: every shard but its own answers `NotFound` before anything else (`Reach::Find`).
    let name = args.required("player").map_err(usage)?;
    let key = find_player(ctx, name).ok_or(CommandError::NotFound("player"))?;
    let class = parse_class(args.required("class").map_err(usage)?).ok_or(CommandError::Usage(USAGE))?;
    let p = ctx.player_mut(key).ok_or(CommandError::NotFound("player"))?;
    if p.specialist.is_some() {
        return Err(CommandError::Refused("the player is transformed: turn back first"));
    }
    let from = p.appearance.class;
    p.appearance.class = class;
    if class == Class::Adventurer {
        if p.appearance.hair_style.code() > ADVENTURER_MAX_HAIR {
            p.appearance.hair_style = HairStyle::new(0);
        }
        p.levels.job = p.levels.job.min(ADVENTURER_MAX_JOB);
    }
    p.progress_mut().earned.job_xp = 0;
    let job = p.levels.job;
    ctx.emit(Event::ClassChanged { player: key });
    ctx.emit(Event::HealRequested {
        target: Entity::Player(key),
        hp: u32::MAX,
        mp: u32::MAX,
        healer: None,
    });
    show_class(ctx, key);
    let name = ctx.player(key).map_or("", |p| &*p.name);
    // Names hold only letters, digits, `_`, `*` and `-` (`persistence`), nothing JSON escapes.
    Ok(format!(
        "{{\"player\":\"{name}\",\"class\":\"{}\",\"code\":{},\"from\":\"{}\",\"job\":{job}}}",
        content::class_name(class),
        class.code(),
        content::class_name(from),
    ))
}

/// The new class drawn: `eq`, the job level up's and the transformation's effects with the message between them,
/// `c_mode` to the map, `in` to the others of the map (and across a link, with its `cl`), the level up's effects; to the
/// player alone when the others do not see it. Never `c_info`: the client reads it as a map entry and resets its map
/// (its view at cell 1×1, the portals and monsters gone until the next map change).
///
/// Source: reference server, the class change (`eq`, effect 8 in range, the message in the middle, effect 196,
/// `c_mode` to the map, `in` to the others, effects 6 and 198); the owner's play test 6 (2026-12-06: `c_info` reset
/// the client's map).
fn show_class(ctx: &mut Ctx<'_>, key: PlayerKey) {
    send_look(ctx, key);
    let Some(p) = ctx.player(key) else {
        return;
    };
    let seen_on = p.instance().filter(|_| is_seen(p));
    let me = EntityRef::player(p.character());
    let form = mode(p, crate::character::shown_size(ctx.world(), key));
    let (before, after) = CLASS_EFFECTS;
    let effect = |effect| EntityEffect { entity: me, effect };
    let play = |ctx: &mut Ctx<'_>, effect: &EntityEffect| match seen_on {
        Some(instance) => ctx.broadcast(Audience::Map(instance), effect),
        None => ctx.send(key, effect),
    };
    let [job, transform] = before;
    play(ctx, &effect(job));
    ctx.send(
        key,
        &ScreenMessage {
            kind: MessageKind::Middle,
            message: ChatText::new(CLASS_CHANGED),
        },
    );
    play(ctx, &effect(transform));
    let Some(instance) = seen_on else {
        ctx.send(key, &form);
        for id in after {
            play(ctx, &effect(id));
        }
        return;
    };
    ctx.broadcast(Audience::Map(instance), &form);
    let view = ctx.view::<crate::Reads>();
    ctx.broadcast_with(Audience::MapExcept(instance, key), |world, out| {
        if let Some((shown, at)) = world.player(key).and_then(|p| Some((p, p.location()?))) {
            out.packet(&player_in(
                view,
                shown,
                at,
                PRESENT_TO_JOINER,
                crate::visibility::family_of(world, key),
                crate::character::shown_size(world, key),
            ));
        }
    });
    mark_across_the_link(ctx, instance, key);
    for id in after {
        play(ctx, &effect(id));
    }
}

/// The player of the shard named `name` (names are unique without regard to case: `persistence`).
fn find_player(ctx: &Ctx<'_>, name: &str) -> Option<PlayerKey> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
}

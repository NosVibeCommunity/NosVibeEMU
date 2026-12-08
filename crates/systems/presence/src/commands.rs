//! Presence's command: a game master turns invisible or visible again (`player.invisible`, `$invisible`;
//! `docs/spec/world/visibility.md` §4).

use crate::look::send_look;
use crate::visibility::{PRESENT_TO_JOINER, player_in};
use game_api::{
    Access, Audience, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Param, ParamKind, PlayerKey, Reach,
    Registrar, Role,
};
use packets::entity::EntityRef;
use packets::world::EntityOut;

const USAGE: &str = "player.invisible [on|off] [<player>]";

/// Registers `player.invisible`.
pub fn register(r: &mut Registrar<'_>) {
    r.command(CommandSpec {
        name: "player.invisible",
        aliases: &["invisible"],
        summary: "Makes a game master invisible to the players of its map (`on`), visible again (`off`), or the other \
                  of the two (neither). Players are sent its `out` when it hides and its `in` when it shows again.",
        params: const {
            &[
                Param::optional(
                    "state",
                    ParamKind::Choice(&["on", "off"]),
                    "on or off (default: the other)",
                ),
                Param::optional(
                    "player",
                    ParamKind::Player,
                    "the game master's name (in game: yourself)",
                ),
            ]
        },
        access: Access {
            role: Role::GameMaster,
            changes_state: true,
        },
        reach: Reach::Find,
        chat: ChatForm::Field("text"),
        handler: invisible,
    });
}

/// `player.invisible`: sets the flag, then tells the game master its new look (`eq`) and the map what changed.
///
/// Source: reference server, the game master's `invisible` command: it toggles the flag, sends the game master its
/// `eq` (and a `cl`, not sent here: `visibility.md`, open questions), then `out` to everyone else on the map when it
/// hides, or its `in` to every session of the map, itself included, with the appearing effect, when it shows.
fn invisible(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let args = call.args();
    let usage = |_| CommandError::Usage(USAGE);
    // The player first: every shard but its own answers `NotFound` before anything else (`Reach::Find`).
    let name = args.required("player").map_err(usage)?;
    let key = find_player(ctx, name).ok_or(CommandError::NotFound("player"))?;
    let wanted = match args.get("state") {
        None => None,
        Some("on") => Some(true),
        Some("off") => Some(false),
        Some(_) => return Err(CommandError::Usage(USAGE)),
    };
    let player = ctx.player_mut(key).ok_or(CommandError::NotFound("player"))?;
    if !player.role().is_game_master() {
        // Here: only a game master's invisibility exists (`PlayerFlags::invisible`, `visibility.md` §4).
        return Err(CommandError::Refused("only a game master turns invisible"));
    }
    let was = player.flags.invisible;
    let now = wanted.unwrap_or(!was);
    player.flags.invisible = now;
    let (character, instance) = (player.character(), player.instance());
    if now != was {
        let view = ctx.view::<crate::Reads>();
        send_look(ctx, key);
        if let Some(instance) = instance {
            if now {
                let out = EntityOut {
                    entity: EntityRef::player(character),
                };
                ctx.broadcast(Audience::MapExcept(instance, key), &out);
            } else {
                ctx.broadcast_with(Audience::Map(instance), |world, out| {
                    let shown = world.player(key);
                    if let Some((shown, at)) = shown.and_then(|p| Some((p, p.location()?))) {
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
                crate::visibility::mark_across_the_link(ctx, instance, key);
            }
        }
        ctx.emit(game_api::Event::VisibilityChanged {
            player: key,
            invisible: now,
        });
    }
    let name = ctx.player(key).map_or("", |p| &*p.name);
    // Names hold only letters, digits, `_`, `*` and `-` (`persistence`), nothing JSON escapes.
    let text = if now { "is now invisible" } else { "is visible again" };
    Ok(format!(
        "{{\"player\":\"{name}\",\"invisible\":{now},\"text\":\"{name} {text}.\"}}"
    ))
}

/// The player of the shard named `name` (names are unique without regard to case: `persistence`).
fn find_player(ctx: &Ctx<'_>, name: &str) -> Option<PlayerKey> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
}

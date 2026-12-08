//! A player's friend commands (`docs/spec/toolkit/commands.md` §7, `docs/spec/social/friends.md`): `friend.add`
//! (`$fl`) and `friend.block` (`$bl`), by name, through the same paths as the client's `fins 1` and `blins`.

use crate::requests;
use game_api::{
    Access, Caller, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Param, ParamKind, PlayerKey, Reach, Role,
};
use ids::CharacterId;
use packets::chat::{ChatText, MessageKind, ScreenMessage};

/// The middle-screen message for a name nobody online has (`INFORMATION_MESSAGE_USER_NOT_FOUND`).
pub const USER_NOT_FOUND: &str = "User not found!";

const ADD_USAGE: &str = "friend.add <name>";
const BLOCK_USAGE: &str = "friend.block <name>";

/// A player's own command, in game.
const PLAYER: Access = Access {
    role: Role::Player,
    changes_state: true,
};

/// `friend.add <name>` (`$fl`): the caller asks the player of that name (on its shard) to be friends, as `fins 1`
/// does: the realm checks both sides and the friend system's own lines answer (the chat answer is empty). Nobody of
/// that name: "User not found!" in the middle of the screen. In game only.
///
/// Source: reference server, its `fl <nickname>` (a player's command: the session of that name on the channel, else
/// `msg` "User not found"; then the relation friend event of an invitation, as `fins` raises it).
pub const ADD: CommandSpec = CommandSpec {
    name: "friend.add",
    aliases: &["fl"],
    summary: "Asks a player, by name, to be your friend, as the client's friend request does.",
    params: const { &[Param::required("name", ParamKind::Word, "the player's name")] },
    access: PLAYER,
    reach: Reach::Find,
    chat: ChatForm::Field("text"),
    handler: add,
};

/// `friend.block <name>` (`$bl`): the caller blacklists the player of that name (on its shard), as `blins` does.
/// Nobody of that name: "User not found!". In game only.
///
/// Source: reference server, its `bl <nickname>` (as `fl`, then the relation block event, as `blins` raises it).
pub const BLOCK: CommandSpec = CommandSpec {
    name: "friend.block",
    aliases: &["bl"],
    summary: "Blacklists a player by name, as the client's blacklist request does.",
    params: const { &[Param::required("name", ParamKind::Word, "the player's name")] },
    access: PLAYER,
    reach: Reach::Find,
    chat: ChatForm::Field("text"),
    handler: block,
};

fn add(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    by_name(ctx, call, ADD_USAGE, requests::invite)
}

fn block(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    by_name(ctx, call, BLOCK_USAGE, requests::block_character)
}

/// The caller (in game only: the caller's own shard answers, the others find no player in game) and the character
/// named, then `then`; nobody of that name: the reference's "User not found!".
fn by_name(
    ctx: &mut Ctx<'_>,
    call: CommandCall<'_>,
    usage: &'static str,
    then: fn(&mut Ctx<'_>, PlayerKey, CharacterId) -> Result<(), game_api::PacketError>,
) -> Result<String, CommandError> {
    let Caller::Player(player) = call.caller else {
        return Err(CommandError::NotFound("player in game"));
    };
    let name = call.args().required("name").map_err(|_| CommandError::Usage(usage))?;
    // On the caller's channel only, however channels map to shards (council R1-8; the reference: the session of that
    // name on the channel).
    let channel = ctx.player(player).map(|p| p.channel());
    let found = ctx
        .world()
        .players()
        .find(|(_, p)| Some(p.channel()) == channel && p.name.eq_ignore_ascii_case(name))
        .map(|(_, p)| p.character());
    match found {
        Some(target) => then(ctx, player, target).map_err(|_| CommandError::Refused("not now"))?,
        None => ctx.send(
            player,
            &ScreenMessage {
                kind: MessageKind::Middle,
                message: ChatText::new(USER_NOT_FOUND),
            },
        ),
    }
    Ok(format!("{{\"found\":{},\"text\":\"\"}}", found.is_some()))
}

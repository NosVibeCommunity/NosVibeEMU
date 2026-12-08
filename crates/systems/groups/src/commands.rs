//! The groups' commands (`docs/spec/toolkit/commands.md`; `groups.md` §8): `group.list` (`$groups`) and
//! `group.sharing` (`$sharing`).

use game_api::social::Sharing;
use game_api::{
    Access, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Event, Param, ParamKind, PlayerKey, Reach,
    Registrar, Role,
};
use std::fmt::Write as _;

/// Registers the commands.
pub fn register(r: &mut Registrar<'_>) {
    r.command(LIST);
    r.command(SHARING);
}

/// `group.list`: every group of the shard: its number, share mode and members in join order (the first leads).
///
/// Source: plan (`docs/plan/phase-8.md`, "GM commands & agent toolkit": the scenarios inspect the groups).
pub const LIST: CommandSpec = CommandSpec {
    name: "group.list",
    aliases: &["groups"],
    summary: "Lists the shard's groups: number, share mode, members in join order.",
    params: &[],
    access: Access {
        role: Role::GameMaster,
        changes_state: false,
    },
    reach: Reach::Every,
    chat: ChatForm::Generic,
    handler: list,
};

fn list(ctx: &mut Ctx<'_>, _call: CommandCall<'_>) -> Result<String, CommandError> {
    let mut out = String::from("[");
    for (index, (id, group)) in ctx.world().social().groups.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let sharing = match group.sharing {
            Sharing::ByOrder => "by_order",
            Sharing::Everyone => "everyone",
        };
        let _ = write!(out, "{{\"id\":{},\"sharing\":\"{sharing}\",\"members\":[", id.get());
        for (place, &member) in group.members.iter().enumerate() {
            if place > 0 {
                out.push(',');
            }
            let name = ctx.player(member).map_or("", |p| &p.name);
            let _ = write!(out, "\"{name}\"");
        }
        out.push_str("]}");
    }
    out.push(']');
    Ok(out)
}

const SHARING_USAGE: &str = "group.sharing by_order|everyone [<player>]";

/// `group.sharing by_order|everyone [<player>]`: what the player's `gop 8 1` or `gop 8 0` asks (the share mode, the
/// leader's: [`Event::GroupSharingRequested`]), for a test or a game master before the options' owner sends it.
///
/// Source: plan (`docs/plan/phase-8.md`, D158: the options raise the event, the groups handle it).
pub const SHARING: CommandSpec = CommandSpec {
    name: "group.sharing",
    aliases: &["sharing"],
    summary: "Asks for a group's share mode as the player's `gop 8` does.",
    params: const {
        &[
            Param::required("mode", ParamKind::Choice(&["by_order", "everyone"]), "the share mode"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: Access {
        role: Role::GameMaster,
        changes_state: true,
    },
    reach: Reach::Find,
    chat: ChatForm::Generic,
    handler: sharing,
};

fn sharing(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(SHARING_USAGE);
    let args = call.args();
    let by_order = args.required("mode").map_err(usage)? == "by_order";
    let name = args.required("player").map_err(usage)?;
    let player = target_player(ctx, name)?;
    ctx.emit(Event::GroupSharingRequested { player, by_order });
    Ok(format!("{{\"by_order\":{by_order}}}"))
}

fn target_player(ctx: &Ctx<'_>, name: &str) -> Result<PlayerKey, CommandError> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
        .ok_or(CommandError::NotFound("player"))
}

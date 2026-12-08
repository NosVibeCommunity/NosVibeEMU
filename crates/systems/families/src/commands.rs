//! The families' commands (`docs/spec/toolkit/commands.md`): `family.xp` (`$fxp`) gives a member's family
//! experience; `family.inspect` (`$family`) shows what a player's shard caches of its family.

use crate::Reads;
use crate::founding::wall;
use crate::members::ask;
use crate::summary::{self, family};
use game_api::realm::families::FamiliesRequest;
use game_api::{
    Access, Caller, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Param, ParamKind, PlayerKey, Reach,
    Registrar, Role,
};

const XP_USAGE: &str = "family.xp <player> <amount>";
const INSPECT_USAGE: &str = "family.inspect <player>";

/// The most family experience one command gives (the last official level's least, twice).
pub const MAX_XP: u64 = 200_000_000;

/// Registers `family.xp` and `family.inspect`.
pub fn register(r: &mut Registrar<'_>) {
    r.command(CommandSpec {
        name: "family.xp",
        aliases: &["fxp"],
        summary: "Gives the family of a player family experience (FXP), written in its history under the game \
                  master's name (the player's when an operator gives it).",
        params: const {
            &[
                Param::required("player", ParamKind::Player, "a member of the family"),
                Param::required("amount", ParamKind::Integer, "how much (1 to 200,000,000)"),
            ]
        },
        access: Access {
            role: Role::GameMaster,
            changes_state: true,
        },
        reach: Reach::Find,
        chat: ChatForm::Generic,
        handler: xp,
    });
    r.command(CommandSpec {
        name: "family.inspect",
        aliases: &["family"],
        summary: "Shows a player's family as its shard caches it: the family, its level, faction and upgrades, the \
                  player's rank and warehouse right, and the bonuses and capacities the content gives the upgrades.",
        params: const { &[Param::required("player", ParamKind::Player, "who")] },
        access: Access {
            role: Role::GameMaster,
            changes_state: false,
        },
        reach: Reach::Find,
        chat: ChatForm::Generic,
        handler: inspect,
    });
}

fn find_player(ctx: &Ctx<'_>, name: &str) -> Option<PlayerKey> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
}

/// `family.xp`: the realm adds the experience to the player's family (its level from `[experience] levels`), logged
/// as a game master's (`FamilyXP`, research 2 §1.6).
///
/// Source: reference servers, the family experience command (the history's FamilyXP entry, a game master's only).
fn xp(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let args = call.args();
    let name = args.required("player").map_err(|_| CommandError::Usage(XP_USAGE))?;
    let key = find_player(ctx, name).ok_or(CommandError::NotFound("player"))?;
    let amount: u64 = args
        .required_number("amount")
        .map_err(|_| CommandError::Usage(XP_USAGE))?;
    if !(1..=MAX_XP).contains(&amount) {
        return Err(CommandError::Usage(XP_USAGE));
    }
    let Some(family_name) = family(ctx, key).map(|f| f.name.clone()) else {
        return Err(CommandError::Refused("the player is in no family"));
    };
    let giver = match call.caller {
        Caller::Player(gm) => gm,
        Caller::Operator => key,
    };
    let character = ctx
        .player(giver)
        .map(game_api::Player::character)
        .ok_or(CommandError::NotFound("player"))?;
    let view = ctx.view::<Reads>();
    let levels = view.family_rules().experience().levels.clone().into_boxed_slice();
    let limits = summary::limits(view, family(ctx, key));
    let wall = wall(ctx);
    ask(
        ctx,
        FamiliesRequest::Experience {
            character,
            family: family_name.clone(),
            amount,
            levels,
            limits,
            wall,
        },
    );
    Ok(format!(
        "{{\"family\":{},\"amount\":{amount}}}",
        json_string(&family_name)
    ))
}

/// `family.inspect`: the player's cached family (`null` outside one).
fn inspect(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let args = call.args();
    let name = args
        .required("player")
        .map_err(|_| CommandError::Usage(INSPECT_USAGE))?;
    let key = find_player(ctx, name).ok_or(CommandError::NotFound("player"))?;
    let Some(f) = family(ctx, key) else {
        return Ok("null".to_owned());
    };
    let upgrades: Vec<String> = f.upgrades.iter().map(u32::to_string).collect();
    Ok(format!(
        "{{\"id\":{},\"name\":{},\"level\":{},\"rank\":{},\"faction\":{},\"warehouse\":{},\"upgrades\":[{}],\
         \"attack_defence\":{},\"potion\":{},\"capacity\":{},\"stash\":{}}}",
        f.id.get(),
        json_string(&f.name),
        f.level,
        f.rank,
        f.faction,
        f.warehouse,
        upgrades.join(","),
        f.attack_defence,
        f.potion,
        f.capacity,
        f.stash
    ))
}

/// `text` as a JSON string (a family name holds letters, digits, `_`, `-` and `*`; anything else is escaped).
fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

//! The families' commands (`docs/spec/toolkit/commands.md`): `family.xp` (`$fxp`) gives a member's family
//! experience; `family.inspect` (`$family`) shows what a player's shard caches of its family; `family.cooldown`
//! (`$familycooldown`) ends a player's rejoin cooldown.

use crate::Reads;
use crate::founding::wall;
use crate::members::ask;
use crate::summary::{self, family};
use game_api::realm::families::FamiliesRequest;
use game_api::{
    Access, Caller, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Param, ParamKind, PlayerKey, Reach,
    Registrar, Request, Role,
};

const XP_USAGE: &str = "family.xp <player> <amount>";
const INSPECT_USAGE: &str = "family.inspect <player>";
const COOLDOWN_USAGE: &str = "family.cooldown <player>";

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
        chat: ChatForm::Template("{amount:n} FXP for family {family}."),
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
    r.command(CommandSpec {
        name: "family.cooldown",
        aliases: &["familycooldown"],
        summary: "Ends a player's family rejoin cooldown: it may join or found a family at once.",
        params: const { &[Param::required("player", ParamKind::Player, "who")] },
        access: Access {
            role: Role::Administrator,
            changes_state: true,
        },
        reach: Reach::Find,
        chat: ChatForm::Template("{player} may join a family now."),
        handler: cooldown,
    });
}

/// `family.cooldown`: the rejoin cooldown ends: the leave the player's save carries is forgotten (saved), and the realm
/// forgets the one it remembers ([`FamiliesRequest::ClearCooldown`]). `had_cooldown`: whether the save carried one
/// (the realm's own is not known here).
///
/// Source: reference server, its `family-cooldown <target>` (a game administrator's: the join cooldown removed, or
/// "Player didn't had family any cooldown." when there was none: ours answers both alike, since the realm's memory is
/// asked, not read).
fn cooldown(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let name = call
        .args()
        .required("player")
        .map_err(|_| CommandError::Usage(COOLDOWN_USAGE))?;
    let key = find_player(ctx, name).ok_or(CommandError::NotFound("player"))?;
    let p = ctx.player_mut(key).ok_or(CommandError::NotFound("player"))?;
    let character = p.character();
    let mut social = p.progress().social();
    let had = social.family_left_at.take().is_some();
    if had {
        p.progress_mut().set_social(social);
        ctx.request(Request::Save { player: key });
    }
    ask(ctx, FamiliesRequest::ClearCooldown { character });
    let name = ctx.player(key).map_or("", |p| &*p.name);
    Ok(format!("{{\"player\":\"{name}\",\"had_cooldown\":{had}}}"))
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

//! The economy's commands that live with the gold (`docs/spec/economy/durability.md`, `docs/spec/toolkit/commands.md`):
//! `player.gold` (`$gold`) through the one gold path (D140); for development only, `upgrade.force` (D143: the forced
//! outcomes the upgrades system takes) and `economy.attempt`, a durable action (D141) the scenarios drive until the
//! upgrades system has its own.

use crate::send_gold;
use game_api::{
    Access, Caller, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, ForcedOutcome, GoldRefused, MAX_FORCED,
    Param, ParamKind, PlayerKey, Reach, Registrar, Role,
};
use packets::chat::{ChatColor, ChatText, Speech};
use packets::entity::EntityRef;
use packets::rewards::Gold;
use std::fmt::Write as _;

/// Registers the commands.
pub fn register(r: &mut Registrar<'_>) {
    r.command(GOLD);
    r.development_command(FORCE);
    r.development_command(ATTEMPT);
}

const GM: Access = Access {
    role: Role::GameMaster,
    changes_state: true,
};

/// The player a command names.
fn target(ctx: &Ctx<'_>, name: &str) -> Result<PlayerKey, CommandError> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
        .ok_or(CommandError::NotFound("player"))
}

/// The source of a command's gold or item event: `command <name> by <character>` (or `by operator`).
fn source(ctx: &Ctx<'_>, command: &str, caller: Caller) -> String {
    match caller {
        Caller::Player(key) if let Some(p) = ctx.player(key) => format!("command {command} by {}", p.character()),
        _ => format!("command {command} by operator"),
    }
}

const fn refusal(refused: GoldRefused) -> CommandError {
    match refused {
        GoldRefused::AboveLimit => CommandError::Refused("the gold would pass the limit"),
        GoldRefused::BelowZero => CommandError::Refused("not enough gold"),
    }
}

const GOLD_USAGE: &str = "player.gold <amount>|+<n>|-<n> [<player>]";

/// `player.gold <amount>|+<n>|-<n> [<player>]`: sets the gold, or adds or takes some, through the one gold path
/// (logged, refused past the limit or below 0); `gold` to the player.
///
/// Source: plan (`docs/plan/phase-7.md`, "GM commands").
pub const GOLD: CommandSpec = CommandSpec {
    name: "player.gold",
    aliases: &["gold"],
    summary: "Sets a player's gold (or adds +n, takes -n), logged as a gold event.",
    params: const {
        &[
            Param::required("amount", ParamKind::Word, "the gold, or +n to add, -n to take"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Template("{player}'s gold: {gold:n} ({delta:+n})."),
    handler: set_gold,
};

fn set_gold(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(GOLD_USAGE);
    let args = call.args();
    let player = target(ctx, args.required("player").map_err(usage)?)?;
    let amount = args.required("amount").map_err(usage)?;
    let gold = ctx.player(player).map_or(0, |p| p.progress().gold());
    let number = |text: &str| text.parse::<u64>().ok().and_then(|n| i64::try_from(n).ok());
    let delta = match amount.as_bytes().first() {
        Some(b'+') => number(&amount[1..]),
        Some(b'-') => number(&amount[1..]).map(|n| -n),
        _ => number(amount).and_then(|target| target.checked_sub(i64::try_from(gold).ok()?)),
    }
    .ok_or(CommandError::Usage(GOLD_USAGE))?;
    let source = source(ctx, GOLD.name, call.caller);
    let after = ctx.change_gold(player, delta, &source, None).map_err(refusal)?;
    send_gold(ctx, player);
    // Names hold only letters, digits, `_`, `*` and `-` (`persistence`), nothing JSON escapes.
    let name = ctx.player(player).map_or("", |p| &*p.name);
    Ok(format!("{{\"player\":\"{name}\",\"gold\":{after},\"delta\":{delta}}}"))
}

const FORCE_USAGE: &str =
    "upgrade.force <success|fail|fixed|destroy|ruin|downgrade|<value>|clear> [<count>] [<player>]";

/// `upgrade.force <outcome> [<count>] [<player>]` (development only, D143): the player's next `count` attempts (1 by
/// default, at most 1000) take `outcome` without drawing, after the ones forced before; `clear` forgets them. Answers
/// the queue.
///
/// Source: plan (`docs/plan/phase-7.md`, D143).
pub const FORCE: CommandSpec = CommandSpec {
    name: "upgrade.force",
    aliases: &[],
    summary: "Forces the outcome of a player's next attempts (development only).",
    params: const {
        &[
            Param::required(
                "outcome",
                ParamKind::Word,
                "success, fail, fixed, destroy, ruin, downgrade, a value, or clear",
            ),
            Param::optional("count", ParamKind::Integer, "how many attempts (1 to 1000, default 1)"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: Access {
        role: Role::Administrator,
        changes_state: true,
    },
    reach: Reach::Find,
    chat: ChatForm::Generic,
    handler: force,
};

fn force(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(FORCE_USAGE);
    let args = call.args();
    let player = target(ctx, args.required("player").map_err(usage)?)?;
    let outcome = args.required("outcome").map_err(usage)?;
    let count = args.number::<u16>("count").map_err(usage)?.unwrap_or(1);
    let p = ctx.player_mut(player).ok_or(CommandError::NotFound("player"))?;
    if outcome == "clear" {
        p.clear_forced();
    } else {
        let outcome = ForcedOutcome::parse(outcome).ok_or(CommandError::Usage(FORCE_USAGE))?;
        if !(1..=MAX_FORCED).contains(&count) {
            return Err(CommandError::Usage(FORCE_USAGE));
        }
        p.force(outcome, count);
    }
    let mut answer = String::from("{\"forced\":[");
    for (n, (outcome, count)) in p.interaction().into_iter().flat_map(|i| i.forced()).enumerate() {
        if n > 0 {
            answer.push(',');
        }
        let _ = write!(answer, "[\"{}\",{count}]", outcome.name());
    }
    answer.push_str("]}");
    Ok(answer)
}

const ATTEMPT_USAGE: &str = "economy.attempt <delta> [<player>]";

/// The line an attempt holds after its `gold`.
pub const ATTEMPT_DONE: &str = "The attempt is done.";

/// `economy.attempt <delta> [<player>]` (development only): a durable action for the scenarios (D141) until the
/// upgrades system has its own. Refused while an answer is held (busy); else the gold changes by `delta` (source
/// `command economy.attempt by …`) and the answer (`gold`, then a green chat line) is held until the save that holds
/// it is stored. Answers the gold after it.
pub const ATTEMPT: CommandSpec = CommandSpec {
    name: "economy.attempt",
    aliases: &[],
    summary: "A durable test action: changes the gold and holds its answer until stored (development only).",
    params: const {
        &[
            Param::required("delta", ParamKind::Integer, "the change of gold"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: Access {
        role: Role::Administrator,
        changes_state: true,
    },
    reach: Reach::Find,
    chat: ChatForm::Generic,
    handler: attempt,
};

fn attempt(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(ATTEMPT_USAGE);
    let args = call.args();
    let player = target(ctx, args.required("player").map_err(usage)?)?;
    let delta = args.required_number::<i64>("delta").map_err(usage)?;
    // Every check before anything changes (D144's shape): busy first.
    ctx.durable(player)
        .map_err(|_| CommandError::Refused("busy: an earlier answer waits for its save"))?;
    let source = source(ctx, ATTEMPT.name, call.caller);
    let detail = format!("{{\"delta\":{delta}}}");
    let gold = ctx
        .change_gold(player, delta, &source, Some(&detail))
        .map_err(refusal)?;
    let character = ctx.player(player).map(game_api::Player::character);
    let mut hold = ctx.hold(player);
    hold.send(&Gold { gold, bank: 0 });
    if let Some(character) = character {
        hold.send(&Speech {
            speaker: EntityRef::player(character).into(),
            color: ChatColor::GREEN,
            message: ChatText::new(ATTEMPT_DONE),
        });
    }
    Ok(format!("{{\"gold\":{gold},\"held\":true}}"))
}

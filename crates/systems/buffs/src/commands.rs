//! The buffs system's command (`docs/spec/toolkit/commands.md`; plan, "GM commands"): `buff.apply` (`$buff`).

use crate::apply::land;
use crate::end::{Why, end};
use game_api::{
    Access, ChatForm, ClientId, CommandCall, CommandError, CommandSpec, Ctx, Entity, EntityKind, Param, ParamKind,
    PlayerKey, Reach, Registrar, Role,
};
use ids::CardId;

/// Registers the command.
pub fn register(r: &mut Registrar<'_>) {
    r.command(APPLY);
}

const USAGE: &str = "buff.apply <card>|clear [<level>] [<monster>|<mate>] [<player>]";

/// `buff.apply <card> [<level>] [<monster>] [<player>]`: puts a card on a player as if it cast it on itself (its
/// level, or the one given), or with `monster` on that monster of its map (its client ID), or with `mate` on its team
/// member of that kind standing on its map, cast by the player; `buff.apply clear` ends every buff of the player (or
/// the monster, or the mate). Answers what became of it.
///
/// Source: plan (`docs/plan/phase-5.md`, "GM commands").
pub const APPLY: CommandSpec = CommandSpec {
    name: "buff.apply",
    aliases: &["buff"],
    summary: "Puts a buff card on a player or a monster of its map (or clears their buffs).",
    params: const {
        &[
            Param::required("card", ParamKind::Word, "a card's number, or `clear`"),
            Param::optional(
                "level",
                ParamKind::Integer,
                "the caster's level (default: the player's)",
            ),
            Param::optional(
                "monster",
                ParamKind::Integer,
                "a monster's client ID on the player's map",
            ),
            Param::optional(
                "mate",
                ParamKind::Choice(&["pet", "partner"]),
                "the player's team pet or partner on its map",
            ),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: Access {
        role: Role::GameMaster,
        changes_state: true,
    },
    reach: Reach::Find,
    chat: ChatForm::Generic,
    handler: apply,
};

fn apply(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(USAGE);
    let args = call.args();
    let name = args.required("player").map_err(usage)?;
    let player = by_name(ctx, name).ok_or(CommandError::NotFound("player"))?;
    let mate = args.get("mate").and_then(game_api::CompanionKind::from_name);
    let holder = match args.number::<u32>("monster").map_err(usage)? {
        None if args.get("mate").is_some() => {
            let p = ctx.player(player).ok_or(CommandError::NotFound("player"))?;
            let key = mate
                .and_then(|kind| p.companions()?.team(kind)?.mate())
                .filter(|&key| ctx.mate(key).is_some())
                .ok_or(CommandError::NotFound("mate"))?;
            Entity::Mate(key)
        }
        None => Entity::Player(player),
        Some(id) => {
            let instance = ctx
                .player(player)
                .and_then(game_api::Player::instance)
                .ok_or(CommandError::Refused("the player stands on no map"))?;
            ctx.world()
                .entity_by_client_id(instance, EntityKind::Monster, ClientId::new(id))
                .ok_or(CommandError::NotFound("monster"))?
        }
    };
    match args.required("card").map_err(usage)? {
        "clear" => {
            let mut cleared = 0;
            while let Some(card) = ctx
                .effects(holder)
                .and_then(|effects| effects.buffs().first())
                .map(|buff| buff.card)
            {
                end(ctx, holder, card, Why::Removed);
                cleared += 1;
            }
            Ok(format!("{{\"cleared\":{cleared}}}"))
        }
        number => {
            let card = CardId::new(number.parse::<u16>().map_err(|_| CommandError::Usage(USAGE))?);
            let own = ctx.player(player).map_or(1, |p| p.levels.level);
            let level = match args.number::<u8>("level").map_err(usage)? {
                Some(level) => level,
                None => own,
            };
            let landing = land(ctx, holder, card, Some(Entity::Player(player)), level);
            Ok(format!(
                "{{\"card\":{},\"landing\":\"{}\"}}",
                card.get(),
                landing.name()
            ))
        }
    }
}

/// The player of the shard named `name`, without case.
fn by_name(ctx: &Ctx<'_>, name: &str) -> Option<PlayerKey> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
}

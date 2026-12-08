//! Mail's command (`docs/spec/toolkit/commands.md`): `mail.parcel` (`$parcel`), a game master's parcel.

use crate::Reads;
use content::Lang;
use game_api::realm::{MailRequest, RealmRequest};
use game_api::{
    Access, Caller, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Param, ParamKind, Reach, Registrar, Role,
};
use ids::{ItemVnum, TextKey, TextTable};
use serde_free::json_name;

const USAGE: &str = "mail.parcel <player> <vnum> [amount]";

/// Registers `mail.parcel`.
pub fn register(r: &mut Registrar<'_>) {
    r.command(CommandSpec {
        name: "mail.parcel",
        aliases: &["parcel", "gift"],
        summary: "Sends a new item to a character by name, online on any channel or offline, as a parcel from the game \
                  master: the item is made and written in escrow with the game master's save (its `created` and `sent` \
                  events), and the receiver sees it once stored. In game only: the item's events are the game \
                  master's.",
        params: const {
            &[
                Param::required("player", ParamKind::Word, "the receiver's name"),
                Param::required("vnum", ParamKind::Integer, "the item"),
                Param::optional(
                    "amount",
                    ParamKind::Integer,
                    "how many (1 to the item's stack, 1 for wearables)",
                ),
            ]
        },
        access: Access {
            role: Role::GameMaster,
            changes_state: true,
        },
        reach: Reach::Find,
        chat: ChatForm::Template(
            "Parcel of {requested.amount} × {requested.name} ({requested.vnum}) on its way to {requested.to}.",
        ),
        handler: parcel,
    });
}

/// `mail.parcel`: checked here (the item, the amount); the realm finds the receiver (online, else in the store) and
/// reserves the parcel for the game master, whose shard makes it ([`crate::parcels::reserved`]). Only the game
/// master's own shard answers (`Reach::Find`: every other one answers "not found").
fn parcel(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let Caller::Player(player) = call.caller else {
        return Err(CommandError::NotFound("game master in game"));
    };
    let from = ctx
        .player(player)
        .map(game_api::Player::character)
        .ok_or(CommandError::NotFound("game master in game"))?;
    let args = call.args();
    let usage = |_| CommandError::Usage(USAGE);
    let to = args.required("player").map_err(usage)?;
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
    if ctx.durable(player).is_err() {
        return Err(CommandError::Refused("an earlier answer waits for its save; try again"));
    }
    ctx.realm(RealmRequest::Mail(MailRequest::Parcel {
        from,
        to: to.into(),
        vnum: vnum.get(),
        amount,
    }));
    let name = view
        .text(Lang::Uk, TextKey::new(TextTable::Item, attributes.name))
        .unwrap_or("");
    Ok(format!(
        "{{\"requested\":{{\"to\":\"{}\",\"vnum\":{},\"amount\":{amount},\"name\":\"{}\"}}}}",
        json_name(to),
        vnum.get(),
        json_name(name)
    ))
}

/// A name for a JSON string (names are ASCII letters, digits and a few marks; quotes and backslashes are dropped).
mod serde_free {
    pub fn json_name(name: &str) -> String {
        name.chars()
            .filter(|c| *c != '"' && *c != '\\' && !c.is_control())
            .collect()
    }
}

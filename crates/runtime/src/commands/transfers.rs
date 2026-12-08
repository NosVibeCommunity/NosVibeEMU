//! The world's commands of multi-entity durability (D156, `docs/spec/economy/durability.md` §6): `item.transfer` moves
//! a whole item from one player to another of the same shard in one joint save (a trade's path, before trade itself);
//! `realm.probe` (development) reserves a realm operation and saves its player with it (`SaveWith`). Both hold their
//! answers until stored, so `world.fail_saves` shows the retry; `audit.check` and `audit.realm` stay clean.

use content::Lang;
use game_api::realm::{RealmAnswer, RealmAnswerKind, RealmOp, RealmRequest, RealmWrite, Refusal};
use game_api::{
    Access, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Event, Param, ParamKind, PlayerKey, Reach,
    Registrar, Role,
};
use ids::{Pocket, TextKey, TextTable};
use packets::chat::{ChatColor, ChatText, Speech};
use packets::entity::EntityRef;
use serde_json::json;
use world::items::{ItemEvent, ItemEventKind, ItemPlace};

const TRANSFER_USAGE: &str = "item.transfer <player> <to> <pocket> <slot>";
const PROBE_USAGE: &str = "realm.probe <player> <key>";

/// Registers `item.transfer`, `realm.probe` and the probe's realm answers.
pub(crate) fn register(r: &mut Registrar<'_>) {
    r.command(CommandSpec {
        name: "item.transfer",
        aliases: &["give"],
        summary: "Moves a whole item from a player's pocket slot to the first free slot of the same pocket of another \
                  player of the same channel's shard, with its number (D155: `sent` and `received` item events), both \
                  saved in one joint save (D156): both answers are held until it is stored.",
        params: const {
            &[
                Param::required("player", ParamKind::Player, "who gives"),
                Param::required("to", ParamKind::Word, "who takes (a character's name)"),
                Param::required("pocket", ParamKind::Integer, "0 equipment, 1 main, 2 etc"),
                Param::required("slot", ParamKind::Integer, "the slot"),
            ]
        },
        access: Access {
            role: Role::GameMaster,
            changes_state: true,
        },
        reach: Reach::Find,
        chat: ChatForm::Template("Gave {amount} × item {vnum} to {to}."),
        handler: item_transfer,
    });
    r.development_command(CommandSpec {
        name: "realm.probe",
        aliases: &[],
        summary: "Reserves a probe operation on `key` with the realm (D156) and, once reserved, saves the player with it \
                  (`SaveWith`); its answer is held until stored, and the realm makes the operation final then. A key held \
                  by another probe is refused.",
        params: const {
            &[
                Param::required("player", ParamKind::Player, "the character"),
                Param::required("key", ParamKind::Integer, "what the operation locks"),
            ]
        },
        access: Access {
            role: Role::Administrator,
            changes_state: true,
        },
        reach: Reach::Find,
        chat: ChatForm::Generic,
        handler: realm_probe,
    });
    r.realm_answer(RealmAnswerKind::Probe, probe_answered);
}

fn find_player(ctx: &Ctx<'_>, name: &str) -> Option<PlayerKey> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
}

/// A chat line to `player`, held with its answer.
fn hold_line(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str) {
    let Some(character) = ctx.player(player).map(game_api::Player::character) else {
        return;
    };
    ctx.hold(player).send(&Speech {
        speaker: EntityRef::player(character).into(),
        color: ChatColor::YELLOW,
        message: ChatText::new(text),
    });
}

fn item_transfer(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let args = call.args();
    let usage = || CommandError::Usage(TRANSFER_USAGE);
    let from =
        find_player(ctx, args.required("player").map_err(|_| usage())?).ok_or(CommandError::NotFound("player"))?;
    let to = find_player(ctx, args.required("to").map_err(|_| usage())?).ok_or(CommandError::NotFound("player"))?;
    let pocket = args.required_number::<u8>("pocket").map_err(|_| usage())?;
    let slot = args.required_number::<u8>("slot").map_err(|_| usage())?;
    let pocket = Pocket::from_code(pocket)
        .filter(|pocket| matches!(pocket, Pocket::Equipment | Pocket::Main | Pocket::Etc))
        .ok_or_else(usage)?;
    if from == to {
        return Err(CommandError::Refused("a player does not give to itself"));
    }
    if ctx.durable(from).is_err() || ctx.durable(to).is_err() {
        return Err(CommandError::Refused("an earlier answer waits for its save; try again"));
    }
    let place = ItemPlace::Pocket(pocket, slot);
    let (giver, item) = {
        let p = ctx.player(from).ok_or(CommandError::NotFound("player"))?;
        let item = p.items().get(place).ok_or(CommandError::NotFound("item"))?.clone();
        (p.character(), item)
    };
    let (taker, target) = {
        let p = ctx.player(to).ok_or(CommandError::NotFound("player"))?;
        let target = p
            .items()
            .first_free(pocket)
            .ok_or(CommandError::Refused("the taker's pocket is full"))?;
        (p.character(), target)
    };
    // The transfer's number: a fresh item number, never given twice across the shards (D66), so an item that comes
    // back pairs each `sent` with its own `received`.
    let reference = ctx
        .new_item_id(item.vnum)
        .map_err(|_| CommandError::Refused("no number for the transfer now; try again"))?
        .get();
    let now = ctx.now();
    let source: Box<str> = format!("command item.transfer {reference}").into();
    let taken = ctx
        .player_mut(from)
        .and_then(|p| p.items_mut().remove(place))
        .ok_or(CommandError::NotFound("item"))?;
    if let Some(p) = ctx.player_mut(from) {
        p.items_mut().log(ItemEvent {
            at: now,
            kind: ItemEventKind::Sent,
            item: Some(taken.id),
            vnum: taken.vnum,
            amount: taken.amount,
            source: source.clone(),
            detail: Some(format!(r#"{{"to":{},"ref":{reference}}}"#, taker.get()).into()),
        });
    }
    let detail = format!(
        r#"{{"from":{},"ref":{reference},"rarity":{},"upgrade":{}}}"#,
        giver.get(),
        taken.rarity.get(),
        taken.upgrade
    );
    let (id, vnum, amount) = (taken.id, taken.vnum, taken.amount);
    let Some(receiver) = ctx.player_mut(to) else {
        return Err(CommandError::NotFound("player"));
    };
    if receiver
        .items_mut()
        .insert(ItemPlace::Pocket(pocket, target), taken)
        .is_err()
    {
        // Checked free above: nothing in between could take the slot.
        return Err(CommandError::Refused("the taker's slot is taken"));
    }
    receiver.items_mut().log(ItemEvent {
        at: now,
        kind: ItemEventKind::Received,
        item: Some(id),
        vnum,
        amount,
        source,
        detail: Some(detail.into()),
    });
    // Both answers held until the joint save is stored (D141, D156); the slots' `ivn` follow them.
    hold_line(ctx, from, &format!("Given: item {} x{amount}.", vnum.get()));
    hold_line(ctx, to, &format!("Received: item {} x{amount}.", vnum.get()));
    ctx.emit(Event::PocketSlotChanged {
        player: from,
        pocket,
        slot,
    });
    ctx.emit(Event::PocketSlotChanged {
        player: to,
        pocket,
        slot: target,
    });
    ctx.save_joint(from, to);
    let to_name = ctx.player(to).map(|p| p.name.to_string()).unwrap_or_default();
    Ok(json!({
        "item": id.get(), "ref": reference, "to_slot": target, "vnum": vnum.get(), "amount": amount,
        "to": to_name,
    })
    .to_string())
}

fn realm_probe(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let args = call.args();
    let usage = || CommandError::Usage(PROBE_USAGE);
    let player =
        find_player(ctx, args.required("player").map_err(|_| usage())?).ok_or(CommandError::NotFound("player"))?;
    let key = args.required_number::<u64>("key").map_err(|_| usage())?;
    if ctx.durable(player).is_err() {
        return Err(CommandError::Refused("an earlier answer waits for its save; try again"));
    }
    let character = ctx
        .player(player)
        .map(game_api::Player::character)
        .ok_or(CommandError::NotFound("player"))?;
    ctx.realm(RealmRequest::Reserve {
        character,
        op: RealmOp::Probe {
            key,
            write: RealmWrite::None,
        },
    });
    Ok(json!({ "requested": key }).to_string())
}

/// The realm's answer to a probe: reserved, the player is saved with it and its answer held until stored; refused,
/// the player is told at once.
fn probe_answered(ctx: &mut Ctx<'_>, answer: &RealmAnswer) {
    let Some(player) = answer.character().and_then(|c| ctx.world().player_by_character(c)) else {
        return;
    };
    match answer {
        RealmAnswer::Reserved { op_id, op, .. } => {
            hold_line(ctx, player, &format!("Realm probe {} stored.", op_id.0));
            ctx.save_with(player, *op_id, op.write());
        }
        RealmAnswer::Refused { why, .. } => {
            let text = match why {
                Refusal::Busy => "Realm probe refused: the realm is busy.",
                Refusal::Taken => "Realm probe refused: its key is taken.",
                Refusal::Failed => "Realm probe refused: the realm failed.",
                Refusal::Absent => "Realm probe refused: the character is not in the world there.",
                Refusal::Changed | Refusal::Limit | Refusal::Forbidden => "Realm probe refused.",
            };
            if let Some(character) = ctx.player(player).map(game_api::Player::character) {
                ctx.send_now(
                    player,
                    &Speech {
                        speaker: EntityRef::player(character).into(),
                        color: ChatColor::RED,
                        message: ChatText::new(text),
                    },
                );
            }
        }
        RealmAnswer::Deliver { .. }
        | RealmAnswer::Chat(_)
        | RealmAnswer::Friends(_)
        | RealmAnswer::Mail(_)
        | RealmAnswer::Families(_)
        | RealmAnswer::Bazaar(_) => {}
    }
}

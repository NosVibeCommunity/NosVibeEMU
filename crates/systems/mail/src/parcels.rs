//! Parcels (`docs/spec/mail/parcels.md`): `pcl` reserved by the realm, the item stored whole with the receiver's save
//! and the parcel's row in one transaction, `parcel` back.

use crate::{Reads, messages};
use game_api::items::{ItemEvent, ItemEventKind, ItemInstance, ItemPlace, item_of_text, item_text};
use game_api::realm::{
    GIFT_NORMAL, MailNotice, MailRequest, ParcelAction, ParcelLine, ParcelOp, ParcelRow, RealmAnswer, RealmOp,
    RealmOpId, RealmRequest, RealmWrite, Refusal,
};
use game_api::{Ctx, Event, PacketError, PlayerKey};
use ids::{CharacterId, ItemVnum, Pocket};
use packets::chat::ChatColor;
use packets::mail::{ParcelList, ParcelOutcome, ParcelResult, stamp};

/// `pcl <2|5> <parcel>`: claim or delete a parcel by its number in this session. Refused at once while an earlier
/// answer of the player waits for its save (D141); else the realm reserves it ([`reserved`]). Other kinds are dropped.
///
/// Source: reference servers, the get-gift packet (`2` open, `5` remove).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `pcl`; [`PacketError::NotNow`] without a player.
pub fn parcel(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: packets::mail::ParcelAction = game_api::decode(line)?;
    let character = ctx
        .player(player)
        .map(game_api::Player::character)
        .ok_or(PacketError::NotNow)?;
    let request = match packet.kind {
        2 => MailRequest::Claim {
            character,
            fake: packet.parcel,
        },
        5 => MailRequest::Delete {
            character,
            fake: packet.parcel,
        },
        _ => return Ok(()),
    };
    if ctx.durable(player).is_err() {
        messages::chat(ctx, player, ChatColor::YELLOW, messages::BUSY);
        return Ok(());
    }
    ctx.realm(RealmRequest::Mail(request));
    Ok(())
}

/// The pocket of an item (its definition's), if the content has it.
fn pocket_of(ctx: &Ctx<'_>, vnum: ItemVnum) -> Option<Pocket> {
    ctx.view::<Reads>()
        .item_attributes(vnum)
        .map(|attributes| attributes.pocket)
}

/// Parcels for a player: `parcel 1` each; at the entry, with the green count line when it has any; as they arrive,
/// with the green "You got a parcel.".
///
/// Source: reference servers, the mail show event (every parcel, then "You have {0} mail(s) in your inbox.") and the
/// mail received message (`parcel 1` and the line, on any channel).
pub fn listed(ctx: &mut Ctx<'_>, to: CharacterId, parcels: &[ParcelLine], login: bool) {
    let Some(player) = ctx.world().player_by_character(to) else {
        return;
    };
    for parcel in parcels {
        let vnum = ItemVnum::new(parcel.vnum);
        let pocket = pocket_of(ctx, vnum).map_or(0, Pocket::code);
        ctx.send(
            player,
            &ParcelList {
                kind: 1,
                unknown_1: 1,
                parcel: parcel.fake,
                gift_type: parcel.gift_type,
                unknown_2: 0,
                created: stamp(parcel.created_at),
                sender: &parcel.sender_name,
                vnum: parcel.vnum,
                amount: parcel.amount,
                pocket,
            },
        );
    }
    if login {
        if !parcels.is_empty() {
            let line = messages::parcels_waiting(parcels.len());
            messages::chat(ctx, player, ChatColor::GREEN, &line);
        }
    } else if !parcels.is_empty() {
        messages::chat(ctx, player, ChatColor::GREEN, messages::NEW_PARCEL);
    }
}

/// The realm reserved (or refused) a parcel operation for a player of the shard. Reserved: the player's side is
/// applied, its answer held, and its save asked with the parcel's row ([`Ctx::save_with`]); an operation the shard
/// gives up (busy, no room, an item that does not read) is told at once and asks no save, so the engine releases the
/// reservation (`Abandoned`). Refused: a claim already reserved, or the realm busy, is the busy line.
pub fn reserved(ctx: &mut Ctx<'_>, answer: &RealmAnswer) {
    let Some(player) = answer.character().and_then(|c| ctx.world().player_by_character(c)) else {
        return;
    };
    match answer {
        RealmAnswer::Reserved {
            op_id,
            op: RealmOp::MailParcel(op),
            ..
        } => {
            if ctx.durable(player).is_err() {
                messages::chat(ctx, player, ChatColor::YELLOW, messages::BUSY);
                return;
            }
            match op.action {
                ParcelAction::Create => create(ctx, player, *op_id, op),
                ParcelAction::Claim => claim(ctx, player, *op_id, op),
                ParcelAction::Delete => delete(ctx, player, *op_id, op),
            }
        }
        RealmAnswer::Refused { why, .. } => match why {
            // The bazaar's refusals (`Changed`, `Limit`, `Forbidden`) are never a parcel's: busy all the same.
            Refusal::Taken
            | Refusal::Busy
            | Refusal::Failed
            | Refusal::Changed
            | Refusal::Limit
            | Refusal::Forbidden => {
                messages::chat(ctx, player, ChatColor::YELLOW, messages::BUSY);
            }
            Refusal::Absent => {}
        },
        _ => {}
    }
}

/// The source of a parcel's item events.
fn source(op: &ParcelOp) -> Box<str> {
    format!("mail parcel {}", op.id).into()
}

/// The receiver takes the item: whole, with its number and lines, into the first free slot of its pocket (never onto
/// a stack: the item keeps its number), `received` from `"mail"`; `parcel 2` held until the save with the parcel
/// marked claimed is stored. No room: `parcel 5`, nothing changes (never sent back to mail).
///
/// Source: reference servers, the mail open event (room for the item, else `parcel 5`; `parcel 2`); D156 (one
/// transaction), D165.
fn claim(ctx: &mut Ctx<'_>, player: PlayerKey, op_id: RealmOpId, op: &ParcelOp) {
    let refuse = |ctx: &mut Ctx<'_>| {
        ctx.send_now(
            player,
            &ParcelResult {
                outcome: ParcelOutcome::NoSpace,
                unknown: 1,
                parcel: op.fake,
            },
        );
    };
    let Some(item) = item_of_text(&op.item) else {
        refuse(ctx);
        return;
    };
    let Some(pocket) = pocket_of(ctx, item.vnum) else {
        refuse(ctx);
        return;
    };
    let Some(slot) = ctx.player(player).and_then(|p| p.items().first_free(pocket)) else {
        refuse(ctx);
        return;
    };
    let (id, vnum, amount, rarity, upgrade) = (item.id, item.vnum, item.amount, item.rarity.get(), item.upgrade);
    let now = ctx.now();
    let at = ctx.wall_now().0;
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    if p.items_mut().insert(ItemPlace::Pocket(pocket, slot), item).is_err() {
        refuse(ctx);
        return;
    }
    p.items_mut().log(ItemEvent {
        at: now,
        kind: ItemEventKind::Received,
        item: Some(id),
        vnum,
        amount,
        source: source(op),
        detail: Some(
            format!(
                r#"{{"from":"mail","ref":{},"rarity":{rarity},"upgrade":{upgrade}}}"#,
                op.id
            )
            .into(),
        ),
    });
    ctx.hold(player).send(&ParcelResult {
        outcome: ParcelOutcome::Claimed,
        unknown: 1,
        parcel: op.fake,
    });
    ctx.emit(Event::PocketSlotChanged { player, pocket, slot });
    ctx.save_with(
        player,
        op_id,
        RealmWrite::MailParcelClaim {
            parcel: op.id,
            receiver: op.receiver,
            item: id.get(),
            at,
        },
    );
}

/// The receiver deletes the parcel: its item arrives (`received`) and is destroyed at once (`destroyed`), so every
/// trail stays whole; `parcel 7` held until the save with the parcel marked deleted is stored.
///
/// Source: reference servers, the mail remove event (`parcel 7`); D165 (the deletion audited).
fn delete(ctx: &mut Ctx<'_>, player: PlayerKey, op_id: RealmOpId, op: &ParcelOp) {
    let Some(item) = item_of_text(&op.item) else {
        return;
    };
    let now = ctx.now();
    let at = ctx.wall_now().0;
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    let (rarity, upgrade) = (item.rarity.get(), item.upgrade);
    p.items_mut().log(ItemEvent {
        at: now,
        kind: ItemEventKind::Received,
        item: Some(item.id),
        vnum: item.vnum,
        amount: item.amount,
        source: source(op),
        detail: Some(
            format!(
                r#"{{"from":"mail","ref":{},"rarity":{rarity},"upgrade":{upgrade}}}"#,
                op.id
            )
            .into(),
        ),
    });
    p.items_mut().log(ItemEvent {
        at: now,
        kind: ItemEventKind::Destroyed,
        item: Some(item.id),
        vnum: item.vnum,
        amount: item.amount,
        source: source(op),
        detail: Some(r#"{"reason":"parcel deleted"}"#.into()),
    });
    ctx.hold(player).send(&ParcelResult {
        outcome: ParcelOutcome::Deleted,
        unknown: 1,
        parcel: op.fake,
    });
    ctx.save_with(
        player,
        op_id,
        RealmWrite::MailParcelDelete {
            parcel: op.id,
            receiver: op.receiver,
            item: item.id.get(),
            at,
        },
    );
}

/// A game master's parcel: a new item (its number and the parcel's from the shard's block, unique across shards) is
/// `created` and `sent` to `"mail"` in the game master's trail, and written in escrow with the game master's save
/// (`MailParcelCreate`); the receiver sees it once stored (the realm reads its parcels again, on any channel).
///
/// Source: reference servers, the administrator's mail command (the item made, the sender's name the game master's,
/// a normal gift); D165 (atomic, with the audit's lineage).
fn create(ctx: &mut Ctx<'_>, player: PlayerKey, op_id: RealmOpId, op: &ParcelOp) {
    let vnum = ItemVnum::new(op.vnum);
    let upgrade = ctx.view::<Reads>().item(vnum).map_or(0, |stats| stats.upgrade);
    let (Ok(parcel), Ok(id)) = (ctx.new_item_id(vnum), ctx.new_item_id(vnum)) else {
        messages::notice(ctx, character_of(ctx, player), &MailNotice::Failed);
        return;
    };
    let mut item = ItemInstance::new(id, vnum, op.amount.max(1));
    item.upgrade = upgrade;
    let now = ctx.now();
    let at = ctx.wall_now().0;
    let source: Box<str> = format!("command mail.parcel {}", parcel.get()).into();
    let row = ParcelRow {
        id: parcel.get(),
        receiver: op.receiver,
        sender_name: op.sender_name.clone(),
        gift_type: GIFT_NORMAL,
        created_at: at,
        item: item_text(&item).into_boxed_str(),
    };
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    p.items_mut().log(ItemEvent {
        at: now,
        kind: ItemEventKind::Created,
        item: Some(id),
        vnum,
        amount: item.amount,
        source: source.clone(),
        detail: Some(format!(r#"{{"rarity":0,"upgrade":{upgrade}}}"#).into()),
    });
    p.items_mut().log(ItemEvent {
        at: now,
        kind: ItemEventKind::Sent,
        item: Some(id),
        vnum,
        amount: item.amount,
        source,
        detail: Some(format!(r#"{{"to":"mail","ref":{}}}"#, parcel.get()).into()),
    });
    let text = format!("Parcel has been sent to {}.", op.receiver_name);
    let Some(character) = ctx.player(player).map(game_api::Player::character) else {
        return;
    };
    ctx.hold(player).send(&packets::chat::Speech {
        speaker: packets::entity::EntityRef::player(character).into(),
        color: ChatColor::YELLOW,
        message: packets::chat::ChatText::new(&text),
    });
    ctx.save_with(player, op_id, RealmWrite::MailParcelCreate(Box::new(row)));
}

/// The character of a player (for a notice).
fn character_of(ctx: &Ctx<'_>, player: PlayerKey) -> CharacterId {
    ctx.player(player)
        .map_or(CharacterId::new(0), game_api::Player::character)
}

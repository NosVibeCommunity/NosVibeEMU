//! The shard's side of the families' durable operations (D156, D163, D164; `docs/spec/families/families.md` §3,
//! `warehouse.md` §3): the realm reserved one; the acting player's side is applied here (the fee or the price taken,
//! the item given or taken), its answer held (`Ctx::hold`) and the player saved with the operation's rows in one write
//! (`Ctx::save_with`). When its side cannot be applied (the player busy, the gold or the item gone, no room), nothing
//! changes and no save carries it: the engine tells the realm it is abandoned, which releases it.

use crate::Reads;
use crate::messages::{self, info};
use crate::stash::{self, STASH_WINDOW, entry};
use game_api::items::{ItemEvent, ItemEventKind, ItemPlace};
use game_api::realm::families::{FamilyOp, StashAction, StashPlan};
use game_api::realm::{RealmOpId, RealmWrite};
use game_api::stash::item_text;
use game_api::{Ctx, Event, PlayerKey};
use ids::{CharacterId, Pocket};
use packets::families::stash::StashSlotChanged;
use packets::rewards::Gold;

/// Applies the reserved `op` of `character` (on this shard) and saves it with its rows; nothing when it cannot.
pub fn apply(ctx: &mut Ctx<'_>, character: CharacterId, op_id: RealmOpId, op: &FamilyOp) {
    let Some(player) = ctx.world().player_by_character(character) else {
        return;
    };
    if ctx.busy(player) {
        info(ctx, player, messages::BUSY);
        return;
    }
    let applied = match op {
        FamilyOp::Create { family, fee } => pay(ctx, player, *fee, "family create", family.id.get()),
        FamilyOp::Buy {
            family, vnum, price, ..
        } => {
            let source = format!("family upgrade {vnum}");
            pay(ctx, player, *price, &source, family.get())
        }
        FamilyOp::Stash { plan, .. } => stash_side(ctx, player, plan),
    };
    if applied {
        let write = RealmWrite::Family(Box::new(op.write()));
        ctx.save_with(player, op_id, write);
    }
}

/// Takes `amount` gold for `source` (the fee, an upgrade) and holds the new `gold`; `false` when the player no longer
/// has it.
fn pay(ctx: &mut Ctx<'_>, player: PlayerKey, amount: u64, source: &str, family: u64) -> bool {
    let Ok(delta) = i64::try_from(amount) else {
        return false;
    };
    let detail = format!("{{\"family\":{family}}}");
    match ctx.change_gold(player, -delta, source, Some(&detail)) {
        Ok(gold) => {
            ctx.hold(player).send(&Gold { gold, bank: 0 });
            true
        }
        Err(_) => {
            info(ctx, player, messages::NO_GOLD);
            false
        }
    }
}

/// Logs an item event of `player`.
fn log(ctx: &mut Ctx<'_>, player: PlayerKey, event: ItemEvent) {
    if let Some(p) = ctx.player_mut(player) {
        p.items_mut().log(event);
    }
}

/// The player's side of a warehouse action, its slots held (`f_stash`). Refused (the reservation abandoned, nothing
/// changed) when the player closed the warehouse window meanwhile: what changes in its inventory is shown only with
/// the window's slots, behind the held answer (D141, R1-6).
fn stash_side(ctx: &mut Ctx<'_>, player: PlayerKey, plan: &StashPlan) -> bool {
    let window_open = ctx
        .player(player)
        .and_then(game_api::Player::window)
        .is_some_and(|w| w.window == game_api::WindowKind::Npc { code: STASH_WINDOW });
    if !window_open {
        info(ctx, player, messages::STASH_CLOSED);
        return false;
    }
    let done = match &plan.action {
        StashAction::Deposit {
            item,
            pocket,
            from,
            source,
            ..
        } => deposit_side(ctx, player, plan, item, (*pocket, *from), *source),
        StashAction::Withdraw { .. } => withdraw_side(ctx, player, plan),
        StashAction::Move { .. } => true,
    };
    if !done {
        return false;
    }
    // The window's slots are held now, before the events of the change run: the slot's `ivn` waits behind them.
    let view = ctx.view::<Reads>();
    let mut hold = ctx.hold(player);
    for slot in &plan.after {
        hold.send(&StashSlotChanged {
            entry: entry(view, slot),
        });
    }
    true
}

/// A deposit: the item (or the part split off it) leaves the inventory as the realm planned it, `sent` to the family
/// with the transfer's reference when it lands in a slot of its own, `destroyed` (merged into the stack there) when it
/// joins a stack. Refused when the inventory's item is no longer the one asked for (its number, its amount, any of its
/// values: what the warehouse would hold must be what left).
fn deposit_side(
    ctx: &mut Ctx<'_>,
    player: PlayerKey,
    plan: &StashPlan,
    item: &game_api::realm::families::StashItem,
    (pocket, from): (u8, u8),
    source: ids::ItemInstanceId,
) -> bool {
    let Some(pocket) = Pocket::from_code(pocket) else {
        return false;
    };
    let place = ItemPlace::Pocket(pocket, from);
    let Some(held) = ctx.player(player).and_then(|p| p.items().get(place)).cloned() else {
        return false;
    };
    let whole = item.id == source;
    let mut leaving = held.clone();
    leaving.id = item.id;
    leaving.amount = item.amount;
    let same = held.id == source
        && if whole {
            held.amount == item.amount
        } else {
            held.amount > item.amount
        }
        && item_text(&leaving) == item.data;
    if !same {
        info(
            ctx,
            player,
            messages::refusal(&game_api::realm::families::FamilyRefusal::StashSlot),
        );
        return false;
    }
    let now = ctx.now();
    let vnum = held.vnum;
    let Some(p) = ctx.player_mut(player) else {
        return false;
    };
    let items = p.items_mut();
    if whole {
        items.remove(place);
    } else {
        let Some(stack) = items.get_mut(place) else {
            return false;
        };
        stack.amount -= item.amount;
        let after = stack.amount;
        items.log(ItemEvent {
            at: now,
            kind: ItemEventKind::Changed,
            item: Some(source),
            vnum,
            amount: after,
            source: "family warehouse deposit".into(),
            detail: Some(format!("{{\"amount\":[{},{after}]}}", held.amount).into()),
        });
        items.log(ItemEvent {
            at: now,
            kind: ItemEventKind::Created,
            item: Some(item.id),
            vnum,
            amount: item.amount,
            source: "family warehouse deposit".into(),
            detail: Some(format!("{{\"split_from\":{}}}", source.get()).into()),
        });
    }
    let landed = plan
        .after
        .first()
        .and_then(|slot| slot.item.as_ref())
        .map(|there| there.id);
    let event = if landed == Some(item.id) {
        ItemEvent {
            at: now,
            kind: ItemEventKind::Sent,
            item: Some(item.id),
            vnum,
            amount: item.amount,
            source: "family warehouse deposit".into(),
            detail: Some(format!("{{\"to\":\"family\",\"ref\":{}}}", plan.reference).into()),
        }
    } else {
        ItemEvent {
            at: now,
            kind: ItemEventKind::Destroyed,
            item: Some(item.id),
            vnum,
            amount: item.amount,
            source: "family warehouse deposit".into(),
            detail: Some(
                format!(
                    "{{\"merged_into\":{},\"to\":\"family\"}}",
                    landed.map_or(0, ids::ItemInstanceId::get)
                )
                .into(),
            ),
        }
    };
    log(ctx, player, event);
    ctx.emit(Event::PocketSlotChanged {
        player,
        pocket,
        slot: from,
    });
    true
}

/// A withdrawal: the item taken lands in a free slot of its pocket (never onto a stack: its number and its transfer
/// stay its own), `received` with its reference when the whole stack came with one, else `created` (a part split off,
/// or a stack made in the warehouse). Refused without room (nothing reaches the mail), and for more than one slot of
/// the inventory holds (`stack`: the warehouse stacks to 9,999; R1-5).
fn withdraw_side(ctx: &mut Ctx<'_>, player: PlayerKey, plan: &StashPlan) -> bool {
    let Some(taken) = &plan.taken else {
        return false;
    };
    let Some(instance) = stash::instance(taken) else {
        return false;
    };
    let view = ctx.view::<Reads>();
    let Some((pocket, stack)) = view.item_attributes(instance.vnum).map(|a| (a.pocket, a.stack.max(1))) else {
        return false;
    };
    if instance.amount > stack {
        info(ctx, player, &messages::too_many(stack));
        return false;
    }
    let Some(slot) = ctx.player(player).and_then(|p| p.items().first_free(pocket)) else {
        info(ctx, player, messages::INVENTORY_FULL);
        return false;
    };
    let whole = plan.after.first().is_some_and(|after| after.item.is_none());
    let from = plan
        .before
        .first()
        .and_then(|before| before.item.as_ref())
        .map_or(0, |there| there.id.get());
    let (kind, detail) = if whole && taken.reference != 0 {
        (
            ItemEventKind::Received,
            format!(
                "{{\"from\":\"family\",\"ref\":{},\"rarity\":{},\"upgrade\":{}}}",
                taken.reference,
                instance.rarity.get(),
                instance.upgrade
            ),
        )
    } else if whole {
        (
            ItemEventKind::Created,
            format!(
                "{{\"from\":\"family\",\"rarity\":{},\"upgrade\":{}}}",
                instance.rarity.get(),
                instance.upgrade
            ),
        )
    } else {
        (
            ItemEventKind::Created,
            format!("{{\"from\":\"family\",\"split_from\":{from}}}"),
        )
    };
    let now = ctx.now();
    let (id, vnum, amount) = (instance.id, instance.vnum, instance.amount);
    let Some(p) = ctx.player_mut(player) else {
        return false;
    };
    let place = ItemPlace::Pocket(pocket, slot);
    if p.items_mut().insert(place, instance).is_err() {
        return false;
    }
    log(
        ctx,
        player,
        ItemEvent {
            at: now,
            kind,
            item: Some(id),
            vnum,
            amount,
            source: "family warehouse withdraw".into(),
            detail: Some(detail.into()),
        },
    );
    ctx.emit(Event::PocketSlotChanged { player, pocket, slot });
    true
}

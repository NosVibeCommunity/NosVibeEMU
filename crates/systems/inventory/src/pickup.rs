//! Picking up an item from the ground (`get`, `docs/spec/items/inventory.md` §6): within reach, its owner only for a
//! while, into the first free slot of its pocket (or onto a stack); gold to the character.
//!
//! The items on the ground are laid by the rewards system (`docs/spec/rewards/drops.md`); a pickup is ordinary
//! progress: the item is made here, from nothing, with an item event `created` whose source names the monster.

use crate::{Reads, listing};
use content::{CellPos, Lang};
use game_api::items::{Added, ItemEvent, ItemEventKind, ItemInstance};
use game_api::{Audience, Ctx, EntityKind, GroundItem, PacketError, Player, PlayerKey};
use ids::{CharacterId, ItemKind, ItemVnum, Pocket, TextKey, TextTable};
use packets::chat::{ChatColor, ChatText, Speech};
use packets::entity::{EntityKind as PacketKind, EntityRef};
use packets::rewards::{Gold, Icon, PickUp, PickedUp};
use std::fmt::Write as _;

/// How far (octile distance, truncated) a player may stand from an item it picks up.
///
/// Source: reference server, the pickup handler (a player picks up within 5 cells).
pub const REACH: u32 = 5;

/// The most gold a character carries.
///
/// Source: reference server, its game limits (`MaxGold`, 1,000,000,000).
pub const MAX_GOLD: u64 = 1_000_000_000;

/// `INFORMATION_CHATMESSAGE_NOT_YOUR_ITEM` (reference server, English): another's item before its time is over.
pub const NOT_YOURS: &str = "This item is not yours!";

/// `INFORMATION_MESSAGE_MAX_GOLD` (reference server, English).
pub const MAX_GOLD_REACHED: &str = "Maximum amount of gold reached!";

/// `get <picker type> <picker id> <id>`: a player picks up an item of its instance's ground. Refused without a word
/// for a picker other than the player itself (its pets are Phase 7's), an item not on its instance or out of reach,
/// and while the player is dead. Then, in the reference server's order: gold (owner check, the gold limit) or an item
/// (room in its pocket, then the owner check); taken off the ground, `get` to the instance, and the item or gold given.
///
/// Source: reference server, the pickup handler (its checks and their order, its messages).
pub fn pick_up(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: PickUp = game_api::decode(line)?;
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    if packet.picker.kind() != PacketKind::Player || packet.picker.as_player() != Some(p.character()) {
        return Err(PacketError::NotNow);
    }
    if p.fight.is_dead() {
        return Err(PacketError::NotNow);
    }
    let at = p.location().ok_or(PacketError::NotNow)?;
    let character = p.character();
    let Some(game_api::Entity::Ground(key)) =
        ctx.world()
            .entity_by_client_id(at.instance, EntityKind::Ground, game_api::ClientId::new(packet.id))
    else {
        return Err(PacketError::NotNow);
    };
    let item = *ctx.world().ground_item(key).ok_or(PacketError::NotNow)?;
    if octile(at.cell, item.cell()) > REACH {
        return Err(PacketError::NotNow);
    }
    let view = ctx.view::<Reads>();
    let progression = view.progression();
    // An item past its lifetime is gone, whether or not the rewards tick has taken it off yet.
    if item.dropped_at.plus_millis(u64::from(progression.ground().lifetime_ms)) <= ctx.now() {
        return Err(PacketError::NotNow);
    }
    let mine = item.owner.is_none_or(|owner| owner == character)
        || item.dropped_at.plus_millis(u64::from(progression.ground().owner_ms)) <= ctx.now();
    if item.vnum == ItemVnum::new(progression.gold().item) {
        return pick_gold(ctx, player, key, &item, mine);
    }
    let (stats, attributes) = view
        .item(item.vnum)
        .zip(view.item_attributes(item.vnum))
        .ok_or(PacketError::NotNow)?;
    let stack = if stats.kind.is_wearable() {
        1
    } else {
        attributes.stack.max(1)
    };
    let (pocket, name) = (attributes.pocket, attributes.name);
    // A wearable is one item, whatever amount its drop names (`docs/spec/items/inventory.md` §9 question 5).
    let amount = u16::try_from(item.amount).unwrap_or(u16::MAX).min(stack);
    if !room(ctx, player, item.vnum, stats.kind, pocket, amount, stack) {
        crate::messages::say(ctx, player, crate::messages::NO_ROOM);
        crate::messages::middle(ctx, player, crate::messages::NO_ROOM);
        return Ok(());
    }
    if !mine {
        crate::messages::say(ctx, player, NOT_YOURS);
        return Ok(());
    }
    let Ok(id) = ctx.new_item_id(item.vnum) else {
        crate::messages::say(ctx, player, crate::messages::NO_ROOM);
        return Ok(());
    };
    let mut made = ItemInstance::new(id, item.vnum, amount);
    made.upgrade = stats.upgrade;
    let now = ctx.now();
    let source = source(item.dropped_by.map(ids::MonsterVnum::get));
    let p = ctx.player_mut(player).ok_or(PacketError::NotNow)?;
    let Ok(added) = p.items_mut().add(made, pocket, stack) else {
        crate::messages::say(ctx, player, crate::messages::NO_ROOM);
        return Ok(());
    };
    let (place, instance, stacked) = match added {
        Added::Stacked { place, item } => (place, item, true),
        Added::New { place } => (place, id, false),
    };
    let held = p.items().get(place).map_or(amount, |item| item.amount);
    let (kind, logged, detail) = if stacked {
        (
            ItemEventKind::Changed,
            amount,
            format!("{{\"added\":{amount},\"amount\":{held}}}"),
        )
    } else {
        (
            ItemEventKind::Created,
            held,
            format!("{{\"rarity\":0,\"upgrade\":{}}}", stats.upgrade),
        )
    };
    p.items_mut().log(ItemEvent {
        at: now,
        kind,
        item: Some(instance),
        vnum: item.vnum,
        amount: logged,
        source,
        detail: Some(detail.into()),
    });
    taken(ctx, key, character, item.client_id().get());
    ctx.send(
        player,
        &Icon {
            entity: EntityRef::player(character),
            kind: Icon::ITEM,
            vnum: item.vnum.get(),
        },
    );
    listing::send_slot(ctx, player, place);
    let name = ctx
        .view::<Reads>()
        .text(Lang::Uk, TextKey::new(TextTable::Item, name))
        .unwrap_or("");
    let mut line = String::new();
    let _ = write!(line, "Acquired: {name} x{amount}");
    acquired(ctx, player, character, &line);
    Ok(())
}

/// Gold from the ground: refused to another before its time is over, or when it would pass [`MAX_GOLD`]; else taken
/// off the ground, `get` to the instance, the gold added, a chat line and `gold`.
///
/// Source: reference server, the pickup handler's gold (its checks, `get`, the "acquired" line in green, `gold`).
fn pick_gold(
    ctx: &mut Ctx<'_>,
    player: PlayerKey,
    key: game_api::GroundKey,
    item: &GroundItem,
    mine: bool,
) -> Result<(), PacketError> {
    if !mine {
        crate::messages::say(ctx, player, NOT_YOURS);
        return Ok(());
    }
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    let (character, gold) = (p.character(), p.progress().earned.gold);
    let amount = u64::from(item.amount);
    if gold + amount > MAX_GOLD {
        crate::messages::middle(ctx, player, MAX_GOLD_REACHED);
        return Ok(());
    }
    taken(ctx, key, character, item.client_id().get());
    let p = ctx.player_mut(player).ok_or(PacketError::NotNow)?;
    let earned = &mut p.progress_mut().earned;
    earned.gold += amount;
    let gold = earned.gold;
    let mut line = String::new();
    let _ = write!(line, "Acquired: Gold x{amount}");
    acquired(ctx, player, character, &line);
    ctx.send(player, &Gold { gold, bank: 0 });
    Ok(())
}

/// Takes the item off the ground and tells the instance (`get 1 <character> <id> 0`).
fn taken(ctx: &mut Ctx<'_>, key: game_api::GroundKey, character: CharacterId, id: u32) {
    ctx.remove_ground_item(key);
    ctx.broadcast(
        Audience::Instance(key.instance()),
        &PickedUp {
            picker: EntityRef::player(character),
            id,
            unknown_3: 0,
        },
    );
}

/// The "acquired" chat line, in green (`INVENTORY_CHATMESSAGE_X_ITEM_ACQUIRED`, reference server, English:
/// `Acquired: {name} x{amount}`).
fn acquired(ctx: &mut Ctx<'_>, player: PlayerKey, character: CharacterId, line: &str) {
    ctx.send(
        player,
        &Speech {
            speaker: EntityRef::player(character),
            color: ChatColor::GREEN,
            message: ChatText::new(line),
        },
    );
}

/// Whether `amount` of `vnum` fits the player's `pocket`: a free slot, or (not for wearables) a stack of it with room.
fn room(
    ctx: &Ctx<'_>,
    player: PlayerKey,
    vnum: ItemVnum,
    kind: ItemKind,
    pocket: Pocket,
    amount: u16,
    stack: u16,
) -> bool {
    ctx.player(player).is_some_and(|p: &Player| {
        let items = p.items();
        items.first_free(pocket).is_some()
            || (!kind.is_wearable()
                && items.pocket(pocket).any(|(_, held)| {
                    held.vnum == vnum && u32::from(held.amount) + u32::from(amount) <= u32::from(stack)
                }))
    })
}

/// The item event's source of a pickup: `drop <monster vnum>`, or `ground` for an item no monster dropped.
fn source(monster: Option<u32>) -> Box<str> {
    monster.map_or_else(|| "ground".into(), |vnum| format!("drop {vnum}").into())
}

/// The octile distance of two cells, truncated (`min × √2 + max − min`).
///
/// Source: reference server, position distance.
fn octile(a: CellPos, b: CellPos) -> u32 {
    let (dx, dy) = (u64::from(a.x.abs_diff(b.x)), u64::from(a.y.abs_diff(b.y)));
    let (low, high) = if dx < dy { (dx, dy) } else { (dy, dx) };
    u32::try_from(low * 1_414_213_562 / 1_000_000_000 + high - low).unwrap_or(u32::MAX)
}

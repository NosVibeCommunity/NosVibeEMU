//! Picking up an item from the ground (`get`, `docs/spec/items/inventory.md` §6): within reach, its owner only for a
//! while, into the first free slot of its pocket (or onto a stack); a drop above its stack limit tops up the equal
//! stacks, then fills free slots, and what does not fit stays on the ground; gold to the character.
//!
//! The items on the ground are laid by the rewards system (`docs/spec/rewards/drops.md`); a pickup is ordinary
//! progress: the item is made here, from nothing, with an item event `created` whose source names the monster.

use crate::{Reads, listing};
use content::{CellPos, Lang, POCKET_SLOTS};
use game_api::items::{Added, ItemEvent, ItemEventKind, ItemInstance, ItemPlace};
use game_api::{Audience, Ctx, EntityKind, GoldRefused, GroundItem, PacketError, Player, PlayerKey};
use ids::{CharacterId, ItemInstanceId, ItemKind, ItemVnum, Pocket, TextKey, TextTable};
use packets::chat::{ChatColor, ChatText, Speech};
use packets::entity::{EntityKind as PacketKind, EntityRef};
use packets::rewards::{Gold, Icon, PickUp, PickedUp};
use std::fmt::Write as _;

/// How far (octile distance, truncated) a player may stand from an item it picks up.
///
/// Source: reference server, the pickup handler (a player picks up within 5 cells).
pub const REACH: u32 = 5;

/// `INFORMATION_CHATMESSAGE_NOT_YOUR_ITEM` (reference server, English): another's item before its time is over.
pub const NOT_YOURS: &str = "This item is not yours!";

/// `INFORMATION_MESSAGE_MAX_GOLD` (reference server, English).
pub const MAX_GOLD_REACHED: &str = "Maximum amount of gold reached!";

/// Whether `player` (`character`) may pick up `item` now: an item of no one or its own; another's once the owner's time
/// is over, `[ground] owner_ms` (D161, `docs/spec/social/groups.md` §7): when the owner is in a group, its time is
/// `[group] drop_owner_lock_ms`, and while its group shares with everyone any member of it may pick up at once.
///
/// Source: reference server, the pickup handler (outside a group the owner's time; in a group sharing by order the
/// owner alone for 30 s, sharing with everyone any member of the owner's group, anyone after 30 s).
fn may_pick_up(ctx: &Ctx<'_>, player: PlayerKey, character: CharacterId, item: &GroundItem) -> bool {
    let Some(owner) = item.owner.filter(|&owner| owner != character) else {
        return true;
    };
    let view = ctx.view::<Reads>();
    let groups = &ctx.world().social().groups;
    let group = ctx
        .world()
        .player_by_character(owner)
        .and_then(|key| groups.of(key))
        .and_then(|id| Some((id, groups.get(id)?)));
    let lock = match group {
        Some((id, group)) => {
            if group.sharing == game_api::social::Sharing::Everyone && groups.of(player) == Some(id) {
                return true;
            }
            view.social_rules().group().drop_owner_lock_ms
        }
        None => view.progression().ground().owner_ms,
    };
    item.dropped_at.plus_millis(u64::from(lock)) <= ctx.now()
}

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
    let mine = may_pick_up(ctx, player, character, &item);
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
    let total = if stats.kind.is_wearable() { 1 } else { item.amount };
    let first = u16::try_from(total).unwrap_or(u16::MAX).min(stack);
    // A drop above its stack limit is taken in parts: any room at all will do (a free slot, or an equal stack not
    // full). Within the limit, the whole amount must fit, as the reference server checks.
    let parted = total > u32::from(stack);
    let fits = if parted {
        open_stack(ctx, player, item.vnum, stats.upgrade, pocket, stack).is_some()
            || ctx
                .player(player)
                .is_some_and(|p| p.items().first_free(pocket).is_some())
    } else {
        room(ctx, player, item.vnum, stats.kind, pocket, first, stack)
    };
    if !fits {
        crate::messages::say(ctx, player, crate::messages::NO_ROOM);
        crate::messages::middle(ctx, player, crate::messages::NO_ROOM);
        return Ok(());
    }
    if !mine {
        crate::messages::say(ctx, player, NOT_YOURS);
        return Ok(());
    }
    // The new stack's `ivn` would be overwritten by a held answer's line of the same slot (council P7B U3).
    if crate::messages::busy(ctx, player) {
        return Ok(());
    }
    let source = source(item.dropped_by.map(ids::MonsterVnum::get));
    // Above the stack limit, the equal stacks with room are topped up first, in slot order; then parts of at most a
    // stack, each as the inventory takes it (each but the last fills a slot of its own), while there is room. Each
    // place is listed once: a stack topped up is full after, or the drop is all taken.
    let mut places = [None::<ItemPlace>; POCKET_SLOTS as usize + 1];
    let mut granted = 0u32;
    if parted {
        for slot in &mut places {
            let left = total - granted;
            let Some((place, space)) =
                open_stack(ctx, player, item.vnum, stats.upgrade, pocket, stack).filter(|_| left > 0)
            else {
                break;
            };
            let part = u16::try_from(left).unwrap_or(u16::MAX).min(space);
            if !top_up(ctx, player, place, part, &source) {
                break;
            }
            *slot = Some(place);
            granted += u32::from(part);
        }
    }
    for slot in places.iter_mut().filter(|slot| slot.is_none()) {
        let part = u16::try_from(total - granted).unwrap_or(u16::MAX).min(stack);
        if part == 0 || !room(ctx, player, item.vnum, stats.kind, pocket, part, stack) {
            break;
        }
        let Some(place) = grant(ctx, player, item.vnum, stats.upgrade, pocket, part, stack, &source) else {
            break;
        };
        *slot = Some(place);
        granted += u32::from(part);
    }
    if granted == 0 {
        crate::messages::say(ctx, player, crate::messages::NO_ROOM);
        return Ok(());
    }
    if granted < item.amount && !stats.kind.is_wearable() {
        // What did not fit stays on the ground.
        if let Some(left) = ctx.ground_item_mut(key) {
            left.amount = item.amount - granted;
        }
    } else {
        taken(ctx, key, character, item.client_id().get());
    }
    let amount = granted;
    ctx.send(
        player,
        &Icon {
            entity: EntityRef::player(character),
            kind: Icon::ITEM,
            vnum: item.vnum.get(),
        },
    );
    for place in places.into_iter().flatten() {
        listing::send_slot(ctx, player, place);
    }
    let name = ctx
        .view::<Reads>()
        .text(Lang::Uk, TextKey::new(TextTable::Item, name))
        .unwrap_or("");
    let mut line = String::new();
    let _ = write!(line, "Acquired: {name} x{amount}");
    acquired(ctx, player, character, &line);
    Ok(())
}

/// Makes `amount` of `vnum` in the player's `pocket` (onto a stack or into a free slot) and logs it; its place, or
/// `None` when it does not fit or no item number is left.
#[allow(clippy::too_many_arguments)]
fn grant(
    ctx: &mut Ctx<'_>,
    player: PlayerKey,
    vnum: ItemVnum,
    upgrade: u8,
    pocket: Pocket,
    amount: u16,
    stack: u16,
    source: &str,
) -> Option<ItemPlace> {
    let id = ctx.new_item_id(vnum).ok()?;
    let mut made = ItemInstance::new(id, vnum, amount);
    made.upgrade = upgrade;
    let now = ctx.now();
    let p = ctx.player_mut(player)?;
    let added = p.items_mut().add(made, pocket, stack).ok()?;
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
            format!("{{\"rarity\":0,\"upgrade\":{upgrade}}}"),
        )
    };
    p.items_mut().log(ItemEvent {
        at: now,
        kind,
        item: Some(instance),
        vnum,
        amount: logged,
        source: source.into(),
        detail: Some(detail.into()),
    });
    Some(place)
}

/// The first stack of `vnum` in the player's `pocket` that a new item of it (rarity 0, `upgrade`) joins and that is
/// not full, with the room it has left.
fn open_stack(
    ctx: &Ctx<'_>,
    player: PlayerKey,
    vnum: ItemVnum,
    upgrade: u8,
    pocket: Pocket,
    stack: u16,
) -> Option<(ItemPlace, u16)> {
    // A new item as `grant` makes it; its number does not count for stacking.
    let mut probe = ItemInstance::new(ItemInstanceId::new(0), vnum, 1);
    probe.upgrade = upgrade;
    ctx.player(player)?
        .items()
        .pocket(pocket)
        .find(|(_, held)| held.stacks_with(&probe) && held.amount < stack)
        .map(|(slot, held)| (ItemPlace::Pocket(pocket, slot), stack - held.amount))
}

/// Adds `amount` to the stack at `place` (which has room for it) and logs it as `grant` logs a stack; whether it did.
fn top_up(ctx: &mut Ctx<'_>, player: PlayerKey, place: ItemPlace, amount: u16, source: &str) -> bool {
    let now = ctx.now();
    let Some(p) = ctx.player_mut(player) else {
        return false;
    };
    let Some(held) = p.items_mut().get_mut(place) else {
        return false;
    };
    held.amount += amount;
    let (instance, vnum, total) = (held.id, held.vnum, held.amount);
    p.items_mut().log(ItemEvent {
        at: now,
        kind: ItemEventKind::Changed,
        item: Some(instance),
        vnum,
        amount,
        source: source.into(),
        detail: Some(format!("{{\"added\":{amount},\"amount\":{total}}}").into()),
    });
    true
}

/// The source of a pickup's gold event (D140).
pub const PICKUP_SOURCE: &str = "pickup";

/// Gold from the ground: refused to another before its time is over, while a durable answer is held (D141: its `gold`
/// would overwrite the balance; the coins stay), or when it would pass the gold limit (D140); else the gold added,
/// taken off the ground, `get` to the instance, a chat line and `gold`.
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
    // A held durable answer carries a `gold` line of the balance before this pickup: shown after it, it would undo the
    // balance shown here. Refused before the coins leave the ground, as every other economic action is (D141).
    if crate::messages::busy(ctx, player) {
        return Ok(());
    }
    let character = ctx.player(player).ok_or(PacketError::NotNow)?.character();
    let amount = u64::from(item.amount);
    // The one gold path (D140): past the limit the coins stay on the ground (the reference clamps instead).
    let gold = match ctx.change_gold(player, i64::from(item.amount), PICKUP_SOURCE, None) {
        Ok(gold) => gold,
        Err(GoldRefused::AboveLimit) => {
            crate::messages::middle(ctx, player, MAX_GOLD_REACHED);
            return Ok(());
        }
        Err(GoldRefused::BelowZero) => return Err(PacketError::NotNow),
    };
    taken(ctx, key, character, item.client_id().get());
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
            speaker: EntityRef::player(character).into(),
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

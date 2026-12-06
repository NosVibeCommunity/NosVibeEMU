//! Items on the ground (`docs/spec/rewards/drops.md` §3): laid by a kill, listed at a map join, gone after their
//! lifetime or when the instance holds too many. Picking up is the inventory's (`docs/spec/items/inventory.md`).

use crate::Reads;
use game_api::{Audience, Ctx, GroundItem, GroundKey, MapInstanceId, NewGroundItem, Player, PlayerKey};
use packets::entity::EntityRef;
use packets::rewards::{GroundDrop, GroundIn};
use packets::world::EntityOut;

/// Lays an item on an instance's ground: `drop` to the instance; then, while the instance holds more than
/// `[ground] per_instance`, the oldest goes (`out 9`). Nothing when the instance has no client ID left.
///
/// Source: reference server, the map's drop system (`drop` broadcast; at most 200, the oldest removed with its `out`).
pub fn drop(ctx: &mut Ctx<'_>, instance: MapInstanceId, new: NewGroundItem) {
    let Ok(key) = ctx.drop_ground_item(instance, new) else {
        return;
    };
    let Some(item) = ctx.world().ground_item(key).copied() else {
        return;
    };
    let cell = item.cell();
    ctx.broadcast(
        Audience::Instance(instance),
        &GroundDrop {
            vnum: item.vnum.get(),
            id: item.client_id().get(),
            x: cell.x,
            y: cell.y,
            amount: item.amount,
            quest: false,
            owner: item.owner.map_or(-1, |owner| i64::try_from(owner.get()).unwrap_or(-1)),
        },
    );
    let cap = usize::from(ctx.view::<Reads>().progression().ground().per_instance.max(1));
    while ctx
        .world()
        .instance(instance)
        .is_some_and(|map| map.ground_count() > cap)
    {
        let Some(oldest) = oldest(ctx, instance) else {
            break;
        };
        remove(ctx, oldest);
    }
}

/// The item that lies longest on an instance's ground (the first in table order among equals).
fn oldest(ctx: &Ctx<'_>, instance: MapInstanceId) -> Option<GroundKey> {
    let mut oldest: Option<(GroundKey, game_api::GameTime)> = None;
    for (key, item) in ctx.world().ground_items(instance) {
        if oldest.is_none_or(|(_, at)| item.dropped_at < at) {
            oldest = Some((key, item.dropped_at));
        }
    }
    oldest.map(|(key, _)| key)
}

/// Takes an item off the ground and tells the instance (`out 9 <id>`).
pub fn remove(ctx: &mut Ctx<'_>, key: GroundKey) -> Option<GroundItem> {
    let item = ctx.remove_ground_item(key)?;
    ctx.broadcast(
        Audience::Instance(key.instance()),
        &EntityOut {
            entity: EntityRef::object(item.client_id().get()),
        },
    );
    Some(item)
}

/// On every tick of an active instance: each item whose lifetime is over goes (`out 9`). A warm instance's items
/// wait for its next tick, and go with it when it winds down.
///
/// Source: reference server, the map's drop system (an item goes 180 s after it was dropped).
pub fn tick(ctx: &mut Ctx<'_>, instance: MapInstanceId) {
    let lifetime = u64::from(ctx.view::<Reads>().progression().ground().lifetime_ms);
    let now = ctx.now();
    let mut after = None;
    while let Some((key, item)) = ctx.world().next_ground_item(instance, after) {
        after = Some(key);
        if item.dropped_at.plus_millis(lifetime) <= now {
            remove(ctx, key);
        }
    }
}

/// The map join slot of ground items: the joiner gets `in 9` of every item on its instance's ground, in table order;
/// in a redraw, the whole instance gets them once.
///
/// Source: reference server, map join (the map's entity packets: portals, monsters, drops, NPCs).
pub fn send_ground(ctx: &mut Ctx<'_>, joiner: PlayerKey) {
    let Some(instance) = ctx.player(joiner).and_then(Player::instance) else {
        return;
    };
    let mut after = None;
    while let Some((key, item)) = ctx.world().next_ground_item(instance, after) {
        after = Some(key);
        let cell = item.cell();
        let packet = GroundIn::new(item.vnum.get(), item.client_id().get(), cell.x, cell.y, item.amount);
        ctx.send_listing(joiner, &packet);
    }
}

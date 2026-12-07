//! Perfume (D146, `docs/spec/upgrades/equipment.md` §7): an item bound to another character is bound again to the
//! user. The perfume's `u_i` asks the client to pick the item (`guri 18 1`); the client answers `guri 205`.

use crate::attempt::{self, Answer, Cost, refuse};
use crate::route::{Gate, gate_open, place};
use crate::{Reads, messages};
use game_api::items::ItemPlace;
use game_api::{Ctx, Event, ItemUseCall, ItemUsed, PacketError, PlayerKey};
use ids::{ItemKind, ItemVnum};
use packets::chat::{ChatColor, Guri};
use packets::ui::Info;
use packets::upgrades::PickItem;
use std::fmt::Write as _;

/// The source of its events.
pub const SOURCE: &str = "upgrade perfume";

/// The perfume's use: `guri 18 1 0 <id>`, the client asks for the item. Nothing is spent yet.
///
/// Source: reference server, the general item handler (perfume: `guri 18 1`).
///
/// # Errors
/// None: the item is kept.
pub fn use_perfume(ctx: &mut Ctx<'_>, player: PlayerKey, _call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    if let Some(character) = ctx.player(player).map(game_api::Player::character) {
        ctx.send(
            player,
            &PickItem {
                kind: 18,
                argument: PickItem::PERFUME,
                value: 0,
                character: character.get(),
            },
        );
    }
    Ok(ItemUsed::Kept)
}

/// `guri 205 <argument> <slot> <pocket>`: the item at that place, a weapon, armour, jewel or fashion item bound to
/// another character; the content's band for its level and heroic mark, and its row for the item's rarity (none:
/// refused); gold and the perfumes. The item is bound to the user. A busy player is refused (D141).
///
/// Source: reference server, the perfume guri handler (the item's slot in the user field, its pocket in the data;
/// its heroic override, `rarity × 40 + level` perfumes and 100,000 gold, is the content's heroic bands, `Assumed`).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `guri`; [`PacketError::NotNow`] for a refusal.
pub fn apply(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: Guri<'_> = game_api::decode(line)?;
    if !gate_open(ctx, player, Gate::Item) {
        return Err(PacketError::NotNow);
    }
    if ctx.durable(player).is_err() {
        refuse::say(ctx, player, ChatColor::YELLOW, messages::BUSY);
        return Err(PacketError::NotNow);
    }
    let (Some(slot), Some(pocket)) = (packet.user, packet.data) else {
        return Err(PacketError::NotNow);
    };
    let at = i32::try_from(pocket)
        .ok()
        .zip(i32::try_from(slot).ok())
        .and_then(|(pocket, slot)| place(pocket, slot));
    let Some(at @ ItemPlace::Pocket(..)) = at else {
        return Err(PacketError::NotNow);
    };
    let view = ctx.view::<Reads>();
    let perfume = view.upgrade_rules().perfume();
    let Some(p) = ctx.player(player) else {
        return Err(PacketError::NotNow);
    };
    let me = p.character();
    let Some(item) = p.items().get(at) else {
        return Err(PacketError::NotNow);
    };
    let (vnum, rarity, bound) = (item.vnum, item.rarity.get(), item.bound);
    let Some(stats) = view.item(vnum) else {
        return Err(PacketError::NotNow);
    };
    let wearable = matches!(
        stats.kind,
        ItemKind::Weapon | ItemKind::Armor | ItemKind::Jewelry | ItemKind::Fashion
    );
    let Some(other) = bound.filter(|owner| wearable && *owner != me) else {
        return refused(ctx, player);
    };
    let Some(band) = view.upgrade_rules().perfume_band(stats.level, stats.heroic) else {
        return refused(ctx, player);
    };
    let Some(row) = band.perfumes.iter().find(|row| row.rarity == rarity) else {
        return refused(ctx, player);
    };
    let mut cost = Cost::gold(u64::from(band.gold));
    cost.add(ItemVnum::new(perfume.item), u32::from(row.amount));
    if let Err(missing) = cost.check(ctx, player) {
        attempt::missing(ctx, player, missing);
        return Err(PacketError::NotNow);
    }

    cost.spend(ctx, player, SOURCE);
    let mut id = None;
    if let Some(item) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(at)) {
        item.bound = Some(me);
        id = Some(item.id);
    }
    let mut detail = attempt::Detail::new();
    let _ = write!(detail, "{{\"bound\":[{},{}]}}", other.get(), me.get());
    attempt::changed(ctx, player, at, SOURCE, &detail);
    if let Some(instance) = id {
        ctx.emit(Event::ItemChanged { player, instance });
    }
    let mut answer = Answer::new(ctx, player);
    answer.slot(at);
    answer.hold().send(&Info {
        message: packets::npcs::Rest(messages::PERFUMED),
    });
    Ok(())
}

fn refused(ctx: &mut Ctx<'_>, player: PlayerKey) -> Result<(), PacketError> {
    refuse::say(ctx, player, ChatColor::YELLOW, messages::PERFUME_REFUSED);
    Err(PacketError::NotNow)
}

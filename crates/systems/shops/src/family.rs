//! The family shop (menu 5, Salim's sign 48; task 8.5, D163; `docs/spec/shops/shops.md` §9): its tab lists each
//! upgrade with whether the player's family has it, can buy it or not yet (`n_inv 2 <npc> 0 <vnum>|<state>|<index>…`);
//! `buy` asks the realm for the upgrade, which the families system takes the gold for and saves with its row.

use crate::Reads;
use crate::messages;
use content::{ShopDef, View};
use game_api::realm::RealmRequest;
use game_api::realm::families::FamiliesRequest;
use game_api::social::FamilySummary;
use game_api::{Ctx, NpcKey, OpenWindow, PacketError, PlayerKey, WindowKind};
use ids::ItemVnum;
use packets::families::List;
use packets::families::window::{FamilyShopList, FamilyShopRow};
use packets::monsters::NpcTag;

/// The shop menu of the family upgrades.
///
/// Source: reference servers, the shop menu types (families 5).
pub const FAMILY_MENU: u8 = 5;

/// A row's state: the family can buy it.
pub const AVAILABLE: u8 = 0;
/// A row's state: the family has it.
pub const OWNED: u8 = 1;
/// A row's state: the requirements are not met (no family, its level, the upgrade before it).
pub const NOT_MET: u8 = 2;

/// The family shop of `npc`'s placement, if it has one.
pub(crate) fn shop_of<'c>(ctx: &Ctx<'c>, npc: NpcKey) -> Option<&'c ShopDef> {
    let spawn = ctx.npc(npc)?.spawn()?;
    let (_, shop) = ctx.view::<Reads>().shops().get(spawn)?;
    (shop.menu == FAMILY_MENU).then_some(shop)
}

/// The state of the upgrade `vnum` for `family`.
///
/// Source: reference servers, the family shop listing (0 available, 1 owned, 2 requirements not met).
#[must_use]
pub fn state(view: View<'_, Reads>, family: Option<&FamilySummary>, vnum: ItemVnum) -> u8 {
    let Some(family) = family else {
        return NOT_MET;
    };
    if family.upgrades.contains(&vnum.get()) {
        return OWNED;
    }
    let Some(upgrade) = view.item_attributes(vnum).and_then(|a| a.family_upgrade) else {
        return NOT_MET;
    };
    let before = upgrade.requires.is_none_or(|r| family.upgrades.contains(&r));
    if family.level >= upgrade.min_family_level && before {
        AVAILABLE
    } else {
        NOT_MET
    }
}

/// Whether `vnum` is a family upgrade (its item has a `family_upgrade`).
fn is_upgrade(view: View<'_, Reads>, vnum: ItemVnum) -> bool {
    view.item_attributes(vnum)
        .is_some_and(|attributes| attributes.family_upgrade.is_some())
}

/// Lists `tab` of `npc`'s family shop: each upgrade with its state for the player's family, the window recorded. A
/// tab without an upgrade lists nothing.
///
/// # Errors
/// [`PacketError::NotNow`] for an NPC without a family shop, a tab without an upgrade, or a player not in the world.
pub fn list(ctx: &mut Ctx<'_>, player: PlayerKey, npc: NpcKey, tab: u8) -> Result<(), PacketError> {
    let view = ctx.view::<Reads>();
    let shop = shop_of(ctx, npc).ok_or(PacketError::NotNow)?;
    let id = ctx.npc(npc).ok_or(PacketError::NotNow)?.client_id().get();
    let family = ctx.world().social().cache(player).and_then(|c| c.family.as_ref());
    let rows: Vec<FamilyShopRow> = shop
        .items_on(tab)
        .filter(|row| is_upgrade(view, row.item))
        .map(|row| FamilyShopRow {
            vnum: row.item.get(),
            state: state(view, family, row.item),
            index: row.slot,
        })
        .collect();
    if rows.is_empty() {
        // A tab without an upgrade is no family shop (an item shop's rows): nothing is listed.
        return Err(PacketError::NotNow);
    }
    let p = ctx.player_mut(player).ok_or(PacketError::NotNow)?;
    p.open_window(OpenWindow {
        window: WindowKind::Shop { tab, tax: 0 },
        npc: Some(npc),
        version: view.version(),
        shown: None,
    });
    ctx.send(
        player,
        &FamilyShopList {
            kind: NpcTag,
            npc: u64::from(id),
            unknown: 0,
            rows: (!rows.is_empty()).then_some(List(rows)),
        },
    );
    Ok(())
}

/// `buy 2 <npc> <slot> …` at a family shop whose `tab` is listed: the head asks the realm for the upgrade at `slot`
/// (its item's `family_upgrade` and price). Checked here before the realm: the head, no answer held, the gold. The
/// realm checks the rest (owned, the family's level, the upgrade before it) and reserves it; the families system
/// takes the gold and saves it with the upgrade's row (D163).
///
/// Source: reference servers, the family shop purchase (head only; the family's level; the upgrade before; the gold
/// taken once the family server answered).
///
/// # Errors
/// [`PacketError::NotNow`] for a slot that is not an upgrade of the tab, or a player not in the world.
pub fn buy(ctx: &mut Ctx<'_>, player: PlayerKey, shop: &ShopDef, tab: u8, slot: u16) -> Result<(), PacketError> {
    let view = ctx.view::<Reads>();
    // A window whose tab holds no upgrade any more (a reload made an item shop a family shop) is closed (council P7A
    // N9, as the item shops close theirs): nothing is bought under it.
    if !shop.items_on(tab).any(|row| is_upgrade(view, row.item)) {
        if let Some(p) = ctx.player_mut(player) {
            p.close_window();
        }
        return Err(PacketError::NotNow);
    }
    let row = shop
        .item_at(slot)
        .filter(|row| row.tab == tab)
        .ok_or(PacketError::NotNow)?;
    let attributes = view.item_attributes(row.item).ok_or(PacketError::NotNow)?;
    let upgrade = attributes.family_upgrade.ok_or(PacketError::NotNow)?;
    let price = crate::price::unit(row.price, attributes.price);
    let family = ctx.world().social().cache(player).and_then(|c| c.family.as_ref());
    let Some(rank) = family.map(|f| f.rank) else {
        messages::memo_error(ctx, player, messages::FAMILY_NONE);
        return Ok(());
    };
    if rank != 0 {
        messages::memo_error(ctx, player, messages::FAMILY_HEAD_ONLY);
        return Ok(());
    }
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    if p.progress().gold() < price {
        messages::memo_error(ctx, player, messages::NOT_ENOUGH_GOLD);
        return Ok(());
    }
    let character = p.character();
    ctx.realm(RealmRequest::Families(Box::new(FamiliesRequest::Buy {
        character,
        vnum: row.item.get(),
        price,
        min_level: upgrade.min_family_level,
        requires: upgrade.requires,
    })));
    Ok(())
}

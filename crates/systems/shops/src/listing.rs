//! `shopping`: a shop's tab (D135; `docs/spec/shops/shops.md` §2).

use crate::{Reads, price};
use content::{ItemFlag, ShopDef};
use game_api::{Ctx, NpcKey, OpenWindow, PacketError, PlayerKey, WindowKind};
use ids::Pocket;
use packets::monsters::NpcTag;
use packets::shops::{NumberList, ShopItems, ShopRequest, ShopRow, ShopRows, ShopSkills};
use std::borrow::Cow;

/// The entity kind of an NPC in the shop packets (`shopping <tab> 0 2 <npc>`, `buy 2 …`, `sell 2 …`).
pub const NPC_ENTITY: u8 = 2;

/// `shopping <tab> 0 2 <npc>`: an NPC of the player's map within reach (`Ctx::npc_at_hand`) whose placement has an
/// item or skill shop ([`shop_of`]) with the tab `tab`: the tab is listed ([`list`]). Anything else: nothing.
///
/// The tab is the shop's (`shops/<map>.toml` `tab`), not a dialog's button: a dialog's `shopping <n>` names the
/// shop's sign (the client's `shoptype.dat`), whose window the client opens itself, as it does for a click on the
/// sign over the NPC; the window's tabs then send `shopping <tab>` (council P7A N1). Every NPC with a shop shows its
/// sign, so the shop's own tabs are the gate.
///
/// Source: reference server, the `shopping` handler (the NPC of the map with a shop, then its listing of that type);
/// the client's `npctalk.dat` (`shopping <sign>`) and `shoptype.dat`; the reach and the tab check are ours (D131,
/// D132: the reference checks neither).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `shopping`; [`PacketError::NotNow`] for an entity that is not an
/// NPC at hand, an NPC without an item or skill shop, a tab its shop lacks, a player in a trade (D166: no shop
/// window opens during a trade; reference server, the shop handlers refuse in an exchange).
pub fn shopping(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: ShopRequest = game_api::decode(line)?;
    if packet.entity_kind != NPC_ENTITY || ctx.player(player).is_some_and(|p| p.trade().is_some()) {
        return Err(PacketError::NotNow);
    }
    let npc = ctx.npc_at_hand(player, packet.npc).map_err(|_| PacketError::NotNow)?;
    if let Some(shop) = crate::family::shop_of(ctx, npc) {
        if !shop.has_tab(packet.tab) {
            return Err(PacketError::NotNow);
        }
        return crate::family::list(ctx, player, npc, packet.tab);
    }
    let (shop, _) = shop_of(ctx, npc).ok_or(PacketError::NotNow)?;
    if !shop.has_tab(packet.tab) {
        return Err(PacketError::NotNow);
    }
    list(ctx, player, npc, packet.tab)
}

/// The shop menu kinds this system lists, sells and buys at as item or skill shops: items (0) and skills (1). The
/// family shop (5) lists its upgrades ([`crate::family`], task 8.5); the miniland shop (4) lists nothing until its
/// system exists (`docs/spec/shops/shops.md` §9; council P7A N10).
///
/// Source: reference server, the shop menu types (items 0, skills 1, miniland 4, families 5).
pub const MENUS: [u8; 2] = [0, 1];

/// The item or skill shop of `npc`'s placement in the version the step reads ([`MENUS`]), and the placement's
/// number (the source of the shop's events).
pub(crate) fn shop_of<'c>(ctx: &Ctx<'c>, npc: NpcKey) -> Option<(&'c ShopDef, u32)> {
    let spawn = ctx.npc(npc)?.spawn()?;
    let (_, shop) = ctx.view::<Reads>().shops().get(spawn)?;
    MENUS.contains(&shop.menu).then_some((shop, spawn.get()))
}

/// Lists `tab` of `npc`'s shop and records the shop window on the player (D133), with the content version and the
/// dignity tax listed: an item shop's rows (`n_inv 2 <npc> 0 <tax> <rows>`), or a skill shop's skills (`n_inv 2 <npc> 0
/// <class tab> <skills>`). A shop that is only a sign lists nothing.
///
/// Rows: equipment `0.<slot>.<item>.<rarity>.<upgrade>.<price>.0.0` (a dyeable item's design for its upgrade), every
/// other pocket `<pocket>.<slot>.<item>.-1.<price>`; the price the row's own or the item's, with the dignity tax
/// (`[economy] tax`), or in reputation for an item priced in it (no tax). A row whose item the content lacks is left
/// out. Skills: a class tab (any tab but 0) lists only the player's class's skills.
///
/// Source: reference server, the NPC shop listing (its shop types 100, 110, 120, 150 by dignity icon outside Act 4;
/// both row forms; the class tab of a skill shop).
///
/// # Errors
/// [`PacketError::NotNow`] for an NPC without a shop or a player not in the world.
pub fn list(ctx: &mut Ctx<'_>, player: PlayerKey, npc: NpcKey, tab: u8) -> Result<(), PacketError> {
    let view = ctx.view::<Reads>();
    let (shop, _) = shop_of(ctx, npc).ok_or(PacketError::NotNow)?;
    if shop.items.is_empty() && shop.skills.is_empty() {
        return Err(PacketError::NotNow);
    }
    let id = ctx.npc(npc).ok_or(PacketError::NotNow)?.client_id().get();
    let dignity = ctx.player(player).map_or(0, |p| p.progress().standing().dignity);
    let tax = view.world().economy().tax_percent(dignity);
    let p = ctx.player_mut(player).ok_or(PacketError::NotNow)?;
    p.open_window(OpenWindow {
        window: WindowKind::Shop { tab, tax },
        npc: Some(npc),
        version: view.version(),
        shown: None,
    });
    let class = p.appearance.class.code();
    if shop.is_skill_shop() {
        let skills: Vec<i32> = shop
            .skills_on(tab)
            .filter(|row| tab == 0 || view.skill(row.skill).is_some_and(|def| def.class == class))
            .map(|row| i32::from(row.skill.get()))
            .collect();
        let class_tab = u8::from(tab != 0 && shop.skills_on(tab).next().is_some());
        ctx.send(
            player,
            &ShopSkills {
                kind: NpcTag,
                npc: id,
                unknown_2: 0,
                class_tab,
                skills: (!skills.is_empty()).then_some(NumberList(Cow::Owned(skills))),
            },
        );
        return Ok(());
    }
    let rows: Vec<ShopRow> = shop
        .items_on(tab)
        .filter_map(|row| {
            let attributes = view.item_attributes(row.item)?;
            let unit = price::unit(row.price, attributes.price);
            let price = if attributes.flags.contains(&ItemFlag::PriceInReputation) {
                unit
            } else {
                price::taxed(unit, tax)
            };
            Some(if attributes.pocket == Pocket::Equipment {
                ShopRow::Gear {
                    slot: row.slot,
                    item: row.item.get(),
                    rarity: row.rarity,
                    upgrade: if attributes.flags.contains(&ItemFlag::Colorable) {
                        row.design
                    } else {
                        row.upgrade
                    },
                    price,
                }
            } else {
                ShopRow::Stack {
                    pocket: attributes.pocket.code(),
                    slot: row.slot,
                    item: row.item.get(),
                    price,
                }
            })
        })
        .collect();
    ctx.send(
        player,
        &ShopItems {
            kind: NpcTag,
            npc: id,
            unknown_2: 0,
            tax,
            rows: (!rows.is_empty()).then_some(ShopRows(Cow::Owned(rows))),
        },
    );
    Ok(())
}

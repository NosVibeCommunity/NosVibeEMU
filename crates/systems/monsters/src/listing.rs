//! The map join slots of monsters and NPCs, and their `in` packets (`docs/spec/monsters/entities.md` §6).

use crate::Reads;
use content::View;
use game_api::{Ctx, Monster, Npc, Player, PlayerKey};
use packets::monsters::{MonsterIn, NpcIn, NpcTag};
use packets::npcs::{Rest, ShopSign};
use rules::stats::MonsterSheet;

/// A monster's `in 3`: its kind, client ID, cell, direction and its HP and MP in percent of its kind's maxima.
/// `no_effect`: the client skips the appearing effect (`1` in the map join's list).
///
/// Source: reference server, the monster `in` generator.
pub fn monster_in(ctx: &mut Ctx<'_>, monster: &Monster, no_effect: bool) -> MonsterIn<'static> {
    let (hp, mp) = percents(ctx, monster.vnum, monster.hp, monster.mp);
    let cell = monster.cell();
    MonsterIn::new(
        monster.vnum.get(),
        monster.client_id().get(),
        cell.x,
        cell.y,
        monster.direction,
        hp,
        mp,
        no_effect,
    )
}

/// An NPC's `in 2`: as a monster's, with the dialog of its placement (`0` without one).
///
/// Source: reference server, the NPC `in` generator.
pub fn npc_in(ctx: &mut Ctx<'_>, npc: &Npc, no_effect: bool) -> NpcIn<'static> {
    let (hp, mp) = percents(ctx, npc.vnum, npc.hp, npc.mp);
    let dialog = npc
        .spawn()
        .and_then(|spawn| ctx.view::<Reads>().spawn(spawn))
        .and_then(|(_, spawn)| spawn.npc.dialog)
        .unwrap_or(0);
    let cell = npc.cell();
    NpcIn::new(
        npc.vnum.get(),
        npc.client_id().get(),
        cell.x,
        cell.y,
        npc.direction,
        hp,
        mp,
        dialog,
        no_effect,
    )
}

/// The sign over an NPC whose placement has a shop (D135): `shop 2 <id> 1 <menu> <sign> <name>`, sent after its
/// `in`; `None` for an NPC without one.
///
/// Source: reference server, the map's entity listing (an NPC's `in`, then its shop packet when it has a shop).
#[must_use]
pub fn shop_sign<'c>(view: View<'c, Reads>, npc: &Npc) -> Option<ShopSign<'c>> {
    let (_, shop) = view.shops().get(npc.spawn()?)?;
    Some(ShopSign {
        kind: NpcTag,
        id: npc.client_id().get(),
        open: 1,
        menu: shop.menu,
        sign: shop.sign,
        name: Rest(&shop.name),
    })
}

/// HP and MP in percent of the kind's maxima (100 when the version no longer has the kind).
fn percents(ctx: &mut Ctx<'_>, vnum: ids::MonsterVnum, hp: u32, mp: u32) -> (u8, u8) {
    ctx.monster_sheet::<Reads>(vnum).map_or((100, 100), |sheet| {
        (
            MonsterSheet::percent(hp, sheet.max_hp),
            MonsterSheet::percent(mp, sheet.max_mp),
        )
    })
}

/// The map join slot of monsters: the joiner gets `in 3` of every monster of its instance, in table order, without
/// the appearing effect; in a redraw, the whole instance gets them, each written once (`Ctx::send_listing`).
///
/// Source: reference server, map join (the map's entity packets: portals, then monsters, drops and NPCs, each `in`
/// without the effect).
pub fn send_monsters(ctx: &mut Ctx<'_>, joiner: PlayerKey) {
    let Some(instance) = ctx.player(joiner).and_then(Player::instance) else {
        return;
    };
    let mut after = None;
    while let Some((key, &monster)) = ctx.world().next_monster(instance, after) {
        after = Some(key);
        let packet = monster_in(ctx, &monster, true);
        ctx.send_listing(joiner, &packet);
    }
}

/// The map join slot of NPCs: the joiner gets `in 2` of every NPC of its instance, in table order, without the
/// appearing effect, each followed by its shop's sign ([`shop_sign`]); in a redraw, the whole instance gets them once
/// (as monsters).
///
/// Source: reference server, map join (as monsters; an NPC's shop packet after its `in`).
pub fn send_npcs(ctx: &mut Ctx<'_>, joiner: PlayerKey) {
    let Some(instance) = ctx.player(joiner).and_then(Player::instance) else {
        return;
    };
    let mut after = None;
    while let Some((key, &npc)) = ctx.world().next_npc(instance, after) {
        after = Some(key);
        let packet = npc_in(ctx, &npc, true);
        ctx.send_listing(joiner, &packet);
        if let Some(sign) = shop_sign(ctx.view::<Reads>(), &npc) {
            ctx.send_listing(joiner, &sign);
        }
    }
}

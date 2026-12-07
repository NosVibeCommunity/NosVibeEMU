//! Partner conversion (D146, `docs/spec/upgrades/equipment.md` §6): `up_gr 0 <pocket> <slot>` turns a player's weapon or
//! armour into its partner version.

use crate::attempt::{self, Answer, Cost, refuse};
use crate::route::place;
use crate::{Reads, messages};
use content::ConvertSlot;
use game_api::items::{ItemEvent, ItemEventKind, ItemInstance, ItemPlace};
use game_api::{Ctx, PacketError, PlayerKey};
use ids::{EquipSlot, ItemVnum, Pocket};
use packets::chat::ChatColor;
use packets::upgrades::{ShopEnd, UpgradeRequest};
use std::fmt::Write as _;

/// The source of its events.
pub const SOURCE: &str = "upgrade partner conversion";

/// `up_gr 0 <pocket> <slot>`: an item of the equipment pocket, a main weapon, secondary weapon or armour of exactly one
/// class (the reference's class switch: an item of several classes, or none, has no partner version), not a partner
/// item already; its partner version from the content (`[partner_conversion] result`, by slot, class and heroic);
/// gold `gold_base + gold_per_level × level` and `level` of the material. The item is replaced by a new one of the
/// partner version (a `destroyed` and a `created` event: the audit sees a new item, not a changed definition) with its
/// rarity, upgrade, rarity bonus and carved runes; its shell and cellon lines go, it is no longer bound. Always
/// succeeds; the answer is held like every attempt's (D141).
///
/// Source: reference server, the player item to partner item event handler (its price `300 × level + 2000` and the
/// river sand by level are the content's `gold_base`, `gold_per_level` and `material`).
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal.
pub fn request(ctx: &mut Ctx<'_>, player: PlayerKey, packet: &UpgradeRequest) -> Result<(), PacketError> {
    let Some(at @ ItemPlace::Pocket(Pocket::Equipment, _)) = place(packet.pocket, packet.slot) else {
        return refused(ctx, player, false);
    };
    let view = ctx.view::<Reads>();
    let rules = view.upgrade_rules();
    let conversion = rules.partner_conversion();
    let Some(item) = ctx.player(player).and_then(|p| p.items().get(at)) else {
        return refused(ctx, player, false);
    };
    let vnum = item.vnum;
    let Some(stats) = view.item(vnum) else {
        return refused(ctx, player, false);
    };
    let slot = match stats.slot {
        Some(EquipSlot::MainWeapon) => ConvertSlot::Weapon,
        Some(EquipSlot::SecondaryWeapon) => ConvertSlot::SecondaryWeapon,
        Some(EquipSlot::Armor) => ConvertSlot::Armor,
        _ => return refused(ctx, player, false),
    };
    let is_partner_item = conversion.result.iter().any(|row| row.item == vnum.get());
    let result = match &*stats.classes {
        [class] if !is_partner_item => rules.partner_item(slot, *class, stats.heroic),
        _ => None,
    };
    let Some(result) = result.filter(|result| view.item(*result).is_some()) else {
        return refused(ctx, player, true);
    };
    let level = u32::from(stats.level);
    let mut cost =
        Cost::gold(u64::from(conversion.gold_base) + u64::from(conversion.gold_per_level) * u64::from(level));
    cost.add(ItemVnum::new(conversion.material), level);
    if let Err(missing) = cost.check(ctx, player) {
        attempt::missing(ctx, player, missing);
        return Err(PacketError::NotNow);
    }
    let Ok(id) = ctx.new_item_id(result) else {
        return refused(ctx, player, false);
    };

    cost.spend(ctx, player, SOURCE);
    let now = ctx.now();
    let mut detail = attempt::Detail::new();
    let _ = write!(
        detail,
        "{{\"converted\":[{},{}],\"into\":{}}}",
        vnum.get(),
        result.get(),
        id.get()
    );
    let Some(old) = attempt::destroyed(ctx, player, at, SOURCE, &detail) else {
        return Ok(());
    };
    let mut new = ItemInstance::new(id, result, 1);
    new.rarity = old.rarity;
    new.upgrade = old.upgrade;
    new.bonus = old.bonus;
    // The source item stays its numbers and tooltip (its definition); the template gives the type and look (council
    // P7B U10).
    let lines = new.lines.get_or_insert_with(Box::default);
    lines.original = Some(vnum);
    lines.runes = old.lines.and_then(|lines| lines.runes);
    let Some(p) = ctx.player_mut(player) else { return Ok(()) };
    let items = p.items_mut();
    if items.insert(at, new).is_ok() {
        items.log(ItemEvent {
            at: now,
            kind: ItemEventKind::Created,
            item: Some(id),
            vnum: result,
            amount: 1,
            source: SOURCE.into(),
            detail: Some(detail.as_str().into()),
        });
    }
    let mut answer = Answer::new(ctx, player);
    answer.slot(at);
    answer.middle(messages::PARTNER_DONE);
    answer.end(ShopEnd::NPC);
    Ok(())
}

fn refused(ctx: &mut Ctx<'_>, player: PlayerKey, told: bool) -> Result<(), PacketError> {
    if told {
        refuse::say(ctx, player, ChatColor::YELLOW, messages::PARTNER_REFUSED);
    }
    refuse::shop_end(ctx, player, ShopEnd::NPC);
    refuse::end_dancing(ctx, player);
    Err(PacketError::NotNow)
}

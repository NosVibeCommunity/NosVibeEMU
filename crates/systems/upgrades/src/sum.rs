//! The glove and boot sum (D146, `docs/spec/upgrades/equipment.md` §5): `up_gr 8 <pocket> <slot> <pocket 2> <slot
//! 2>`.

use crate::attempt::{self, Answer, Cost, Roll, refuse};
use crate::route::place;
use crate::{Reads, equipment, messages};
use content::RATE_UNIT;
use game_api::items::ItemPlace;
use game_api::{Ctx, Event, ForcedOutcome, PacketError, PlayerKey};
use ids::{EquipSlot, Pocket};
use packets::chat::ChatColor;
use packets::upgrades::{Produced, ShopEnd, UpgradeRequest};
use std::fmt::Write as _;

/// The source of its events.
pub const SOURCE: &str = "upgrade sum";

/// `up_gr 8 <pocket> <slot> <pocket 2> <slot 2>`: two items of the equipment pocket at different slots, both gloves or
/// both boots, whose upgrades sum to a row of the table (the reference data's rows stop below 6); gold and the row's
/// materials. Success (the row's rate): the left one gains the right one's upgrade + 1 and its resistances (the
/// definition's and what sums fused into it), the right one is destroyed, `pdti 10` with the **left** item's slot
/// (not the reference's right one: the client shows the item that stays). Failure: both destroyed. Every refusal is
/// answered (the reference refuses silently).
///
/// Source: reference server, the item sum event handler.
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal.
pub fn request(ctx: &mut Ctx<'_>, player: PlayerKey, packet: &UpgradeRequest) -> Result<(), PacketError> {
    let right = packet
        .pocket2
        .zip(packet.slot2)
        .and_then(|(pocket, slot)| place(pocket, slot));
    let (
        Some(left @ ItemPlace::Pocket(Pocket::Equipment, left_slot)),
        Some(right @ ItemPlace::Pocket(Pocket::Equipment, _)),
    ) = (place(packet.pocket, packet.slot), right)
    else {
        return refused(ctx, player);
    };
    if left == right {
        return refused(ctx, player);
    }
    let view = ctx.view::<Reads>();
    let Some(p) = ctx.player(player) else {
        return refused(ctx, player);
    };
    let (Some(a), Some(b)) = (p.items().get(left), p.items().get(right)) else {
        return refused(ctx, player);
    };
    let (a_vnum, b_vnum, a_upgrade, b_upgrade) = (a.vnum, b.vnum, a.upgrade, b.upgrade);
    let b_fused = b.lines.as_deref().map_or([0; 4], |lines| lines.resistances);
    let (Some(a_stats), Some(b_stats)) = (view.item(a_vnum), view.item(b_vnum)) else {
        return refused(ctx, player);
    };
    let kind = a_stats
        .slot
        .filter(|slot| matches!(slot, EquipSlot::Gloves | EquipSlot::Boots));
    if kind.is_none() || kind != b_stats.slot {
        return refused(ctx, player);
    }
    let Some(row) = view.upgrade_rules().sum(a_upgrade.saturating_add(b_upgrade)) else {
        return refused(ctx, player);
    };
    let mut cost = Cost::gold(u64::from(row.gold));
    cost.add_materials(&row.materials, |_| 100);
    if let Err(missing) = cost.check(ctx, player) {
        attempt::missing(ctx, player, missing);
        return Err(PacketError::NotNow);
    }
    let success_rate = row.success;
    let r = b_stats.resistances;
    let gained = [r.fire, r.water, r.light, r.dark];

    cost.spend(ctx, player, SOURCE);
    let roll = attempt::roll(ctx, player);
    let success = match roll {
        Roll::Forced(outcome) => outcome == ForcedOutcome::Success,
        Roll::Drawn(_) => roll.band(&[u32::from(RATE_UNIT - success_rate.min(RATE_UNIT))]) == Some(1),
    };
    let after = if success {
        a_upgrade.saturating_add(b_upgrade).saturating_add(1)
    } else {
        a_upgrade
    };
    let mut detail = attempt::Detail::new();
    let _ = write!(
        detail,
        "{{\"roll\":{},\"of\":{RATE_UNIT},\"outcome\":\"{}\",\"upgrade\":[{a_upgrade},{after}]",
        roll.value(),
        if success { "success" } else { "fail" },
    );
    if success {
        let mut fused = [0i16; 4];
        if let Some(item) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(left)) {
            let lines = item.lines.get_or_insert_with(Box::default);
            for ((total, own), extra) in lines.resistances.iter_mut().zip(gained).zip(b_fused) {
                *total = total.saturating_add(own).saturating_add(extra);
            }
            fused = lines.resistances;
            item.upgrade = after;
        }
        let _ = write!(
            detail,
            ",\"resistances\":[{},{},{},{}]}}",
            fused[0], fused[1], fused[2], fused[3]
        );
        let mut right_detail = attempt::Detail::new();
        let _ = write!(
            right_detail,
            "{{\"roll\":{},\"outcome\":\"success\",\"into\":{}}}",
            roll.value(),
            left_slot
        );
        attempt::destroyed(ctx, player, right, SOURCE, &right_detail);
        attempt::changed(ctx, player, left, SOURCE, &detail);
        if let Some(id) = ctx.player(player).and_then(|p| p.items().get(left)).map(|item| item.id) {
            ctx.emit(Event::ItemChanged { player, instance: id });
        }
        let mut answer = Answer::new(ctx, player);
        answer.slot(left);
        answer.hold().send(&Produced {
            kind: Produced::FUSED,
            item: a_vnum.get(),
            amount: 1,
            slot: i16::from(left_slot),
            upgrade: after,
            rarity: 0,
        });
        answer.both(ChatColor::GREEN, messages::SUM_SUCCESS);
        answer.effect(equipment::SUCCESS_EFFECT);
    } else {
        detail.push('}');
        attempt::destroyed(ctx, player, right, SOURCE, &detail);
        attempt::destroyed(ctx, player, left, SOURCE, &detail);
        Answer::new(ctx, player).both(ChatColor::RED, messages::SUM_FAILED);
    }
    Answer::new(ctx, player).end(ShopEnd::NPC);
    Ok(())
}

fn refused(ctx: &mut Ctx<'_>, player: PlayerKey) -> Result<(), PacketError> {
    refuse::say(ctx, player, ChatColor::YELLOW, messages::SUM_REFUSED);
    refuse::end_dancing(ctx, player);
    Err(PacketError::NotNow)
}

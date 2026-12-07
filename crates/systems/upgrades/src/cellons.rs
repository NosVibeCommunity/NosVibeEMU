//! Cellons (D147, `docs/spec/upgrades/jewels.md`): `up_gr 3` puts a cellon in a necklace, ring or bracelet; the cellon
//! eraser clears a jewel's lines.

use crate::attempt::{self, Answer, Cost, Roll, refuse};
use crate::route::place;
use crate::{Reads, messages};
use content::RATE_UNIT;
use game_api::items::{CellonLine, ItemPlace};
use game_api::{Ctx, Event, ForcedOutcome, ItemUseCall, ItemUsed, PacketError, PlayerKey};
use ids::{CellonOptionId, EquipSlot, Pocket};
use packets::chat::ChatColor;
use packets::upgrades::{LinesEffect, ShopEnd, UpgradeRequest};
use std::fmt::Write as _;

/// The source of an attempt's events.
pub const SOURCE: &str = "upgrade cellon";

/// The source of the eraser's events.
pub const ERASER_SOURCE: &str = "upgrade cellon eraser";

/// The most cellon options of one level a draw chooses from.
const MAX_OPTIONS: usize = 64;

/// `up_gr 3 <jewel pocket> _ <jewel slot> _ <cellon pocket> <cellon slot>`: the jewel (a necklace, ring or bracelet
/// with cellon slots) at the jewel pocket and slot, the cellon (an item of `cellons.toml` `[[cost]]`) in the main
/// pocket. Refused before anything is spent: a cellon above the jewel's highest level, a jewel whose slots are full, a
/// number of lines without a chance in the table, not enough gold. Then the gold and the cellon are spent, success is
/// rolled as a real chance (by the lines held: not the reference's test that always passes), and on success an option
/// of the cellon's level is drawn, then its value in the option's range at that level; an option the jewel holds
/// already is a failure (reference).
///
/// Source: reference server, the upgrade packet handler (the jewel's slot in the third field, the cellon's pocket and
/// slot in the fifth and sixth, the cellon pocket the main one), the cellon upgrade event handler and its option
/// generator (one option of the level, then a value in its range).
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal.
pub fn request(ctx: &mut Ctx<'_>, player: PlayerKey, packet: &UpgradeRequest) -> Result<(), PacketError> {
    let jewel = packet.pocket2.and_then(|slot| place(packet.pocket, slot));
    let cellon = packet
        .pocket3
        .zip(packet.slot3)
        .and_then(|(pocket, slot)| place(pocket, slot));
    let (Some(at @ ItemPlace::Pocket(..)), Some(cellon_at @ ItemPlace::Pocket(Pocket::Main, _))) = (jewel, cellon)
    else {
        return refused(ctx, player, None);
    };
    let view = ctx.view::<Reads>();
    let table = view.cellons();
    let Some(p) = ctx.player(player) else {
        return refused(ctx, player, None);
    };
    let (Some(item), Some(cellon)) = (p.items().get(at), p.items().get(cellon_at)) else {
        return refused(ctx, player, None);
    };
    let (vnum, cellon_vnum) = (item.vnum, cellon.vnum);
    let held = item.lines.as_deref().map_or(0, |lines| lines.cellons.len());
    let Some(stats) = view.item(vnum) else {
        return refused(ctx, player, None);
    };
    let (Some(slots), true) = (
        stats.cellons,
        matches!(
            stats.slot,
            Some(EquipSlot::Necklace | EquipSlot::Ring | EquipSlot::Bracelet)
        ),
    ) else {
        return refused(ctx, player, None);
    };
    let Some(cost_row) = table.costs().of_item(cellon_vnum) else {
        return refused(ctx, player, None);
    };
    let level = cost_row.level;
    if level > slots.level {
        return refused(ctx, player, Some(messages::CELLON_TOO_HIGH));
    }
    if held >= usize::from(slots.slots) {
        return refused(ctx, player, Some(messages::CELLON_FULL));
    }
    let Some(chance) = table.costs().chance(held) else {
        return refused(ctx, player, None);
    };
    let mut cost = Cost::gold(u64::from(cost_row.gold));
    cost.add_at(cellon_at, cellon_vnum, 1);
    if cost.check(ctx, player).is_err() {
        return refused(ctx, player, Some(messages::NOT_ENOUGH_GOLD));
    }

    cost.spend(ctx, player, SOURCE);
    let roll = attempt::roll(ctx, player);
    let rolled = match roll {
        Roll::Forced(outcome) => outcome == ForcedOutcome::Success,
        Roll::Drawn(_) => roll.band(&[u32::from(RATE_UNIT - chance.min(RATE_UNIT))]) == Some(1),
    };
    // The option, then its value (D143's order), only after a success.
    let mut line = None;
    if rolled {
        let mut options = [(CellonOptionId::new(0), [0, 0]); MAX_OPTIONS];
        let mut count = 0;
        for option in table.options() {
            if let (Some(range), Some(entry)) = (option.range(level), options.get_mut(count)) {
                *entry = (option.id, range);
                count += 1;
            }
        }
        if count > 0 {
            let pick = attempt::draw(ctx, player, u32::try_from(count).unwrap_or(u32::MAX));
            let (option, [low, high]) = options[pick as usize];
            let span = u32::try_from(i64::from(high) - i64::from(low) + 1).unwrap_or(1);
            let value = low.saturating_add(i32::try_from(attempt::draw(ctx, player, span)).unwrap_or(0));
            line = Some(CellonLine { option, value });
        }
    }
    let duplicate = line.is_some_and(|line| {
        ctx.player(player)
            .and_then(|p| p.items().get(at))
            .and_then(|item| item.lines.as_deref())
            .is_some_and(|lines| lines.cellons.iter().any(|held| held.option == line.option))
    });
    let added = line.filter(|_| !duplicate);
    let mut detail = attempt::Detail::new();
    let _ = write!(
        detail,
        "{{\"roll\":{},\"of\":{RATE_UNIT},\"outcome\":\"{}\",\"cellon\":{},\"lines\":[{held},{}]",
        roll.value(),
        if added.is_some() { "success" } else { "fail" },
        cellon_vnum.get(),
        held + usize::from(added.is_some()),
    );
    if let Some(line) = line {
        let _ = write!(detail, ",\"option\":{},\"value\":{}", line.option.get(), line.value);
    }
    detail.push('}');
    if let Some(line) = added
        && let Some(item) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(at))
    {
        let lines = item.lines.get_or_insert_with(Box::default);
        let mut cellons = Vec::with_capacity(lines.cellons.len() + 1);
        cellons.extend_from_slice(&lines.cellons);
        cellons.push(line);
        lines.cellons = cellons.into_boxed_slice();
    }
    attempt::changed(ctx, player, at, SOURCE, &detail);
    if added.is_some()
        && let Some(id) = ctx.player(player).and_then(|p| p.items().get(at)).map(|item| item.id)
    {
        ctx.emit(Event::ItemChanged { player, instance: id });
    }
    let mut answer = Answer::new(ctx, player);
    answer.slot(at);
    answer.middle(if added.is_some() {
        messages::CELLON_SUCCESS
    } else {
        messages::CELLON_FAILED
    });
    answer.hold().send(&ShopEnd::NPC);
    Ok(())
}

/// The cellon eraser's use (`u_i … <jewel pocket> <jewel slot>` in the eighth and ninth fields): a jewel with cellon
/// lines loses them all; the eraser is spent. A durable action (D141): busy refuses it, its answer is held.
///
/// Source: reference server, the general item handler (cellon eraser: a jewellery item with options, cleared; the
/// eraser removed; "erased" and `guri 17 1`).
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal; the eraser is kept then.
pub fn erase(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    if ctx.durable(player).is_err() {
        refuse::say(ctx, player, ChatColor::YELLOW, messages::BUSY);
        return Err(PacketError::NotNow);
    }
    let Some(at) = target(call.line) else {
        return Err(PacketError::NotNow);
    };
    let view = ctx.view::<Reads>();
    let Some(item) = ctx.player(player).and_then(|p| p.items().get(at)) else {
        return Err(PacketError::NotNow);
    };
    let jewel = view
        .item(item.vnum)
        .is_some_and(|stats| stats.kind == ids::ItemKind::Jewelry);
    let held = item.lines.as_deref().map_or(0, |lines| lines.cellons.len());
    if !jewel {
        return Err(PacketError::NotNow);
    }
    if held == 0 {
        refuse::say(ctx, player, ChatColor::RED, messages::ERASER_NOTHING);
        refuse::middle(ctx, player, messages::ERASER_NOTHING);
        return Err(PacketError::NotNow);
    }
    let mut cost = Cost::gold(0);
    cost.add_at(ItemPlace::Pocket(call.pocket, call.slot), call.vnum, 1);
    if cost.check(ctx, player).is_err() {
        return Err(PacketError::NotNow);
    }
    cost.spend(ctx, player, ERASER_SOURCE);
    if let Some(item) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(at))
        && let Some(lines) = item.lines.as_deref_mut()
    {
        lines.cellons = Box::default();
        if lines.is_empty() {
            item.lines = None;
        }
    }
    let mut detail = attempt::Detail::new();
    let _ = write!(detail, "{{\"lines\":[{held},0]}}");
    attempt::changed(ctx, player, at, ERASER_SOURCE, &detail);
    if let Some(id) = ctx.player(player).and_then(|p| p.items().get(at)).map(|item| item.id) {
        ctx.emit(Event::ItemChanged { player, instance: id });
    }
    let mut answer = Answer::new(ctx, player);
    answer.slot(at);
    answer.middle(messages::CELLON_ERASED);
    answer.hold().send(&LinesEffect::CHANGED);
    Ok(ItemUsed::Kept)
}

/// The item a `u_i` points the used item at: `u_i <kind> <user> <pocket> <slot> <a> <b> <target pocket> <target
/// slot>` (fields read after `^` and spaces alike, as the reference splits it; the shell's question answers in this
/// layout: `#u_i^1^<user>^<pocket>^<slot>^1^1^<target pocket>^<target slot>`).
///
/// Source: reference server, the general item handler and the shell item handler (the target at the split line's
/// indices 8 and 9, which count the keep-alive number the line starts with: the seventh and eighth fields after the
/// header here), its shell question packet.
#[must_use]
pub fn target(line: &str) -> Option<ItemPlace> {
    let mut fields = line.split([' ', '^']).filter(|field| !field.is_empty()).skip(7);
    let pocket = fields.next()?.parse().ok()?;
    let slot = fields.next()?.parse().ok()?;
    place(pocket, slot)
}

/// The answer field of a `u_i` (the fifth after the header: `0` the first use, `1` once a question is answered).
#[must_use]
pub fn answer(line: &str) -> Option<i32> {
    line.split([' ', '^'])
        .filter(|field| !field.is_empty())
        .nth(5)?
        .parse()
        .ok()
}

fn refused(ctx: &mut Ctx<'_>, player: PlayerKey, why: Option<&str>) -> Result<(), PacketError> {
    if let Some(why) = why {
        refuse::middle(ctx, player, why);
        refuse::shop_end(ctx, player, ShopEnd::NPC);
    } else {
        refuse::end_dancing(ctx, player);
    }
    Err(PacketError::NotNow)
}

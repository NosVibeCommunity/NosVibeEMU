//! Rarity gambling (D146, `docs/spec/upgrades/rarity.md`): `up_gr 7` (unprotected, after a question; or with the
//! worn amulet) and `up_gr 21` (the protection scroll), at the NPC's rarity window (`wopen 7`).

use crate::attempt::{self, Answer, Cost, Detail, Roll, refuse};
use crate::route::place;
use crate::{Reads, amulet, equipment, messages};
use content::{AmuletEffect, MAX_RARITY, RATE_UNIT, RarityAmulet, ShellKind};
use game_api::items::{ItemPlace, ShellLine, ShellLines};
use game_api::{Ctx, Event, ForcedOutcome, PacketError, PlayerKey};
use ids::{EquipSlot, ItemVnum, Pocket, Rarity};
use packets::chat::{ChatColor, ChatText};
use packets::ui::{DialogAnswer, Question};
use packets::upgrades::{ShopEnd, UpgradeRequest, upgrade_type};
use rules::items::shells as shell_rules;
use std::borrow::Cow;
use std::fmt::Write as _;

/// The source of its events.
pub const SOURCE: &str = "upgrade rarity";

/// The shell kinds a shell amulet's success draws from, with even odds (reference: a PvP or a perfect shell).
pub const AMULET_SHELLS: [ShellKind; 2] = [ShellKind::Pvp, ShellKind::Perfect];

/// The level of a shell amulet's shell (reference: 99).
pub const AMULET_SHELL_LEVEL: u16 = 99;

/// What protects an attempt from destroying the item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Protection {
    /// Nothing: a failure destroys the item (asked first).
    None,
    /// The protection scroll (`up_gr 21`): a failure keeps the item; a new rarity applies only when higher.
    Scroll,
    /// A protection amulet worn: a failure keeps the item and spends a charge.
    Amulet,
}

/// `up_gr 7|21 <pocket> <slot> [<confirmation>]`: the item of the equipment pocket at that slot, a main weapon,
/// secondary weapon or armour. `21` is the scroll's gamble, the worn amulet ignored. For `7`, the worn amulet decides
/// the mode: an increase amulet raises the rarity by one, without
/// a cost or a roll, never past the highest (7 normal, 8 heroic, D146: not the reference's lowering at the top), and is
/// spent; otherwise a gamble: heroic amulets only on heroic items and the others only on normal ones (the scroll too,
/// reference), the content's gold and materials (and the scroll), success by the rarity before (a rarity below 0
/// always succeeds) plus the amulet's bonus, then the new rarity drawn by weight among those up to the item's highest;
/// with the scroll it applies only when higher. A failure destroys the item, unless the scroll (kept) or a protection
/// amulet (a charge spent) protects it. Unprotected and unconfirmed: the question first (`qna`), nothing spent. A new
/// rarity rolls the item's rarity bonus again (`rules::items::rarity`).
///
/// Source: reference server, the upgrade packet handler, its rarify extension (the question, the amulets) and the
/// gambling event handler (its defects not copied: rarity 8 drawn for normal items, an increase lowering the rarity at
/// the top, a heroic 8 lowered to 7, D146).
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal or the question.
pub fn request(ctx: &mut Ctx<'_>, player: PlayerKey, packet: &UpgradeRequest) -> Result<(), PacketError> {
    let Some(at @ ItemPlace::Pocket(Pocket::Equipment, slot)) = place(packet.pocket, packet.slot) else {
        return refused(ctx, player, None);
    };
    let view = ctx.view::<Reads>();
    let rules = view.upgrade_rules();
    let Some(item) = ctx.player(player).and_then(|p| p.items().get(at)) else {
        return refused(ctx, player, None);
    };
    let (vnum, before) = (item.vnum, item.rarity.get());
    let Some(stats) = view.item(vnum) else {
        return refused(ctx, player, None);
    };
    if !matches!(
        stats.slot,
        Some(EquipSlot::MainWeapon | EquipSlot::SecondaryWeapon | EquipSlot::Armor)
    ) {
        return refused(ctx, player, None);
    }
    let heroic = stats.heroic;
    // The scroll's mode first: its attempt ignores the worn amulet (no bonus, no increase, no heroic refusal by it,
    // no charge); amulets count for `up_gr 7` only (council P7B U7).
    let scroll_mode = packet.kind == upgrade_type::RARITY_SCROLL;
    let worn = if scroll_mode {
        None
    } else {
        amulet::worn(ctx, player).and_then(|worn| rules.amulet(worn).copied())
    };
    if let Some(row) = worn
        && row.heroic != heroic
    {
        let why = if heroic {
            messages::GAMBLE_HEROIC
        } else {
            messages::GAMBLE_NOT_HEROIC
        };
        return refused(ctx, player, Some(why));
    }
    let most = MAX_RARITY[usize::from(heroic)];
    if let Some(row) = worn.filter(|row| row.effect == AmuletEffect::Increase) {
        if before >= most {
            return refused(ctx, player, Some(messages::GAMBLE_MAX));
        }
        increase(ctx, player, at, row, before);
        return Ok(());
    }
    let protection = match (scroll_mode, worn) {
        (true, _) => Protection::Scroll,
        (false, Some(_)) => Protection::Amulet,
        (false, None) => Protection::None,
    };
    if protection == Protection::Scroll && heroic {
        return refused(ctx, player, Some(messages::GAMBLE_HEROIC));
    }
    if protection == Protection::None && packet.pocket2 != Some(1) {
        ask(ctx, player, slot);
        return Err(PacketError::NotNow);
    }
    let table = rules.rarity();
    let scroll = ItemVnum::new(table.scroll);
    if protection == Protection::Scroll && scroll.get() == 0 {
        return refused(ctx, player, None);
    }
    let mut cost = Cost::gold(u64::from(table.gold));
    cost.add_materials(&table.materials, |_| 100);
    if protection == Protection::Scroll {
        cost.add(scroll, 1);
    }
    if let Err(missing) = cost.check(ctx, player) {
        attempt::missing(ctx, player, missing);
        return Err(PacketError::NotNow);
    }
    let bonus = worn.map_or(0, |row| u32::from(row.bonus));
    let rate = if before < 0 {
        u32::from(RATE_UNIT)
    } else {
        (u32::from(rules.rarity_success(before)) + bonus).min(u32::from(RATE_UNIT))
    };

    // Spend.
    cost.spend(ctx, player, SOURCE);
    if protection == Protection::Scroll {
        let left = ctx.player(player).map_or(0, |p| attempt::carried(p.items(), scroll));
        Answer::new(ctx, player)
            .hold()
            .send(&if left == 0 { ShopEnd::ITEM } else { ShopEnd::PLAYER });
    }

    // Roll the outcome, then the new rarity (D143's order).
    let roll = attempt::roll(ctx, player);
    let success = match roll {
        Roll::Forced(outcome) => outcome == ForcedOutcome::Success,
        Roll::Drawn(_) => roll.band(&[u32::from(RATE_UNIT) - rate]) == Some(1),
    };
    let drawn = success.then(|| draw_rarity(ctx, player, heroic)).flatten();
    let applied = drawn.filter(|&new| protection != Protection::Scroll || new > before);
    let mut detail = Detail::new();
    let _ = write!(
        detail,
        "{{\"roll\":{},\"of\":{RATE_UNIT},\"outcome\":\"{}\",\"rarity\":[{before},{}]",
        roll.value(),
        match (success, applied) {
            (true, Some(_)) => "success",
            (true, None) => "kept",
            (false, _) => "fail",
        },
        applied.unwrap_or(before),
    );
    if let Some(drawn) = drawn {
        let _ = write!(detail, ",\"drawn\":{drawn}");
    }

    match (applied, success, protection) {
        (Some(new), _, _) => {
            set_rarity(ctx, player, at, new);
            if worn.is_some_and(|row| row.shell) {
                amulet_shell(ctx, player, at, &mut detail);
            }
            detail.push('}');
            attempt::changed(ctx, player, at, SOURCE, &detail);
            let line = messages::gambled(new);
            let mut answer = Answer::new(ctx, player);
            answer.slot(at);
            answer.effect(equipment::SUCCESS_EFFECT);
            answer.both(ChatColor::GREEN, &line);
        }
        (None, true, _) | (None, false, Protection::Scroll) => {
            detail.push('}');
            attempt::changed(ctx, player, at, SOURCE, &detail);
            let mut answer = Answer::new(ctx, player);
            answer.effect(equipment::FAIL_EFFECT);
            answer.both(ChatColor::RED, messages::GAMBLE_SAVED);
        }
        (None, false, Protection::Amulet) => {
            detail.push('}');
            attempt::changed(ctx, player, at, SOURCE, &detail);
            amulet::spend_charge(ctx, player, SOURCE);
            Answer::new(ctx, player).both(ChatColor::RED, messages::GAMBLE_AMULET_SAVED);
        }
        (None, false, Protection::None) => {
            detail.push('}');
            attempt::destroyed(ctx, player, at, SOURCE, &detail);
            Answer::new(ctx, player).both(ChatColor::RED, messages::GAMBLE_FAILED);
        }
    }
    Answer::new(ctx, player).stop();
    Ok(())
}

/// An increase amulet's use: the rarity one higher, the bonus rolled again, the amulet's charge spent (one: it is
/// gone), a shell drawn when the amulet says so.
fn increase(ctx: &mut Ctx<'_>, player: PlayerKey, at: ItemPlace, row: RarityAmulet, before: i8) {
    let new = before + 1;
    set_rarity(ctx, player, at, new);
    let mut detail = Detail::new();
    let _ = write!(
        detail,
        "{{\"outcome\":\"increase\",\"amulet\":{},\"rarity\":[{before},{new}]",
        row.item
    );
    if row.shell {
        amulet_shell(ctx, player, at, &mut detail);
    }
    detail.push('}');
    attempt::changed(ctx, player, at, SOURCE, &detail);
    amulet::spend_charge(ctx, player, SOURCE);
    let line = messages::gambled(new);
    let mut answer = Answer::new(ctx, player);
    answer.slot(at);
    answer.effect(equipment::SUCCESS_EFFECT);
    answer.both(ChatColor::GREEN, &line);
    answer.stop();
}

/// The new rarity, drawn by the content's weights among those up to the item's highest (7 normal, 8 heroic); `None`
/// when no rarity has a weight.
fn draw_rarity(ctx: &mut Ctx<'_>, player: PlayerKey, heroic: bool) -> Option<i8> {
    let rules = ctx.view::<Reads>().upgrade_rules();
    let total: u32 = rules.rarity_weights(heroic).map(|row| row.weight).sum();
    if total == 0 {
        return None;
    }
    let mut pick = attempt::draw(ctx, player, total);
    for row in rules.rarity_weights(heroic) {
        if pick < row.weight {
            return Some(row.rarity);
        }
        pick -= row.weight;
    }
    None
}

/// Sets the item's rarity and rolls its rarity bonus again (the shared rule, `rules::items::rarity::roll`), then tells
/// the systems that follow its values (`ItemChanged`).
fn set_rarity(ctx: &mut Ctx<'_>, player: PlayerKey, at: ItemPlace, rarity: i8) {
    let view = ctx.view::<Reads>();
    let Some(vnum) = ctx.player(player).and_then(|p| p.items().get(at)).map(|item| item.vnum) else {
        return;
    };
    let Some(stats) = view.item(vnum) else { return };
    let bonus = rules::items::rarity::roll(stats, rarity, ctx.rng());
    let Some(item) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(at)) else {
        return;
    };
    item.rarity = Rarity::new(rarity).unwrap_or(item.rarity);
    item.bonus = bonus;
    let id = item.id;
    ctx.emit(Event::ItemChanged { player, instance: id });
}

/// A success with an amulet that also gives a shell (the reference's random and first increase champion amulets), after
/// the new rarity is set: a shell kind drawn among [`AMULET_SHELLS`] with a table for the item's side and new rarity
/// whose lines can draw something, then its lines by the shells' rules (`rules::items::shells::draw`, task 7.6) at
/// [`AMULET_SHELL_LEVEL`]. It replaces the item's shell (no line drawn: none left). No such table: the shell is
/// unchanged. Appends `,"shell":{"kind":…,"lines":n}` to `detail` when a shell was drawn.
fn amulet_shell(ctx: &mut Ctx<'_>, player: PlayerKey, at: ItemPlace, detail: &mut Detail) {
    let view = ctx.view::<Reads>();
    let Some(item) = ctx.player(player).and_then(|p| p.items().get(at)) else {
        return;
    };
    let rarity = item.rarity.get();
    let armor = view
        .item(item.vnum)
        .is_some_and(|stats| stats.slot == Some(EquipSlot::Armor));
    let shells = view.shells();
    let mut kinds = AMULET_SHELLS;
    let mut count = 0;
    for kind in AMULET_SHELLS {
        if shells
            .draw(kind, armor, rarity)
            .is_some_and(|draw| shell_rules::drawable(shells, draw, armor, None))
            && let Some(slot) = kinds.get_mut(count)
        {
            *slot = kind;
            count += 1;
        }
    }
    if count == 0 {
        return;
    }
    let pick = attempt::draw(ctx, player, u32::try_from(count).unwrap_or(1));
    let kind = kinds.get(pick as usize).copied().unwrap_or(kinds[0]);
    let Some(draw) = shells.draw(kind, armor, rarity) else {
        return;
    };
    let rng = ctx.rng();
    let lines: Box<[ShellLine]> =
        shell_rules::draw(shells, draw, armor, AMULET_SHELL_LEVEL, None, &mut |n| rng.below(n))
            .into_iter()
            .map(|line| ShellLine {
                grade: line.grade,
                option: line.option,
                value: line.value,
                weight: 0,
            })
            .collect();
    let drawn = lines.len();
    let Some(item) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(at)) else {
        return;
    };
    let item_lines = item.lines.get_or_insert_with(Box::default);
    item_lines.shell = (drawn > 0).then(|| ShellLines::new(AMULET_SHELL_LEVEL, lines));
    if item_lines.is_empty() {
        item.lines = None;
    }
    let name = if kind == ShellKind::Pvp { "pvp" } else { "perfect" };
    let _ = write!(detail, ",\"shell\":{{\"kind\":\"{name}\",\"lines\":{drawn}}}");
}

/// The question before an unprotected gamble (`qna #up_gr^7^0^<slot>^1`), at once; nothing is spent.
fn ask(ctx: &mut Ctx<'_>, player: PlayerKey, slot: u8) {
    let arguments = [
        i64::from(upgrade_type::RARITY),
        i64::from(Pocket::Equipment.code()),
        i64::from(slot),
        1,
    ];
    ctx.send(
        player,
        &Question {
            answer: DialogAnswer {
                header: "up_gr",
                arguments: Cow::Borrowed(&arguments),
            },
            message: ChatText::new(messages::GAMBLE_ASK),
        },
    );
}

fn refused(ctx: &mut Ctx<'_>, player: PlayerKey, why: Option<&str>) -> Result<(), PacketError> {
    if let Some(why) = why {
        refuse::middle(ctx, player, why);
    }
    refuse::end_dancing(ctx, player);
    Err(PacketError::NotNow)
}

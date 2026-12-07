//! Rune carving (D149, `docs/spec/upgrades/runes.md`): `up_gr 83 1 _ <slot>` plain, `84` premium, `86` the fortune
//! scroll, `91` super premium; `… 2 …` removes the runes with the hammer; the anvil, the hammer and the solvent are
//! used on an item (`u_i`); the scrolls' `u_i` opens their window (`guri 12`).
//!
//! Source: reference server, the upgrade packet handler (the carving types, mode 1 carve and 2 remove, the item at
//! the third field's slot of the equipment pocket), the weapon and armour carving event handlers, the remove, repair
//! and solvent event handlers, the upgrade item handler (anvil, hammer, solvent; the scrolls' `guri 12`), the carving
//! configurations (`runes.toml` `[carving]`, `[[step]]`, `[scrolls]`).

use crate::attempt::{self, Answer, Cost, Roll, refuse};
use crate::cellons::target;
use crate::route::place;
use crate::shells::busy;
use crate::{Reads, messages};
use content::{ItemStats, RATE_UNIT, RuneScrolls, View};
use core::fmt::Write as _;
use game_api::items::{ItemPlace, RuneLine, RuneLines};
use game_api::{Ctx, Event, ForcedOutcome, ItemUseCall, ItemUsed, PacketError, PlayerKey};
use ids::{Class, EquipSlot, ItemVnum, Pocket};
use packets::chat::ChatColor;
use packets::items::RuneEntry;
use packets::upgrades::{OpenScrollWindow, RuneCarved, ShopEnd, UpgradeRequest, upgrade_type};

/// The source of a carving's events.
pub const SOURCE: &str = "upgrade runes";
/// The source of removing the runes (the hammer).
pub const REMOVE_SOURCE: &str = "upgrade runes remove";
/// The source of the anvil's events.
pub const ANVIL_SOURCE: &str = "upgrade runes anvil";
/// The source of the solvent's events.
pub const SOLVENT_SOURCE: &str = "upgrade runes solvent";

/// The highest carved level. Source: reference server, the carving handlers (`maxRuneUpgrade = 21`).
pub const MAX_LEVEL: u8 = 21;

/// The effects of a success, a failure and a repair. Source: reference server, its effect type enum (3005, 3004,
/// `UnfixedItem` 3003).
const SUCCESS_EFFECT: u32 = 3005;
const FAIL_EFFECT: u32 = 3004;
const REPAIR_EFFECT: u32 = 3003;

/// The texts (reference server, its English game dialog texts by key).
pub mod text {
    /// `RUNE_SHOUTMESSAGE_NEED_PERFUME`.
    pub const NEED_PERFUME: &str =
        "This equipment is bound to another player. Use perfume to make it yours before carving runes.";
    /// `RUNE_MSG_EQUIPMENT_IS_RUINED`.
    pub const RUINED: &str = "The equipment is damaged. Repair it with a Rune Repair Anvil first.";
    /// `RUNE_MSG_MAX_UPGRADE`.
    pub const MAX: &str = "You can't carve any more runes, the highest level has been reached.";
    /// `RUNE_MSG_UPGRADE_FAILED`.
    pub const FAILED: &str = "The rune upgrade failed. All materials have been used up.";
    /// `RUNE_MSG_UPGRADE_RUINED`.
    pub const RUIN: &str =
        "The rune upgrade failed and the equipment has been damaged. Damaged equipment can't be upgraded.";
    /// `RUNE_MSG_UPGRADE_RUINED_PROTECTED`.
    pub const RUIN_PROTECTED: &str = "The rune upgrade failed, but the scroll kept the equipment from being damaged.";
    /// `RUNE_MSG_REMOVED`.
    pub const REMOVED: &str = "The runes have been removed.";
    /// `RUNE_MSG_NO_RUNE`.
    pub const NO_RUNE: &str = "This equipment has no runes.";
    /// `RUNE_MSG_NOT_RUINED`.
    pub const NOT_RUINED: &str = "This equipment is not damaged.";
    /// `RUNE_MSG_REPAIRED`.
    pub const REPAIRED: &str = "The damaged equipment has been repaired.";
    /// `RUNE_MSG_SOLVENT_CANT_USE`.
    pub const SOLVENT_USED: &str = "Rune Solvent can't be used on this equipment again until a new rune is carved.";
}

/// The outcome of a carving.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// One level more and a rune line.
    Success,
    /// Nothing changes.
    Fail,
    /// The item is ruined, unless a scroll protects it.
    Ruin,
}

impl Outcome {
    /// Its name in the event's detail.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Fail => "fail",
            Self::Ruin => "ruin",
        }
    }

    /// The outcome a roll decides with the step's `fail` and `ruin` rates and the attempt's `bonus`: success gains
    /// `success × bonus / 10,000`, taken from fail and never more than it (the reference lets the bonus pass fail and
    /// its random bag scales every share); then the first `ruin` numbers ruin, the next `fail` fail, the rest succeed.
    /// A forced outcome: `success`, `ruin` (and `destroy`), anything else fails.
    #[must_use]
    pub fn of(roll: Roll, fail: u16, ruin: u16, bonus: u16) -> Self {
        let (fail, ruin) = (u32::from(fail), u32::from(ruin));
        let success = u32::from(RATE_UNIT).saturating_sub(fail + ruin);
        let bonus = (success * u32::from(bonus) / u32::from(RATE_UNIT)).min(fail);
        match roll {
            Roll::Forced(ForcedOutcome::Success) => Self::Success,
            Roll::Forced(ForcedOutcome::Ruin | ForcedOutcome::Destroy) => Self::Ruin,
            Roll::Forced(_) => Self::Fail,
            Roll::Drawn(_) => match roll.band(&[ruin, fail - bonus]) {
                Some(0) => Self::Ruin,
                Some(1) => Self::Fail,
                _ => Self::Success,
            },
        }
    }
}

/// Whether a weapon is a wand: a main weapon for mages only (the rune table's wand rule, as `item.runes`).
fn is_wand(stats: &ItemStats) -> bool {
    stats.slot == Some(EquipSlot::MainWeapon)
        && !stats.classes.is_empty()
        && stats.classes.iter().all(|&class| class == Class::Mage)
}

/// The side a carvable item is on: `Some(false)` a main weapon, `Some(true)` an armour.
fn side(stats: &ItemStats) -> Option<bool> {
    match stats.slot {
        Some(EquipSlot::MainWeapon) => Some(false),
        Some(EquipSlot::Armor) => Some(true),
        _ => None,
    }
}

/// The first of `scrolls` the player holds (the limited copies are listed first), or `None`.
fn held_scroll(ctx: &Ctx<'_>, player: PlayerKey, scrolls: &[u32]) -> Option<ItemVnum> {
    let p = ctx.player(player)?;
    scrolls
        .iter()
        .map(|&item| ItemVnum::new(item))
        .find(|&item| item.get() != 0 && attempt::carried(p.items(), item) > 0)
}

/// `up_gr 83|84|86|91 <mode> _ <slot>`: mode 2 removes the runes ([`remove`]); mode 1 carves the item at that slot of
/// the equipment pocket, a main weapon or an armour. Refused before anything is spent (each in the reference's order):
/// bound to another (perfume first), the side's minimum level and heroic mark (`[carving]`; an item that is heroic
/// passes the level when the side does not ask for heroic, reference), the type's scroll not held, ruined, at +21 or
/// with nothing left to draw (the bounded draw: not the reference's spin), no step for its level, the materials and
/// gold (premium: the content's percent of the gold). Then gold and the scroll are spent, the outcome rolled (the
/// scroll's bonus: fortune `fortune_bonus`, premium and super premium the side's), on success the next rune drawn;
/// the materials are spent, by a protected attempt only at the content's rate (one time in two, reference).
///
/// Draws, in order (D143): the outcome; on a success, the rune; for a protected attempt, a number below 10,000 for
/// the materials.
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal.
pub fn request(ctx: &mut Ctx<'_>, player: PlayerKey, packet: &UpgradeRequest) -> Result<(), PacketError> {
    let Some(at) = packet
        .pocket2
        .and_then(|slot| place(i32::from(Pocket::Equipment.code()), slot))
    else {
        return refused(ctx, player);
    };
    match packet.pocket {
        1 => {}
        2 => return remove(ctx, player, at, false).map(|_| ()),
        _ => return refused(ctx, player),
    }
    let view = ctx.view::<Reads>();
    let table = view.runes();
    let carving = table.carving();
    let Some(p) = ctx.player(player) else {
        return refused(ctx, player);
    };
    let me = p.character();
    let Some(item) = p.items().get(at) else {
        return refused(ctx, player);
    };
    let (vnum, bound) = (item.vnum, item.bound);
    let runes = item.lines.as_deref().and_then(|lines| lines.runes.as_ref());
    let (level, ruined) = runes.map_or((0, false), |runes| (runes.level, runes.ruined));
    let lines: Vec<(ids::RuneId, u8)> = runes.map_or_else(Vec::new, |runes| {
        runes.lines.iter().map(|line| (line.rune, line.tier)).collect()
    });
    let Some(stats) = view.item(vnum) else {
        return refused(ctx, player);
    };
    let Some(armor) = side(stats) else {
        return refused(ctx, player);
    };
    if bound.is_some_and(|owner| owner != me) {
        refuse::middle(ctx, player, text::NEED_PERFUME);
        return refused(ctx, player);
    }
    let rules = carving.side(armor);
    let low = stats.level < rules.min_level;
    if (rules.heroic && (!stats.heroic || low)) || (!rules.heroic && !stats.heroic && low) {
        return refused(ctx, player);
    }
    let scrolls: &RuneScrolls = &carving.scrolls;
    let (list, bonus, protected): (&[u32], u16, bool) = match packet.kind {
        upgrade_type::RUNES_SCROLL => (&scrolls.fortune, scrolls.fortune_bonus, true),
        upgrade_type::RUNES_PREMIUM => (&scrolls.premium, rules.premium_bonus, true),
        upgrade_type::RUNES_SUPER_PREMIUM => (&scrolls.super_premium, rules.super_premium_bonus, true),
        _ => (&[], 0, false),
    };
    let scroll = held_scroll(ctx, player, list);
    if protected && scroll.is_none() {
        return refused(ctx, player);
    }
    if ruined {
        refuse::say(ctx, player, ChatColor::YELLOW, text::RUINED);
        return refused(ctx, player);
    }
    let wand = is_wand(stats);
    if level >= MAX_LEVEL || !rules::items::runes::can_step(table, armor, wand, level + 1, &lines) {
        refuse::say(ctx, player, ChatColor::YELLOW, text::MAX);
        return refused(ctx, player);
    }
    let Some(step) = carving.step(armor, level) else {
        return refused(ctx, player);
    };
    let percent = if packet.kind == upgrade_type::RUNES_PREMIUM {
        u64::from(scrolls.premium_gold_percent)
    } else {
        100
    };
    let mut cost = Cost::gold(u64::from(step.gold) * percent / 100);
    if let Some(scroll) = scroll {
        cost.add(scroll, 1);
    }
    let mut materials = Cost::gold(0);
    materials.add_materials(&step.materials, |_| 100);
    let mut all = cost;
    for &(item, amount) in materials.items() {
        all.add(item, amount);
    }
    if let Err(missing) = all.check(ctx, player) {
        attempt::missing(ctx, player, missing);
        return Err(PacketError::NotNow);
    }
    let (fail, ruin) = (step.fail, step.ruin);
    let protected_materials = scrolls.protected_materials;

    // Spend the gold and the scroll; roll; the rune; the materials.
    cost.spend(ctx, player, SOURCE);
    let roll = attempt::roll(ctx, player);
    let outcome = Outcome::of(roll, fail, ruin, bonus);
    let mut lines = lines;
    let mut carved = None;
    if outcome == Outcome::Success {
        carved = rules::items::runes::step(table, armor, wand, level + 1, &mut lines, &mut |n| {
            u64::from(attempt::draw(ctx, player, u32::try_from(n).unwrap_or(u32::MAX)))
        });
    }
    let spend_materials =
        !protected || attempt::draw(ctx, player, u32::from(RATE_UNIT)) < u32::from(protected_materials);
    if spend_materials {
        materials.spend(ctx, player, SOURCE);
    }
    let after = if outcome == Outcome::Success { level + 1 } else { level };
    let ruins = outcome == Outcome::Ruin && !protected;
    let mut detail = attempt::Detail::new();
    let _ = write!(
        detail,
        "{{\"roll\":{},\"of\":{RATE_UNIT},\"outcome\":\"{}\",\"runes\":[{level},{after}],\"protected\":{protected},\
         \"materials\":{spend_materials},\"ruined\":{ruins}",
        roll.value(),
        outcome.name(),
    );
    if let Some((rune, tier)) = carved {
        let _ = write!(detail, ",\"rune\":{},\"tier\":{tier}", rune.get());
    }
    detail.push('}');
    let mut id = None;
    if let Some(item) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(at)) {
        match outcome {
            Outcome::Success => {
                let runes = RuneLines::new(
                    after,
                    lines.iter().map(|&(rune, tier)| RuneLine { rune, tier }).collect(),
                );
                item.lines.get_or_insert_with(Box::default).runes = Some(runes);
            }
            Outcome::Ruin if ruins => {
                if let Some(runes) = item.lines.get_or_insert_with(Box::default).runes.as_mut() {
                    runes.ruined = true;
                } else {
                    item.lines.get_or_insert_with(Box::default).runes = Some(RuneLines {
                        ruined: true,
                        ..RuneLines::new(0, Box::default())
                    });
                }
            }
            Outcome::Ruin | Outcome::Fail => {}
        }
        item.bound.get_or_insert(me);
        id = Some(item.id);
    }
    attempt::changed(ctx, player, at, SOURCE, &detail);
    if let Some(instance) = id {
        ctx.emit(Event::ItemChanged { player, instance });
    }
    let entry = carved.and_then(|(rune, tier)| rune_entry(view, rune, tier));
    let name = attempt::item_name(view, vnum);
    let shout = (outcome == Outcome::Success && after >= MAX_LEVEL).then(|| {
        let who = ctx.player(player).map_or("", |p| &*p.name);
        messages::upgraded(who, name, after)
    });
    // Any scroll of the list left keeps the window (the limited copy spent, the other still held: council P7B U17).
    let left = scroll.is_some() && held_scroll(ctx, player, list).is_some();
    let mut answer = Answer::new(ctx, player);
    match outcome {
        Outcome::Success => {
            answer.effect(SUCCESS_EFFECT);
            if let Some(line) = entry {
                answer.hold().send(&RuneCarved {
                    unknown: 0,
                    line,
                    dialog: RuneCarved::DIALOG,
                    item: vnum.get(),
                    level: after,
                });
            }
        }
        Outcome::Fail => {
            answer.effect(FAIL_EFFECT);
            answer.both(ChatColor::RED, text::FAILED);
        }
        Outcome::Ruin => {
            answer.effect(FAIL_EFFECT);
            answer.both(ChatColor::RED, if ruins { text::RUIN } else { text::RUIN_PROTECTED });
        }
    }
    if let Some(shout) = shout {
        answer.shout(&shout);
    }
    answer.slot(at);
    answer.end(if left { ShopEnd::NPC } else { ShopEnd::ITEM });
    Ok(())
}

/// A rune line as `e_info` and `ru_suc` write it.
fn rune_entry(view: View<'_, Reads>, rune: ids::RuneId, tier: u8) -> Option<RuneEntry> {
    let def = view.rune(rune)?;
    let slot = def.at_tier(tier)?;
    Some(RuneEntry {
        kind: def.bcard.kind(),
        // The content numbers sub-types from 1, the client from 0 (as `e_info`).
        sub: def.bcard.sub().saturating_sub(1),
        first: slot.raw.first.saturating_mul(4),
        second: slot.raw.second.saturating_mul(4),
        level: tier,
    })
}

/// Removes the runes of the item at `at` with the hammer: an item carved to +1 or more, the hammer held; the runes,
/// their ruin and the solvent's mark go, the hammer is spent.
///
/// Source: reference server, the rune remove event handler (`up_gr … 2` and the hammer's `u_i`: carved, the hammer
/// held; everything reset; the success effect; "removed" in the chat).
fn remove(ctx: &mut Ctx<'_>, player: PlayerKey, at: ItemPlace, used: bool) -> Result<ItemUsed, PacketError> {
    let view = ctx.view::<Reads>();
    let hammer = ItemVnum::new(view.runes().carving().scrolls.hammer);
    let Some(item) = ctx.player(player).and_then(|p| p.items().get(at)) else {
        return removal_refused(ctx, player, used);
    };
    let Some(level) = item
        .lines
        .as_deref()
        .and_then(|lines| lines.runes.as_ref())
        .map(|runes| runes.level)
    else {
        return removal_refused(ctx, player, used);
    };
    if level < 1 || view.item(item.vnum).and_then(side).is_none() || hammer.get() == 0 {
        return removal_refused(ctx, player, used);
    }
    let mut cost = Cost::gold(0);
    cost.add(hammer, 1);
    if cost.check(ctx, player).is_err() {
        return removal_refused(ctx, player, used);
    }
    cost.spend(ctx, player, REMOVE_SOURCE);
    let mut id = None;
    if let Some(item) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(at)) {
        if let Some(lines) = item.lines.as_deref_mut() {
            lines.runes = None;
        }
        if item.lines.as_deref().is_some_and(game_api::items::Lines::is_empty) {
            item.lines = None;
        }
        id = Some(item.id);
    }
    let mut detail = attempt::Detail::new();
    let _ = write!(detail, "{{\"runes\":[{level},0]}}");
    attempt::changed(ctx, player, at, REMOVE_SOURCE, &detail);
    if let Some(instance) = id {
        ctx.emit(Event::ItemChanged { player, instance });
    }
    let mut answer = Answer::new(ctx, player);
    answer.slot(at);
    answer.effect(SUCCESS_EFFECT);
    answer.say(ChatColor::YELLOW, text::REMOVED);
    if !used {
        answer.end(ShopEnd::NPC);
    }
    Ok(ItemUsed::Kept)
}

fn removal_refused(ctx: &mut Ctx<'_>, player: PlayerKey, used: bool) -> Result<ItemUsed, PacketError> {
    if !used {
        refuse::end_dancing(ctx, player);
    }
    Err(PacketError::NotNow)
}

/// The hammer's use on an item (`u_i … <target pocket> <target slot>`): its runes removed ([`remove`]).
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal; the hammer is kept then.
pub fn use_hammer(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    if busy(ctx, player) {
        return Err(PacketError::NotNow);
    }
    let Some(at) = target(call.line) else {
        return Err(PacketError::NotNow);
    };
    remove(ctx, player, at, true)
}

/// The anvil's use on a ruined main weapon or armour: the ruin is repaired, the anvil spent.
///
/// Source: reference server, the upgrade item handler (anvil: a main weapon or armour, "not damaged") and the repair
/// event handler (the effect 3003, "repaired" in the chat).
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal; the anvil is kept then.
pub fn use_anvil(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    if busy(ctx, player) {
        return Err(PacketError::NotNow);
    }
    let Some(at) = target(call.line) else {
        return Err(PacketError::NotNow);
    };
    let view = ctx.view::<Reads>();
    let Some(item) = ctx.player(player).and_then(|p| p.items().get(at)) else {
        return Err(PacketError::NotNow);
    };
    if view.item(item.vnum).and_then(side).is_none() {
        return Err(PacketError::NotNow);
    }
    let ruined = item
        .lines
        .as_deref()
        .and_then(|lines| lines.runes.as_ref())
        .is_some_and(|runes| runes.ruined);
    if !ruined {
        refuse::say(ctx, player, ChatColor::YELLOW, text::NOT_RUINED);
        return Err(PacketError::NotNow);
    }
    let mut cost = Cost::gold(0);
    cost.add_at(ItemPlace::Pocket(call.pocket, call.slot), call.vnum, 1);
    if cost.check(ctx, player).is_err() {
        return Err(PacketError::NotNow);
    }
    cost.spend(ctx, player, ANVIL_SOURCE);
    let mut id = None;
    if let Some(item) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(at)) {
        if let Some(runes) = item.lines.as_deref_mut().and_then(|lines| lines.runes.as_mut()) {
            runes.ruined = false;
            if runes.level == 0 && runes.lines.is_empty() {
                // A ruin before any carving: nothing else is left.
                if let Some(lines) = item.lines.as_deref_mut() {
                    lines.runes = None;
                }
            }
        }
        if item.lines.as_deref().is_some_and(game_api::items::Lines::is_empty) {
            item.lines = None;
        }
        id = Some(item.id);
    }
    let mut detail = attempt::Detail::new();
    let _ = detail.write_str("{\"ruined\":[true,false]}");
    attempt::changed(ctx, player, at, ANVIL_SOURCE, &detail);
    if let Some(instance) = id {
        ctx.emit(Event::ItemChanged { player, instance });
    }
    let mut answer = Answer::new(ctx, player);
    answer.slot(at);
    answer.effect(REPAIR_EFFECT);
    answer.say(ChatColor::YELLOW, text::REPAIRED);
    Ok(ItemUsed::Kept)
}

/// The solvent's use on a carved item: one level off and the newest line of that level's kind one tier down (a line
/// at tier 1 removed, [`rules::items::runes::undo`]), once until the next carving.
///
/// Source: reference server, the upgrade item handler (solvent: carved, "no rune"; used already, "can't use") and the
/// solvent event handler (the level down one, the newest rune taken off).
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal; the solvent is kept then.
pub fn use_solvent(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    if busy(ctx, player) {
        return Err(PacketError::NotNow);
    }
    let Some(at) = target(call.line) else {
        return Err(PacketError::NotNow);
    };
    let view = ctx.view::<Reads>();
    let Some(item) = ctx.player(player).and_then(|p| p.items().get(at)) else {
        return Err(PacketError::NotNow);
    };
    let Some(runes) = item
        .lines
        .as_deref()
        .and_then(|lines| lines.runes.as_ref())
        .filter(|r| r.level > 0)
    else {
        refuse::say(ctx, player, ChatColor::YELLOW, text::NO_RUNE);
        return Err(PacketError::NotNow);
    };
    if runes.solvent_used {
        refuse::say(ctx, player, ChatColor::YELLOW, text::SOLVENT_USED);
        return Err(PacketError::NotNow);
    }
    let level = runes.level;
    let mut lines: Vec<(ids::RuneId, u8)> = runes.lines.iter().map(|line| (line.rune, line.tier)).collect();
    rules::items::runes::undo(view.runes(), level, &mut lines);
    let mut cost = Cost::gold(0);
    cost.add_at(ItemPlace::Pocket(call.pocket, call.slot), call.vnum, 1);
    if cost.check(ctx, player).is_err() {
        return Err(PacketError::NotNow);
    }
    cost.spend(ctx, player, SOLVENT_SOURCE);
    let mut id = None;
    if let Some(item) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(at))
        && let Some(runes) = item.lines.as_deref_mut().and_then(|lines| lines.runes.as_mut())
    {
        runes.level = level - 1;
        runes.lines = lines.iter().map(|&(rune, tier)| RuneLine { rune, tier }).collect();
        runes.solvent_used = true;
        id = Some(item.id);
    }
    let mut detail = attempt::Detail::new();
    let _ = write!(detail, "{{\"runes\":[{level},{}]}}", level - 1);
    attempt::changed(ctx, player, at, SOLVENT_SOURCE, &detail);
    if let Some(instance) = id {
        ctx.emit(Event::ItemChanged { player, instance });
    }
    Answer::new(ctx, player).slot(at);
    Ok(ItemUsed::Kept)
}

/// A carving scroll's use: its window opens (`guri 12 1 <id> <window> 0`: the client's windows, fortune 93, premium
/// 89, super premium 107; the client then sends `up_gr` 86, 84 or 91; council P7B U5: the `up_gr` type was sent).
///
/// Source: reference server, the upgrade item handler (a scroll's effect value sent as `guri 12`) and its item loader
/// (the values of the rune scrolls 5823 and its event copy 93, 5813 89, the premium protection scrolls 107).
///
/// # Errors
/// [`PacketError::NotNow`] for an item that is no carving scroll.
pub fn use_scroll(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    let view = ctx.view::<Reads>();
    let scrolls = &view.runes().carving().scrolls;
    let item = call.vnum.get();
    let window = [
        (&scrolls.fortune, OpenScrollWindow::RUNES_FORTUNE),
        (&scrolls.premium, OpenScrollWindow::RUNES_PREMIUM),
        (&scrolls.super_premium, OpenScrollWindow::RUNES_SUPER_PREMIUM),
    ]
    .into_iter()
    .find(|(list, _)| list.contains(&item))
    .map(|(_, window)| window)
    .ok_or(PacketError::NotNow)?;
    crate::items::open_window(ctx, player, window)
}

/// Whether `item` is a carving scroll (its `u_i` row).
#[must_use]
pub fn is_scroll(view: View<'_, Reads>, item: u32) -> bool {
    let scrolls = &view.runes().carving().scrolls;
    [&scrolls.fortune, &scrolls.premium, &scrolls.super_premium]
        .iter()
        .any(|list| list.contains(&item))
}

fn refused(ctx: &mut Ctx<'_>, player: PlayerKey) -> Result<(), PacketError> {
    refuse::end_dancing(ctx, player);
    Err(PacketError::NotNow)
}

//! The shell upgrade (D148, `docs/spec/upgrades/shells.md` §4): a heroic weapon's or armour's shell lines gain
//! weight (0 to 2 each), each weight adding the option's `upgrade_bonus` on the sheet. `up_gr 104 <pocket> <slot>
//! <mode>` (0 normal, 150 premium, 151 powerful, 152 divine); a scroll's `u_i` opens the window (`guri 12 1 <id> 118
//! <mode>`); `req_info 14 <slot>` shows the item (`su_suc 1`); the solvent and the purifier take weight off.
//!
//! Source: the second reference server (owner, 2026-12-06: its shell upgrade only, fitted to our shells): its shell
//! upgrade event handler, its upgrade item handler (the scrolls, solvent, purifier), its information request type 14
//! and its `su_suc` generator, its shell upgrade configuration (`shells.toml` `[[upgrade]]`, `[upgrade_modes]`).

use crate::Reads;
use crate::attempt::{self, Answer, Cost, Roll, refuse};
use crate::cellons::target;
use crate::route::place;
use crate::shells::{busy, shell_json};
use content::{RATE_UNIT, ShellGrade, ShellUpgradeMode};
use core::fmt::Write as _;
use game_api::items::{ItemInstance, ItemPlace, ShellLine, ShellLines};
use game_api::{Ctx, Event, ForcedOutcome, ItemUseCall, ItemUsed, PacketError, PlayerKey};
use ids::{EquipSlot, ItemKind, ItemVnum, Pocket};
use packets::chat::ChatColor;
use packets::upgrades::{
    InfoRequest, LinesEffect, OpenScrollWindow, ShellUpgradeWindow, ShopEnd, UpgradeRequest, WeightedShellLine,
    WeightedShellLines,
};
use rules::items::shells::{self as shell_rules, MAX_LINE_WEIGHT};
use std::borrow::Cow;

/// The source of an attempt's events.
pub const SOURCE: &str = "upgrade shell";
/// The source of the solvent's events.
pub const SOLVENT_SOURCE: &str = "upgrade shell solvent";
/// The source of the purifier's events.
pub const PURIFIER_SOURCE: &str = "upgrade shell purifier";

/// The most lines a shell has (more than any draw table gives).
const MAX_LINES: usize = 16;

/// The effects of a success and a failure. Source: reference server, its effect type enum (3005, 3004).
const SUCCESS_EFFECT: u32 = 3005;
const FAIL_EFFECT: u32 = 3004;

/// The modes (the fourth field of `up_gr 104`). Source: second reference server, its upgrade packet types (premium
/// 150, powerful 151, divine 152; anything else normal).
pub mod mode {
    /// The table alone.
    pub const NORMAL: i32 = 0;
    /// The premium scroll.
    pub const PREMIUM: i32 = 150;
    /// The powerful scroll.
    pub const POWERFUL: i32 = 151;
    /// The divine scroll.
    pub const DIVINE: i32 = 152;
}

/// The texts (second reference server, its English game dialog texts by key; "ours" where it has none).
pub mod text {
    /// `SHELL_MSG_MAX_UPGRADE`.
    pub const MAX: &str = "The shell is already at maximum upgrade level.";
    /// `SHELL_MSG_NO_UPGRADABLE_OPTIONS`.
    pub const NO_OPTIONS: &str = "There are no shell options that can be upgraded.";
    /// `SHELL_MSG_UPGRADE_SUCCESS`.
    pub const SUCCESS: &str = "Shell upgrade succeeded.";
    /// `SHELL_MSG_UPGRADE_FAILED`.
    pub const FAILED: &str = "Shell upgrade failed.";
    /// `SHELL_MSG_UPGRADE_RUINED` (its "ruin" is our downgrade).
    pub const DOWNGRADED: &str = "Shell upgrade failed and the item was ruined.";
    /// `SHELL_MSG_UPGRADE_RUINED_PROTECTED`.
    pub const PROTECTED: &str = "Shell upgrade failed, but protection prevented ruin.";
    /// `SHELL_MSG_DOWNGRADED`.
    pub const SOLVED: &str = "Shell option downgraded.";
    /// `SHELL_MSG_PURIFIED`.
    pub const PURIFIED: &str = "Shell purified.";
    /// Ours: an exclusive item bound to another character (client text 12862 refuses it; its words are not in our
    /// sources).
    pub const NOT_YOURS: &str = "This item is bound to another character.";
    /// `ITEM_MESSAGE_ERASER_NO_SHELL`.
    pub const NO_SHELL: &str = "You can't erase shell options because there aren't any.";
}

/// The outcome of an attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// A line gains a weight.
    Success,
    /// Nothing changes.
    Fail,
    /// The last raised line loses a weight, unless the mode protects.
    Downgrade,
}

impl Outcome {
    /// Its name in the event's detail.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Fail => "fail",
            Self::Downgrade => "downgrade",
        }
    }

    /// The outcome a roll decides with the row's `fail` and `downgrade` rates and the mode's `success_bonus`: success
    /// gains `success × bonus / 10,000`, taken from fail and never more than it (not the reference's event bonus that
    /// leaves fail its share); then the first `downgrade` numbers downgrade, the next `fail` fail, the rest succeed. A
    /// forced outcome: `success`, `downgrade` (and `ruin`, `destroy`), anything else fails.
    #[must_use]
    pub fn of(roll: Roll, fail: u16, downgrade: u16, success_bonus: u16) -> Self {
        let (fail, downgrade) = (u32::from(fail), u32::from(downgrade));
        let success = u32::from(RATE_UNIT).saturating_sub(fail + downgrade);
        let bonus = (success * u32::from(success_bonus) / u32::from(RATE_UNIT)).min(fail);
        match roll {
            Roll::Forced(ForcedOutcome::Success) => Self::Success,
            Roll::Forced(ForcedOutcome::Downgrade | ForcedOutcome::Ruin | ForcedOutcome::Destroy) => Self::Downgrade,
            Roll::Forced(_) => Self::Fail,
            Roll::Drawn(_) => match roll.band(&[downgrade, fail - bonus]) {
                Some(0) => Self::Downgrade,
                Some(1) => Self::Fail,
                _ => Self::Success,
            },
        }
    }
}

/// The grades and weights of a shell's lines, on the stack.
fn weights(shell: &ShellLines) -> ([(ShellGrade, u8); MAX_LINES], usize) {
    let mut out = [(ShellGrade::C, 0); MAX_LINES];
    let mut count = 0;
    for (line, slot) in shell.lines.iter().zip(out.iter_mut()) {
        *slot = (line.grade, line.weight);
        count += 1;
    }
    (out, count)
}

/// The mode's rules, or `None` for an unknown mode.
fn mode_rules(modes: &content::ShellUpgradeModes, mode: i32) -> Option<Option<ShellUpgradeMode>> {
    match mode {
        mode::NORMAL => Some(None),
        mode::PREMIUM => Some(Some(modes.premium)),
        mode::POWERFUL => Some(Some(modes.powerful)),
        mode::DIVINE => Some(Some(modes.divine)),
        _ => None,
    }
}

/// `up_gr 104 <pocket> <slot> <mode>`: the item at that slot of the equipment pocket, a heroic main weapon, secondary
/// weapon or armour not bound to another, with shell lines; its total weight below `2 × (highest grade + 1)`; a line
/// that may gain weight (below 2, and the only weighted one of its grade); the mode's scroll held; the row of its total
/// weight; gold (less the mode's reduction) and materials. Gold and the scroll are always spent, the materials too
/// unless a failure keeps them at the mode's rate. Then the outcome (divine: always a success, nothing drawn), the
/// line that gains a weight drawn among the eligible ones, the item bound.
///
/// Draws, in order (D143): the outcome; on a failure of a mode that may keep the materials, a number below 10,000;
/// on a success, the line.
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal.
pub fn request(ctx: &mut Ctx<'_>, player: PlayerKey, packet: &UpgradeRequest) -> Result<(), PacketError> {
    let Some(at) = place(i32::from(Pocket::Equipment.code()), packet.slot) else {
        return refused(ctx, player);
    };
    let view = ctx.view::<Reads>();
    let rules = view.shells().rules();
    let Some(mode_rule) = mode_rules(&rules.upgrade_modes, packet.pocket2.unwrap_or(mode::NORMAL)) else {
        return refused(ctx, player);
    };
    let Some(p) = ctx.player(player) else {
        return refused(ctx, player);
    };
    let me = p.character();
    let Some(item) = p.items().get(at) else {
        return refused(ctx, player);
    };
    let Some(stats) = view.item(item.vnum) else {
        return refused(ctx, player);
    };
    if !matches!(
        stats.slot,
        Some(EquipSlot::MainWeapon | EquipSlot::SecondaryWeapon | EquipSlot::Armor)
    ) || !stats.heroic
    {
        return refused(ctx, player);
    }
    if item.bound.is_some_and(|owner| owner != me) {
        refuse::middle(ctx, player, text::NOT_YOURS);
        return refused(ctx, player);
    }
    let Some(shell) = item.lines.as_deref().and_then(|lines| lines.shell.as_ref()) else {
        return refused(ctx, player);
    };
    let (lines, count) = weights(shell);
    let lines = &lines[..count];
    let total: u8 = lines.iter().map(|&(_, weight)| weight).sum();
    if total >= shell_rules::most_weight(lines.iter().map(|&(grade, _)| grade)) {
        refuse::say(ctx, player, ChatColor::YELLOW, text::MAX);
        return refused(ctx, player);
    }
    let eligible = (0..count).filter(|&index| shell_rules::eligible(lines, index)).count();
    if eligible == 0 {
        refuse::say(ctx, player, ChatColor::YELLOW, text::NO_OPTIONS);
        return refused(ctx, player);
    }
    let scroll = ItemVnum::new(mode_rule.map_or(0, |mode| mode.scroll));
    if mode_rule.is_some() && scroll.get() == 0 {
        return refused(ctx, player);
    }
    let Some(row) = rules.upgrade_step(total) else {
        return refused(ctx, player);
    };
    let reduction = u64::from(mode_rule.map_or(0, |mode| mode.gold_reduction));
    let gold = u64::from(row.gold) - u64::from(row.gold) * reduction / u64::from(RATE_UNIT);
    let mut cost = Cost::gold(gold);
    cost.add(scroll, 1);
    let mut materials = Cost::gold(0);
    materials.add_materials(&row.materials, |_| 100);
    let mut all = cost;
    for &(item, amount) in materials.items() {
        all.add(item, amount);
    }
    if let Err(missing) = all.check(ctx, player) {
        attempt::missing(ctx, player, missing);
        return Err(PacketError::NotNow);
    }
    let (fail, downgrade) = (row.fail, row.downgrade);
    let mode_rule = mode_rule.unwrap_or_default();

    // Spend the gold and the scroll; roll; the materials.
    cost.spend(ctx, player, SOURCE);
    let (roll, outcome) = if mode_rule.always_succeeds {
        (None, Outcome::Success)
    } else {
        let roll = attempt::roll(ctx, player);
        (Some(roll), Outcome::of(roll, fail, downgrade, mode_rule.success_bonus))
    };
    let kept = outcome == Outcome::Fail
        && mode_rule.keep_materials > 0
        && attempt::draw(ctx, player, u32::from(RATE_UNIT)) < u32::from(mode_rule.keep_materials);
    if !kept {
        materials.spend(ctx, player, SOURCE);
    }

    // Apply.
    let mut raised = None;
    if outcome == Outcome::Success {
        let pick = attempt::draw(ctx, player, u32::try_from(eligible).unwrap_or(1));
        raised = (0..count)
            .filter(|&index| shell_rules::eligible(lines, index))
            .nth(pick as usize);
    }
    let protects = mode_rule.protects;
    let mut lowered = None;
    let mut detail = attempt::Detail::new();
    let mut id = None;
    if let Some(item) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(at)) {
        if let Some(shell) = item.lines.as_deref_mut().and_then(|lines| lines.shell.as_mut()) {
            match outcome {
                Outcome::Success => {
                    if let Some(line) = raised.and_then(|index| shell.lines.get_mut(index)) {
                        line.weight = (line.weight + 1).min(MAX_LINE_WEIGHT);
                    }
                    shell.last = raised.and_then(|index| u8::try_from(index).ok());
                    shell.solvent_used = false;
                }
                Outcome::Downgrade if !protects => {
                    // The line last raised, else another weighted line (the last in order): a ruin always lowers a
                    // weight while one is left; `last` then stays on a weighted line (council P7B U13).
                    if let Some(index) = downgraded(&shell.lines, shell.last)
                        && let Some(line) = shell.lines.get_mut(index)
                    {
                        line.weight -= 1;
                        lowered = u8::try_from(index).ok();
                        shell.last = downgraded(&shell.lines, lowered).and_then(|index| u8::try_from(index).ok());
                    }
                }
                Outcome::Downgrade | Outcome::Fail => {}
            }
            let after: u8 = shell.lines.iter().map(|line| line.weight).sum();
            let _ = write!(
                detail,
                "{{\"roll\":{},\"of\":{RATE_UNIT},\"outcome\":\"{}\",\"mode\":{},\"weight\":[{total},{after}],\
                 \"raised\":{},\"lowered\":{},\"materials\":{},\"shell\":",
                roll.map_or(-1, Roll::value),
                outcome.name(),
                packet.pocket2.unwrap_or(mode::NORMAL),
                raised.map_or(-1, |index| i64::try_from(index).unwrap_or(-1)),
                lowered.map_or(-1, i64::from),
                !kept,
            );
            shell_json(&mut detail, shell.level, &shell.lines);
            detail.push('}');
        }
        item.bound.get_or_insert(me);
        id = Some(item.id);
    }
    attempt::changed(ctx, player, at, SOURCE, &detail);
    if let Some(instance) = id {
        ctx.emit(Event::ItemChanged { player, instance });
    }
    let window = (outcome == Outcome::Success)
        .then(|| {
            ctx.player(player)
                .and_then(|p| p.items().get(at))
                .map(|item| upgrade_window(view, item))
        })
        .flatten();
    let left = ctx.player(player).map_or(0, |p| attempt::carried(p.items(), scroll));
    let mut answer = Answer::new(ctx, player);
    answer.slot(at);
    match outcome {
        Outcome::Success => {
            answer.effect(SUCCESS_EFFECT);
            answer.say(ChatColor::GREEN, text::SUCCESS);
            answer.middle(text::SUCCESS);
        }
        Outcome::Fail => {
            answer.effect(FAIL_EFFECT);
            answer.both(ChatColor::RED, text::FAILED);
        }
        Outcome::Downgrade => {
            answer.effect(FAIL_EFFECT);
            // A ruin of a shell without any weight lowers nothing: told as a failure, not a ruin (council P7B U13).
            let said = match (protects, lowered) {
                (true, _) => text::PROTECTED,
                (false, Some(_)) => text::DOWNGRADED,
                (false, None) => text::FAILED,
            };
            answer.both(ChatColor::RED, said);
        }
    }
    if let Some((lines, count, side, weight)) = window {
        answer.hold().send(&ShellUpgradeWindow {
            when: ShellUpgradeWindow::AFTER,
            side,
            weight,
            count: u8::try_from(count).unwrap_or(u8::MAX),
            lines: WeightedShellLines(Cow::Borrowed(&lines[..count])),
            closing: 100,
        });
    }
    answer.end(if scroll.get() != 0 && left == 0 {
        ShopEnd::ITEM
    } else {
        ShopEnd::PLAYER
    });
    Ok(())
}

type Window = ([WeightedShellLine; MAX_LINES], usize, u8, u8);

/// The shell upgrade window's lines of an item, its side (`0` weapon, `1` armour) and its total weight.
fn upgrade_window(view: content::View<'_, Reads>, item: &ItemInstance) -> Window {
    let mut lines = [WeightedShellLine {
        rank: 0,
        option: 0,
        value: 0,
        weight: 0,
    }; MAX_LINES];
    let side = u8::from(view.item(item.vnum).is_some_and(|stats| stats.kind == ItemKind::Armor));
    let mut count = 0;
    let mut total = 0u8;
    if let Some(shell) = item.lines.as_deref().and_then(|lines| lines.shell.as_ref()) {
        for (line, slot) in shell.lines.iter().zip(lines.iter_mut()) {
            *slot = WeightedShellLine {
                rank: packets_rank(line.grade),
                option: option_code(line.option.get()),
                value: line.value,
                weight: line.weight,
            };
            total = total.saturating_add(line.weight);
            count += 1;
        }
    }
    (lines, count, side, total)
}

/// An option's code as the client numbers it: an armour option's less 50 (`docs/spec/items/packets.md` §3.1).
const fn option_code(code: u8) -> u8 {
    if code >= content::FIRST_ARMOR_SHELL_OPTION {
        code - 50
    } else {
        code
    }
}

/// A line's rank as `e_info` shows it: C 1, B 2, A 3, S 4, PvP 9 (`docs/spec/items/packets.md` §3.1).
const fn packets_rank(grade: ShellGrade) -> u8 {
    match grade {
        ShellGrade::C => 1,
        ShellGrade::B => 2,
        ShellGrade::A => 3,
        ShellGrade::S => 4,
        ShellGrade::Pvp => 9,
    }
}

/// `req_info 14 <slot>`: the shell upgrade window's item at that slot of the equipment pocket (`su_suc 1`). Other
/// kinds of `req_info` are not built (nothing happens).
///
/// Source: second reference server, its information request handler (type 14: a wearable item of the equipment
/// pocket, `su_suc` before an upgrade).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `req_info`; [`PacketError::NotNow`] otherwise when nothing is
/// shown.
pub fn info(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: InfoRequest = game_api::decode(line)?;
    if packet.kind != InfoRequest::SHELL_UPGRADE {
        return Err(PacketError::NotNow);
    }
    let Some(at) = i32::try_from(packet.target)
        .ok()
        .and_then(|slot| place(i32::from(Pocket::Equipment.code()), slot))
    else {
        return Err(PacketError::NotNow);
    };
    let view = ctx.view::<Reads>();
    let Some(item) = ctx.player(player).and_then(|p| p.items().get(at)) else {
        return Err(PacketError::NotNow);
    };
    if !view
        .item(item.vnum)
        .is_some_and(|stats| matches!(stats.kind, ItemKind::Weapon | ItemKind::Armor))
    {
        return Err(PacketError::NotNow);
    }
    let (lines, count, side, weight) = upgrade_window(view, item);
    ctx.send(
        player,
        &ShellUpgradeWindow {
            when: ShellUpgradeWindow::BEFORE,
            side,
            weight,
            count: u8::try_from(count).unwrap_or(u8::MAX),
            lines: WeightedShellLines(Cow::Borrowed(&lines[..count])),
            closing: 100,
        },
    );
    Ok(())
}

/// A shell upgrade scroll's use: its window opens (`guri 12 1 <id> 118 <mode>`).
///
/// Source: second reference server, the upgrade item handler (the shell upgrade scrolls by their effect value 150,
/// 151, 152).
///
/// # Errors
/// [`PacketError::NotNow`] for an item that is no mode's scroll.
pub fn use_scroll(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    let modes = ctx.view::<Reads>().shells().rules().upgrade_modes;
    let item = call.vnum.get();
    let mode = [
        (modes.premium.scroll, mode::PREMIUM),
        (modes.powerful.scroll, mode::POWERFUL),
        (modes.divine.scroll, mode::DIVINE),
    ]
    .into_iter()
    .find(|&(scroll, _)| scroll != 0 && scroll == item)
    .map(|(_, mode)| mode)
    .ok_or(PacketError::NotNow)?;
    if let Some(character) = ctx.player(player).map(game_api::Player::character) {
        ctx.send(
            player,
            &OpenScrollWindow {
                kind: 12,
                argument: 1,
                character: character.get(),
                window: OpenScrollWindow::SHELL,
                mode: u16::try_from(mode).unwrap_or(0),
            },
        );
    }
    Ok(ItemUsed::Kept)
}

/// The solvent's use on a weapon or an armour: the line the last upgrade raised loses one weight, once until the next
/// upgrade (client text 12747). The purifier's: every weight back to 0. Each is spent.
///
/// Source: second reference server, the upgrade item handler (solvent: the last upgraded option down one and its mark
/// cleared; purifier: every weight to 0; "no shell" and "no upgradable options" in the chat and the middle; `guri 17
/// 1`).
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal; the item is kept then.
pub fn use_solvent(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    lower(ctx, player, call, false)
}

/// The purifier's use: see [`use_solvent`].
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal; the item is kept then.
pub fn use_purifier(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    lower(ctx, player, call, true)
}

fn lower(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>, all: bool) -> Result<ItemUsed, PacketError> {
    if busy(ctx, player) {
        return Err(PacketError::NotNow);
    }
    let Some(at @ ItemPlace::Pocket(..)) = target(call.line) else {
        return Err(PacketError::NotNow);
    };
    let view = ctx.view::<Reads>();
    let Some(item) = ctx.player(player).and_then(|p| p.items().get(at)) else {
        return Err(PacketError::NotNow);
    };
    if !view
        .item(item.vnum)
        .is_some_and(|stats| matches!(stats.kind, ItemKind::Weapon | ItemKind::Armor))
    {
        return Err(PacketError::NotNow);
    }
    let Some(shell) = item.lines.as_deref().and_then(|lines| lines.shell.as_ref()) else {
        return told(ctx, player, text::NO_SHELL);
    };
    let before: u8 = shell.lines.iter().map(|line| line.weight).sum();
    let open = if all {
        before > 0
    } else {
        !shell.solvent_used
            && shell
                .last
                .and_then(|index| shell.lines.get(usize::from(index)))
                .is_some_and(|line| line.weight > 0)
    };
    if !open {
        return told(ctx, player, text::NO_OPTIONS);
    }
    let mut cost = Cost::gold(0);
    cost.add_at(ItemPlace::Pocket(call.pocket, call.slot), call.vnum, 1);
    if cost.check(ctx, player).is_err() {
        return Err(PacketError::NotNow);
    }
    let source = if all { PURIFIER_SOURCE } else { SOLVENT_SOURCE };
    cost.spend(ctx, player, source);
    let mut detail = attempt::Detail::new();
    let mut id = None;
    if let Some(item) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(at))
        && let Some(shell) = item.lines.as_deref_mut().and_then(|lines| lines.shell.as_mut())
    {
        if all {
            shell.lines.iter_mut().for_each(|line| line.weight = 0);
        } else if let Some(line) = shell.last.and_then(|index| shell.lines.get_mut(usize::from(index))) {
            line.weight -= 1;
            shell.solvent_used = true;
        }
        shell.last = None;
        let after: u8 = shell.lines.iter().map(|line| line.weight).sum();
        let _ = write!(detail, "{{\"weight\":[{before},{after}],\"shell\":");
        shell_json(&mut detail, shell.level, &shell.lines);
        detail.push('}');
        id = Some(item.id);
    }
    attempt::changed(ctx, player, at, source, &detail);
    if let Some(instance) = id {
        ctx.emit(Event::ItemChanged { player, instance });
    }
    let mut answer = Answer::new(ctx, player);
    answer.slot(at);
    answer.middle(if all { text::PURIFIED } else { text::SOLVED });
    answer.hold().send(&LinesEffect::CHANGED);
    Ok(ItemUsed::Kept)
}

/// The line a ruin lowers: `last` while it is weighted, else the last weighted line in order; none without a weight.
fn downgraded(lines: &[ShellLine], last: Option<u8>) -> Option<usize> {
    last.map(usize::from)
        .filter(|&index| lines.get(index).is_some_and(|line| line.weight > 0))
        .or_else(|| lines.iter().rposition(|line| line.weight > 0))
}

fn told(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str) -> Result<ItemUsed, PacketError> {
    refuse::say(ctx, player, ChatColor::RED, text);
    refuse::middle(ctx, player, text);
    Err(PacketError::NotNow)
}

fn refused(ctx: &mut Ctx<'_>, player: PlayerKey) -> Result<(), PacketError> {
    refuse::end_dancing(ctx, player);
    Err(PacketError::NotNow)
}

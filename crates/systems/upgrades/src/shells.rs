//! Shells (D148, `docs/spec/upgrades/shells.md` §1–§3): identifying a shell with rainbow pearls (`u_i` → `guri 18 0`
//! → `guri 204`), putting a shell on a weapon or an armour (`u_i` → `qna` → `u_i … 1`), and erasing an item's shell
//! with the magic eraser. The shell upgrade is [`crate::shell_upgrade`].
//!
//! Each is a durable action (D141): a busy player is refused, the answer is held until its save is stored.

use crate::attempt::{self, Answer, Cost, Roll, refuse};
use crate::cellons::{answer, target};
use crate::route::{Gate, gate_open, place};
use crate::{Reads, messages};
use content::effects::ShellOption;
use content::{RATE_UNIT, ShellDraw};
use core::fmt::Write as _;
use game_api::items::{ItemPlace, ShellLine, ShellLines};
use game_api::{Ctx, Event, ForcedOutcome, ItemUseCall, ItemUsed, PacketError, PlayerKey};
use ids::{EquipSlot, ItemKind, ItemVnum};
use packets::chat::{ChatColor, ChatText, Guri};
use packets::ui::{DialogAnswer, Info, Question};
use packets::upgrades::{LinesEffect, PickItem};
use std::borrow::Cow;

/// The source of an identification's events.
pub const IDENTIFY_SOURCE: &str = "upgrade shell identify";
/// The source of putting a shell on an item.
pub const APPLY_SOURCE: &str = "upgrade shell apply";
/// The source of the magic eraser's events.
pub const ERASER_SOURCE: &str = "upgrade shell eraser";

/// The effect of a success over the player. Source: reference server, its effect type enum (`UpgradeSuccess` 3005).
pub const SUCCESS_EFFECT: u32 = 3005;

/// The weapon shell options a secondary weapon does not take: they belong to the main weapon.
///
/// Source: reference server, the shell item handler (its main weapon shells: anti magic disorder, more experience,
/// more job experience, more gold).
pub const MAIN_WEAPON_ONLY: [ShellOption; 4] = [
    ShellOption::AntiMagicDisorder,
    ShellOption::GainXp,
    ShellOption::GainJobXp,
    ShellOption::GainGold,
];

/// The texts (reference server, its English game dialog texts by key; "ours" where it has none).
pub mod text {
    /// `SHELLS_SHOUTMESSAGE_ALREADY_IDENTIFIED`.
    pub const ALREADY_IDENTIFIED: &str = "Options of this shell are already identified.";
    /// `SHELLS_INFO_SHELL_CANT_BE_IDENTIFIED`.
    pub const CANT_BE_IDENTIFIED: &str = "This shell couldn't be identified.";
    /// `SHELLS_SHOUTMESSAGE_IDENTIFIED`.
    pub const IDENTIFIED: &str = "Shell identified!";
    /// `SHELLS_SHOUTMESSAGE_MUST_BE_IDENTIFIED`.
    pub const MUST_BE_IDENTIFIED: &str = "The shell must be identified before using.";
    /// `SHELLS_SHOUTMESSAGE_FOR_ARMOR_ONLY`.
    pub const ARMOR_ONLY: &str = "You can only use this shell on armors.";
    /// `SHELLS_SHOUTMESSAGE_FOR_WEAPON_ONLY`.
    pub const WEAPON_ONLY: &str = "You can only use this shell on weapons.";
    /// `SHELLS_DIALOG_ADD_OPTIONS`.
    pub const ASK_ADD: &str =
        "Do you want to add an option to this item? If you agree, this item will be linked to you only.";
    /// `SHELLS_DIALOG_REPLACE_OPTIONS`.
    pub const ASK_REPLACE: &str = "The option will be replaced by the new one. You have 50% chance to succeed, or else \
                                   the new shell item will be destroyed. Proceed?";
    /// `SHELL_SHOUTMESSAGE_NEED_PERFUM_TO_CHANGE_SHELL`.
    pub const NEED_PERFUME: &str = "To replace the shell you need to use perfume on the equipment first.";
    /// `SHELLS_SHOUTMESSAGE_RARITY_TOO_HIGH`.
    pub const RARITY_TOO_HIGH: &str = "The shell rarity must be the same or lower than the equipment rarity.";
    /// `GAMBLING_MESSAGE_ITEM_IS_HEROIC` (the reference's text for a heroic item).
    pub const HEROIC: &str = "You can't gamble a heroic item.";
    /// `SHELLS_SHOUTMESSAGE_LEVEL_TOO_HIGH`.
    pub const LEVEL_TOO_HIGH: &str = "The level of the shell must be the same or lower than the equipment level.";
    /// `SHELLS_SHOUTMESSAGE_BROKEN`.
    pub const BROKEN: &str = "The shell was destroyed because you failed to insert it.";
    /// `SHELLS_SHOUTMESSAGE_OPTION_SET`.
    pub const OPTION_SET: &str = "Shell options have been added.";
    /// `ITEM_MESSAGE_ERASER_NO_SHELL`.
    pub const NO_SHELL: &str = "You can't erase shell options because there aren't any.";
    /// `SHELLS_SHOUTMESSAGE_ERASED`.
    pub const ERASED: &str = "The option has been erased.";
}

/// The rainbow pearl's use: the client is asked to pick the shell (`guri 18 0`), and answers `guri 204`.
///
/// Source: reference server, the general item handler (rainbow pearl: `guri 18`).
///
/// # Errors
/// Never.
pub fn use_pearl(ctx: &mut Ctx<'_>, player: PlayerKey, _call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    if let Some(character) = ctx.player(player).map(game_api::Player::character) {
        ctx.send(
            player,
            &PickItem {
                kind: 18,
                argument: PickItem::PEARL,
                value: 0,
                character: character.get(),
            },
        );
    }
    Ok(ItemUsed::Kept)
}

/// The draw table of a shell item, if the content has one: its kind and side, at its rarity.
fn draw_table<'c>(view: content::View<'c, Reads>, vnum: ItemVnum, rarity: i8) -> Option<(&'c ShellDraw, bool)> {
    let shell = view.item(vnum)?.shell?;
    Some((view.shells().draw(shell.kind, shell.armor, rarity)?, shell.armor))
}

/// `guri 204 <argument> <slot> <pocket>`: identify the shell at that place with rainbow pearls. Only an item of the
/// shell kind without lines (not the reference's any item); `level / levels_per_pearl + rarity` pearls (the shell's
/// level is its upgrade, reference); its lines drawn from the draw table of its kind, side and rarity (Phase 4's
/// rules, [`rules::items::shells::draw`]), drawn before anything is spent: a shell whose draw gives nothing cannot be
/// identified, and nothing is spent.
///
/// Source: reference server, the shell identification guri handler (type 204, the shell at the user's slot of the data's
/// pocket; already identified; pearls; "couldn't be identified"; the success effect).
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal.
pub fn identify(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: Guri<'_> = game_api::decode(line)?;
    if !gate_open(ctx, player, Gate::Item) {
        return Err(PacketError::NotNow);
    }
    if busy(ctx, player) {
        return Err(PacketError::NotNow);
    }
    let at = packet
        .data
        .zip(packet.user)
        .and_then(|(pocket, slot)| place(i32::try_from(pocket).ok()?, i32::try_from(slot).ok()?));
    let Some(at @ ItemPlace::Pocket(..)) = at else {
        return Err(PacketError::NotNow);
    };
    let view = ctx.view::<Reads>();
    let rules = view.shells().rules().identify;
    let Some(item) = ctx.player(player).and_then(|p| p.items().get(at)) else {
        return Err(PacketError::NotNow);
    };
    let (vnum, level, rarity) = (item.vnum, item.upgrade, item.rarity.get());
    if view.item(vnum).is_none_or(|stats| stats.kind != ItemKind::Shell) {
        return Err(PacketError::NotNow);
    }
    if item.lines.as_deref().is_some_and(|lines| lines.shell.is_some()) {
        refuse::middle(ctx, player, text::ALREADY_IDENTIFIED);
        return Err(PacketError::NotNow);
    }
    let pearl = ItemVnum::new(rules.pearl);
    if pearl.get() == 0 || rules.levels_per_pearl == 0 {
        return Err(PacketError::NotNow);
    }
    let pearls = u32::from(level / rules.levels_per_pearl) + u32::try_from(rarity.max(0)).unwrap_or(0);
    let mut cost = Cost::gold(0);
    cost.add(pearl, pearls.max(1));
    if let Err(missing) = cost.check(ctx, player) {
        attempt::missing(ctx, player, missing);
        return Err(PacketError::NotNow);
    }
    let Some((table, armor)) = draw_table(view, vnum, rarity) else {
        return cant_identify(ctx, player);
    };
    if !rules::items::shells::drawable(view.shells(), table, armor, None) {
        return cant_identify(ctx, player);
    }
    let drawn = rules::items::shells::draw(view.shells(), table, armor, u16::from(level), None, &mut |n| {
        u64::from(attempt::draw(ctx, player, u32::try_from(n).unwrap_or(u32::MAX)))
    });
    if drawn.is_empty() {
        return cant_identify(ctx, player);
    }

    let mut cost = Cost::gold(0);
    cost.add(pearl, pearls);
    cost.spend(ctx, player, IDENTIFY_SOURCE);
    let lines: Box<[ShellLine]> = drawn
        .iter()
        .map(|line| ShellLine {
            grade: line.grade,
            option: line.option,
            value: line.value,
            weight: 0,
        })
        .collect();
    let mut detail = attempt::Detail::new();
    let _ = write!(detail, "{{\"pearls\":{pearls},\"shell\":");
    shell_json(&mut detail, u16::from(level), &lines);
    detail.push('}');
    if let Some(item) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(at)) {
        item.lines.get_or_insert_with(Box::default).shell = Some(ShellLines::new(u16::from(level), lines));
    }
    attempt::changed(ctx, player, at, IDENTIFY_SOURCE, &detail);
    let mut answer = Answer::new(ctx, player);
    answer.slot(at);
    answer.middle(text::IDENTIFIED);
    answer.effect(SUCCESS_EFFECT);
    Ok(())
}

fn cant_identify(ctx: &mut Ctx<'_>, player: PlayerKey) -> Result<(), PacketError> {
    ctx.send(
        player,
        &Info {
            message: packets::npcs::Rest(text::CANT_BE_IDENTIFIED),
        },
    );
    Err(PacketError::NotNow)
}

/// A shell item's `u_i` on a weapon or an armour (`u_i 1 <user> <pocket> <slot> <answer> 1 <target pocket> <target
/// slot>`): with answer `0` the client is asked first (`qna`, adding or replacing); with `1` the shell goes on. Refused
/// before anything is spent: a shell not identified, a shell of the other side, an item bound to another (perfume
/// first), of a lower rarity than the shell's, heroic, or of a lower level than the shell's. An item that has a shell
/// already loses the new one at the content's rate (one time in two, reference; rolled). A secondary weapon does not
/// take the main weapon's four options. The item's shell is replaced and the item bound to the user; the shell is
/// spent either way.
///
/// Source: reference server, the shell item handler (request types 0 and 1, every check and message in its order, the
/// loss roll, the secondary weapon's options, `guri 17 1` and a message per line, the binding).
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal or the question.
pub fn use_shell(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    let shell_at = ItemPlace::Pocket(call.pocket, call.slot);
    let view = ctx.view::<Reads>();
    let Some(p) = ctx.player(player) else {
        return Err(PacketError::NotNow);
    };
    let me = p.character();
    let Some(shell_item) = p.items().get(shell_at) else {
        return Err(PacketError::NotNow);
    };
    let shell_rarity = shell_item.rarity.get();
    let Some(shell) = shell_item.lines.as_deref().and_then(|lines| lines.shell.clone()) else {
        refuse::middle(ctx, player, text::MUST_BE_IDENTIFIED);
        return Err(PacketError::NotNow);
    };
    let shell_armor = view
        .item(call.vnum)
        .and_then(|stats| stats.shell)
        .is_some_and(|s| s.armor);
    let Some(at @ ItemPlace::Pocket(target_pocket, target_slot)) = target(call.line) else {
        return Err(PacketError::NotNow);
    };
    let Some(item) = p.items().get(at) else {
        return Err(PacketError::NotNow);
    };
    let (vnum, rarity, bound, had_shell) = (
        item.vnum,
        item.rarity.get(),
        item.bound,
        item.lines.as_deref().is_some_and(|lines| lines.shell.is_some()),
    );
    let Some(stats) = view.item(vnum) else {
        return Err(PacketError::NotNow);
    };
    match stats.kind {
        ItemKind::Armor if !shell_armor => return middle(ctx, player, text::WEAPON_ONLY),
        ItemKind::Weapon if shell_armor => return middle(ctx, player, text::ARMOR_ONLY),
        ItemKind::Armor | ItemKind::Weapon => {}
        _ if shell_armor => return middle(ctx, player, text::ARMOR_ONLY),
        _ => return middle(ctx, player, text::WEAPON_ONLY),
    }
    if answer(call.line) != Some(1) {
        let arguments = [
            1,
            i64::try_from(me.get()).unwrap_or(i64::MAX),
            i64::from(call.pocket.code()),
            i64::from(call.slot),
            1,
            1,
            i64::from(target_pocket.code()),
            i64::from(target_slot),
        ];
        ctx.send(
            player,
            &Question {
                answer: DialogAnswer {
                    header: "u_i",
                    arguments: Cow::Borrowed(&arguments),
                },
                message: ChatText::new(if had_shell { text::ASK_REPLACE } else { text::ASK_ADD }),
            },
        );
        return Err(PacketError::NotNow);
    }
    if busy(ctx, player) {
        return Err(PacketError::NotNow);
    }
    if bound.is_some_and(|owner| owner != me) {
        return middle(ctx, player, text::NEED_PERFUME);
    }
    if rarity < shell_rarity {
        return middle(ctx, player, text::RARITY_TOO_HIGH);
    }
    if stats.heroic {
        return middle(ctx, player, text::HEROIC);
    }
    if u16::from(stats.level) < shell.level {
        return middle(ctx, player, text::LEVEL_TOO_HIGH);
    }
    let secondary = stats.slot == Some(EquipSlot::SecondaryWeapon);

    // The loss roll, for an item that has a shell: the first `loss` numbers lose the shell.
    let loss = u32::from(view.shells().rules().apply.loss);
    let (roll, lost) = if had_shell {
        let roll = attempt::roll(ctx, player);
        let lost = match roll {
            Roll::Forced(outcome) => outcome != ForcedOutcome::Success,
            Roll::Drawn(_) => roll.band(&[loss]) == Some(0),
        };
        (Some(roll), lost)
    } else {
        (None, false)
    };
    let mut lines: Vec<ShellLine> = shell.lines.to_vec();
    if secondary {
        lines.retain(|line| {
            view.shell_option(line.option)
                .is_none_or(|def| !MAIN_WEAPON_ONLY.contains(&def.option))
        });
    }
    let mut detail = attempt::Detail::new();
    let _ = write!(
        detail,
        "{{\"roll\":{},\"of\":{RATE_UNIT},\"outcome\":\"{}\",\"item\":{}}}",
        roll.map_or(-1, Roll::value),
        if lost { "lost" } else { "success" },
        vnum.get()
    );
    attempt::destroyed(ctx, player, shell_at, APPLY_SOURCE, &detail);
    if lost {
        Answer::new(ctx, player).middle(text::BROKEN);
        return Ok(ItemUsed::Kept);
    }
    let count = lines.len();
    let mut detail = attempt::Detail::new();
    let _ = detail.write_str("{\"shell\":");
    shell_json(&mut detail, shell.level, &lines);
    let _ = write!(detail, ",\"bound\":{}}}", me.get());
    let mut id = None;
    if let Some(item) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(at)) {
        // A secondary weapon's shell of main weapon lines only leaves no shell (council P7B U17), not an empty one.
        if lines.is_empty() {
            if let Some(item_lines) = item.lines.as_deref_mut() {
                item_lines.shell = None;
            }
            if item.lines.as_deref().is_some_and(game_api::items::Lines::is_empty) {
                item.lines = None;
            }
        } else {
            item.lines.get_or_insert_with(Box::default).shell =
                Some(ShellLines::new(shell.level, lines.into_boxed_slice()));
        }
        item.bound = Some(me);
        id = Some(item.id);
    }
    attempt::changed(ctx, player, at, APPLY_SOURCE, &detail);
    if let Some(instance) = id {
        ctx.emit(Event::ItemChanged { player, instance });
    }
    let mut answer = Answer::new(ctx, player);
    answer.slot(at);
    for _ in 0..count {
        answer.hold().send(&LinesEffect::CHANGED);
        answer.middle(text::OPTION_SET);
    }
    Ok(ItemUsed::Kept)
}

/// The magic eraser's use on a weapon or an armour (`u_i … <target pocket> <target slot>`): its shell lines are removed
/// (carved runes kept); the eraser is spent.
///
/// Source: reference server, the general item handler (magic eraser: a weapon or armour with options, "no shell" in
/// the chat and the middle, the shell removed, "erased").
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal; the eraser is kept then.
pub fn erase(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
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
    if !view
        .item(item.vnum)
        .is_some_and(|stats| matches!(stats.kind, ItemKind::Weapon | ItemKind::Armor))
    {
        return Err(PacketError::NotNow);
    }
    let Some(lines) = item
        .lines
        .as_deref()
        .and_then(|lines| lines.shell.as_ref())
        .map(|s| s.lines.len())
    else {
        refuse::say(ctx, player, ChatColor::RED, text::NO_SHELL);
        refuse::middle(ctx, player, text::NO_SHELL);
        return Err(PacketError::NotNow);
    };
    let mut cost = Cost::gold(0);
    cost.add_at(ItemPlace::Pocket(call.pocket, call.slot), call.vnum, 1);
    if cost.check(ctx, player).is_err() {
        return Err(PacketError::NotNow);
    }
    cost.spend(ctx, player, ERASER_SOURCE);
    let mut id = None;
    if let Some(item) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(at)) {
        if let Some(item_lines) = item.lines.as_deref_mut() {
            item_lines.shell = None;
        }
        if item.lines.as_deref().is_some_and(game_api::items::Lines::is_empty) {
            item.lines = None;
        }
        id = Some(item.id);
    }
    let mut detail = attempt::Detail::new();
    let _ = write!(detail, "{{\"shell\":[{lines},0]}}");
    attempt::changed(ctx, player, at, ERASER_SOURCE, &detail);
    if let Some(instance) = id {
        ctx.emit(Event::ItemChanged { player, instance });
    }
    let mut answer = Answer::new(ctx, player);
    answer.slot(at);
    answer.middle(text::ERASED);
    answer.hold().send(&LinesEffect::CHANGED);
    Ok(ItemUsed::Kept)
}

/// Whether `player` is busy (an earlier answer held, D141): told so in the chat.
pub fn busy(ctx: &mut Ctx<'_>, player: PlayerKey) -> bool {
    if ctx.durable(player).is_ok() {
        return false;
    }
    refuse::say(ctx, player, ChatColor::YELLOW, messages::BUSY);
    true
}

fn middle(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str) -> Result<ItemUsed, PacketError> {
    refuse::middle(ctx, player, text);
    Err(PacketError::NotNow)
}

/// A shell's lines as JSON for an event's detail: `{"level":n,"lines":[[grade,option,value,weight],...]}` (grade as
/// its rank, C 0 to S 3).
pub fn shell_json(out: &mut impl core::fmt::Write, level: u16, lines: &[ShellLine]) {
    let _ = write!(out, "{{\"level\":{level},\"lines\":[");
    for (index, line) in lines.iter().enumerate() {
        let comma = if index > 0 { "," } else { "" };
        let _ = write!(
            out,
            "{comma}[{},{},{},{}]",
            rules::items::shells::rank(line.grade),
            line.option.get(),
            line.value,
            line.weight
        );
    }
    let _ = out.write_str("]}");
}

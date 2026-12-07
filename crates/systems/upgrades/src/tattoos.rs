//! Tattoos (D149, `docs/spec/upgrades/tattoos.md`): learning one from its book (`up_gr 81 <pocket> <slot>`),
//! upgrading it (`up_gr 82 1 <skill>`, protected `85 … <skill>`), removing it (`82 2 <skill>` or `85 2 <skill>`, with
//! the remover), changing its pattern (`tchange`). A tattoo is a skill at a level 0 to 9 in one of the character's two
//! tattoo slots; a change emits `TattooChanged` (the skill window and the sheet follow, as with `player.tattoo`) and
//! logs an item event of no item (`docs/spec/items/commands.md` §6).
//!
//! Source: reference server, the upgrade packet handler (types 81, 82, 85: the book at the pocket and slot; the tattoo
//! by its skill in the second field, mode 1 upgrade, 2 remove), the add, upgrade and remove tattoo event handlers, the
//! tattoo change packet handler, the tattoo configurations (`tattoos.toml` `[learn]`, `[[step]]`, `[change]`).

use crate::attempt::{self, Answer, Cost, Roll, refuse};
use crate::route::{Gate, gate_open, place};
use crate::shells::busy;
use crate::{Reads, messages};
use content::{Lang, RATE_UNIT, View};
use game_api::items::{ItemEvent, ItemEventKind, TATTOO_SLOTS, Tattoo};
use game_api::{Ctx, Event, ForcedOutcome, PacketError, PlayerKey};
use ids::{ItemVnum, SkillVnum, TextKey, TextTable};
use packets::chat::ChatColor;
use packets::ui::Modal;
use packets::upgrades::{ShopEnd, TattooChange, UpgradeRequest, upgrade_type};
use std::fmt::Write as _;

/// The source of learning's events.
pub const LEARN_SOURCE: &str = "upgrade tattoo learn";
/// The source of an upgrade's events.
pub const SOURCE: &str = "upgrade tattoo";
/// The source of a removal's events.
pub const REMOVE_SOURCE: &str = "upgrade tattoo remove";
/// The source of a pattern change's events.
pub const CHANGE_SOURCE: &str = "upgrade tattoo change";

/// From this level a success is shouted. Source: reference server, the upgrade tattoo handler (`Upgrade == 9`).
pub const SHOUT_AT: u8 = Tattoo::MAX_LEVEL;

const SUCCESS_EFFECT: u32 = 3005;
const FAIL_EFFECT: u32 = 3004;

/// The texts (reference server, its English game dialog texts by key; "ours" where it has none).
pub mod text {
    use std::fmt::Write as _;

    /// Ours: the reference answers a third tattoo with a text about specialist cards.
    pub const FULL: &str = "You already have as many tattoos as you can.";
    /// `TATTOO_UPGRADE_DOWNGRADE`.
    pub const DOWNGRADE: &str = "Major failure! Level has been reduced by 1.";
    /// `TATTOO_UPGRADE_DOWNGRADE_PROTECTED`.
    pub const DOWNGRADE_PROTECTED: &str =
        "Major failure! However the Tattoo Safeguard Scroll prevented the level from dropping.";
    /// `UPGRADE_MESSAGE_FAILED`.
    pub const FAILED: &str = "Upgrade failed!";

    /// `TATTOO_ADDED`.
    #[must_use]
    pub fn added(name: &str) -> String {
        let mut line = String::new();
        let _ = write!(line, "Applied the {name} tattoo.");
        line
    }

    /// `TATTOO_UPGRADE_SUCCESS`.
    #[must_use]
    pub fn upgraded(name: &str, level: u8) -> String {
        let mut line = String::new();
        let _ = write!(line, "Upgraded the {name} tattoo! +{level}");
        line
    }

    /// `TATTOO_REMOVED`.
    #[must_use]
    pub fn removed(name: &str) -> String {
        let mut line = String::new();
        let _ = write!(line, "Removed the {name} tattoo.");
        line
    }

    /// `TATTOO_SWITCHED`.
    #[must_use]
    pub fn switched(name: &str) -> String {
        let mut line = String::new();
        let _ = write!(line, "Switched to the {name} tattoo.");
        line
    }
}

/// The outcome of an upgrade.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// One level more.
    Success,
    /// Nothing changes.
    Fail,
    /// One level less, unless protected or at 0.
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

    /// The outcome a roll decides with the step's rates: the first `downgrade` numbers downgrade, the next `fail`
    /// fail, the rest succeed. A forced outcome: `success`, `downgrade` (and `ruin`, `destroy`), anything else fails.
    #[must_use]
    pub fn of(roll: Roll, fail: u16, downgrade: u16) -> Self {
        match roll {
            Roll::Forced(ForcedOutcome::Success) => Self::Success,
            Roll::Forced(ForcedOutcome::Downgrade | ForcedOutcome::Ruin | ForcedOutcome::Destroy) => Self::Downgrade,
            Roll::Forced(_) => Self::Fail,
            Roll::Drawn(_) => match roll.band(&[u32::from(downgrade), u32::from(fail)]) {
                Some(0) => Self::Downgrade,
                Some(1) => Self::Fail,
                _ => Self::Success,
            },
        }
    }
}

/// A skill's name for a message (`Lang::Uk`), or `""`.
fn skill_name<'c>(view: View<'c, Reads>, skill: SkillVnum) -> &'c str {
    view.skill(skill)
        .and_then(|def| view.text(Lang::Uk, TextKey::new(TextTable::Skill, def.name)))
        .unwrap_or("")
}

/// The player's tattoos and whether it is transformed.
fn tattoos(ctx: &Ctx<'_>, player: PlayerKey) -> Option<([Option<Tattoo>; TATTOO_SLOTS], bool)> {
    let p = ctx.player(player)?;
    Some((*p.items().tattoos(), p.specialist.is_some()))
}

/// Sets tattoo slot `index` to `after` and logs it as `player.tattoo` does: an item event of no item, its design's
/// item, 1 while a tattoo is held, the tattoo before and after and `extra` (the attempt's roll), then `TattooChanged`
/// when it changed.
fn set(ctx: &mut Ctx<'_>, player: PlayerKey, index: usize, after: Option<Tattoo>, source: &str, extra: &str) {
    let view = ctx.view::<Reads>();
    let now = ctx.now();
    let Some(p) = ctx.player_mut(player) else { return };
    let before = p.items().tattoos().get(index).copied().flatten();
    let design = after
        .or(before)
        .and_then(|tattoo| view.tattoo_of_skill(tattoo.skill))
        .map_or(ItemVnum::new(0), |design| design.item);
    let mut detail = String::new();
    let _ = write!(detail, "{{\"slot\":{index},\"before\":");
    json(&mut detail, before);
    detail.push_str(",\"after\":");
    json(&mut detail, after);
    detail.push_str(extra);
    detail.push('}');
    p.items_mut().set_tattoo(index, after);
    p.items_mut().log(ItemEvent {
        at: now,
        kind: ItemEventKind::Tattoo,
        item: None,
        vnum: design,
        amount: u16::from(after.is_some()),
        source: source.into(),
        detail: Some(detail.into_boxed_str()),
    });
    if before != after {
        ctx.emit(Event::TattooChanged { player });
    }
}

fn json(out: &mut String, tattoo: Option<Tattoo>) {
    match tattoo {
        Some(t) => {
            let _ = write!(out, "{{\"skill\":{},\"level\":{}}}", t.skill.get(), t.level);
        }
        None => out.push_str("null"),
    }
}

/// `up_gr 81 <pocket> <slot>`: learn a tattoo from the book at that place. Refused before anything is spent: no
/// design for the book, transformed, as many tattoos as `[learn] most` (at most two), a skill of the book held already,
/// the materials and gold. Then the gold, materials and the book are spent and one of the book's skills drawn, at
/// level 0 in the first free slot.
///
/// Draws (D143): the skill.
///
/// Source: reference server, the add tattoo event handler.
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal.
pub fn learn(ctx: &mut Ctx<'_>, player: PlayerKey, packet: &UpgradeRequest) -> Result<(), PacketError> {
    let Some(at) = place(packet.pocket, packet.slot) else {
        return refused(ctx, player);
    };
    let view = ctx.view::<Reads>();
    let costs = view.tattoos().costs();
    let Some(book) = ctx.player(player).and_then(|p| p.items().get(at)).map(|item| item.vnum) else {
        return refused(ctx, player);
    };
    let Some(design) = view.tattoo(book) else {
        return refused(ctx, player);
    };
    // A skill the content no longer has is not drawn (inert, D67); a book with none left teaches nothing.
    let known = design
        .skills
        .iter()
        .filter(|&&skill| view.skill(skill).is_some())
        .count();
    let Some((held, transformed)) = tattoos(ctx, player) else {
        return refused(ctx, player);
    };
    if transformed {
        return refused(ctx, player);
    }
    let most = usize::from(costs.learn.most).min(TATTOO_SLOTS);
    let count = held.iter().flatten().count();
    let free = held.iter().position(Option::is_none);
    let (Some(index), true) = (free, count < most) else {
        refuse::middle(ctx, player, text::FULL);
        return refused(ctx, player);
    };
    if held
        .iter()
        .flatten()
        .any(|tattoo| design.skills.contains(&tattoo.skill))
        || known == 0
    {
        return refused(ctx, player);
    }
    let mut cost = Cost::gold(u64::from(costs.learn.gold));
    cost.add_materials(&costs.learn.materials, |_| 100);
    cost.add(book, 1);
    if let Err(missing) = cost.check(ctx, player) {
        attempt::missing(ctx, player, missing);
        return Err(PacketError::NotNow);
    }

    cost.spend(ctx, player, LEARN_SOURCE);
    let pick = attempt::draw(ctx, player, u32::try_from(known).unwrap_or(1));
    let Some(&skill) = design
        .skills
        .iter()
        .filter(|&&skill| view.skill(skill).is_some())
        .nth(pick as usize)
    else {
        return Ok(());
    };
    let mut extra = String::new();
    let _ = write!(extra, ",\"book\":{},\"pick\":{pick}", book.get());
    set(
        ctx,
        player,
        index,
        Some(Tattoo { skill, level: 0 }),
        LEARN_SOURCE,
        &extra,
    );
    let line = text::added(skill_name(view, skill));
    let mut answer = Answer::new(ctx, player);
    answer.effect(SUCCESS_EFFECT);
    answer.say(ChatColor::GREEN, &line);
    answer.end(ShopEnd::NPC);
    Ok(())
}

/// `up_gr 82 <mode> <skill>` and `up_gr 85 <mode> <skill>`: mode 2 removes the tattoo of that skill ([`remove`]);
/// otherwise its upgrade, protected for type 85 (the protection scroll). Refused before anything is spent: no tattoo of
/// that skill, transformed, the protection scroll not held, at +9, no step for its level, the materials and gold. Gold,
/// materials and the scroll are always spent; a downgrade lowers the level by one unless protected or at 0; a tattoo is
/// never deleted.
///
/// Draws (D143): the outcome.
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal.
pub fn request(ctx: &mut Ctx<'_>, player: PlayerKey, packet: &UpgradeRequest) -> Result<(), PacketError> {
    let skill = u16::try_from(packet.slot).map(SkillVnum::new).ok();
    let Some((held, transformed)) = tattoos(ctx, player) else {
        return refused(ctx, player);
    };
    let Some((index, tattoo)) = skill.and_then(|skill| {
        held.iter()
            .enumerate()
            .find_map(|(index, t)| t.filter(|t| t.skill == skill).map(|t| (index, t)))
    }) else {
        return refused(ctx, player);
    };
    if packet.pocket == 2 {
        return remove(ctx, player, index, tattoo, transformed);
    }
    let protected = packet.kind == upgrade_type::TATTOO_PROTECTED;
    if transformed || (!protected && packet.pocket != 1) {
        return refused(ctx, player);
    }
    let view = ctx.view::<Reads>();
    let costs = view.tattoos().costs();
    let scroll = ItemVnum::new(if protected { costs.change.protection } else { 0 });
    if protected
        && (scroll.get() == 0
            || ctx
                .player(player)
                .is_none_or(|p| attempt::carried(p.items(), scroll) == 0))
    {
        return refused(ctx, player);
    }
    if tattoo.level >= Tattoo::MAX_LEVEL {
        return refused(ctx, player);
    }
    let Some(step) = costs.step(tattoo.level) else {
        return refused(ctx, player);
    };
    let mut cost = Cost::gold(u64::from(step.gold));
    cost.add_materials(&step.materials, |_| 100);
    cost.add(scroll, 1);
    if let Err(missing) = cost.check(ctx, player) {
        attempt::missing(ctx, player, missing);
        return Err(PacketError::NotNow);
    }
    let (fail, downgrade) = (step.fail, step.downgrade);

    cost.spend(ctx, player, SOURCE);
    let roll = attempt::roll(ctx, player);
    let outcome = Outcome::of(roll, fail, downgrade);
    let level = match outcome {
        Outcome::Success => tattoo.level + 1,
        Outcome::Downgrade if !protected => tattoo.level.saturating_sub(1),
        Outcome::Downgrade | Outcome::Fail => tattoo.level,
    };
    let mut extra = String::new();
    let _ = write!(
        extra,
        ",\"roll\":{},\"of\":{RATE_UNIT},\"outcome\":\"{}\",\"protected\":{protected}",
        roll.value(),
        outcome.name()
    );
    let after = Tattoo { level, ..tattoo };
    set(ctx, player, index, Some(after), SOURCE, &extra);
    let name = skill_name(view, tattoo.skill);
    let shout = (outcome == Outcome::Success && level >= SHOUT_AT).then(|| {
        let who = ctx.player(player).map_or("", |p| &*p.name);
        messages::upgraded(who, name, level)
    });
    let mut answer = Answer::new(ctx, player);
    match outcome {
        Outcome::Success => {
            answer.effect(SUCCESS_EFFECT);
            answer.say(ChatColor::GREEN, &text::upgraded(name, level));
            answer.middle(&text::upgraded(name, level));
        }
        Outcome::Fail => {
            answer.effect(FAIL_EFFECT);
            answer.both(ChatColor::RED, text::FAILED);
        }
        Outcome::Downgrade => {
            answer.effect(FAIL_EFFECT);
            // At level 0 without the scroll nothing is lost and nothing protected it: the plain failure (council
            // P7B U17; the reference says the scroll protected it).
            answer.both(
                ChatColor::RED,
                match (protected, tattoo.level) {
                    (true, _) => text::DOWNGRADE_PROTECTED,
                    (false, 0) => text::FAILED,
                    (false, _) => text::DOWNGRADE,
                },
            );
        }
    }
    if let Some(shout) = shout {
        answer.shout(&shout);
    }
    answer.end(if protected { ShopEnd::ITEM } else { ShopEnd::NPC });
    Ok(())
}

/// Removes tattoo slot `index` with the remover: not transformed, the remover held; the remover is spent.
///
/// Source: reference server, the remove tattoo event handler (the remover, the skill removed, the modal).
fn remove(
    ctx: &mut Ctx<'_>,
    player: PlayerKey,
    index: usize,
    tattoo: Tattoo,
    transformed: bool,
) -> Result<(), PacketError> {
    if transformed {
        return refused(ctx, player);
    }
    let view = ctx.view::<Reads>();
    let remover = ItemVnum::new(view.tattoos().costs().change.remover);
    if remover.get() == 0 {
        return refused(ctx, player);
    }
    let mut cost = Cost::gold(0);
    cost.add(remover, 1);
    if let Err(missing) = cost.check(ctx, player) {
        // Not the reference's "not enough space" for a missing remover.
        attempt::missing(ctx, player, missing);
        return Err(PacketError::NotNow);
    }
    cost.spend(ctx, player, REMOVE_SOURCE);
    set(ctx, player, index, None, REMOVE_SOURCE, "");
    let line = text::removed(skill_name(view, tattoo.skill));
    let mut answer = Answer::new(ctx, player);
    answer.hold().send(&Modal {
        kind: 1,
        message: packets::chat::ChatText::new(&line),
    });
    answer.end(ShopEnd::NPC);
    Ok(())
}

/// `tchange <kind> <skill> [<target>]`: change a tattoo's pattern, keeping its level. Kind 1: to the target, another
/// skill of the same design the player does not have, with a change scroll; kind 2: to another skill of its design
/// drawn at random, with a random change scroll (checked before anything is spent: not the reference's tattoo removed
/// before it finds there is nothing to draw); kind 0: to a skill drawn among the designs of the target cast, which no
/// held tattoo has, with a crystal of `[change] crystals` (only the content's tattoo skills are drawn, before anything
/// is spent: not the reference's draw among every skill of the cast, refused after the draw when it is no tattoo). The
/// first item of the list held is spent (the limited copies are listed first).
///
/// Draws (D143): kinds 2 and 0, the skill.
///
/// Source: reference server, the tattoo change packet handler.
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `tchange`; [`PacketError::NotNow`] for a refusal.
pub fn change(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: TattooChange = game_api::decode(line)?;
    if !gate_open(ctx, player, Gate::Item) || busy(ctx, player) {
        return Err(PacketError::NotNow);
    }
    let Some((held, transformed)) = tattoos(ctx, player) else {
        return Err(PacketError::NotNow);
    };
    if transformed {
        return refused(ctx, player);
    }
    let skill = SkillVnum::new(packet.skill);
    let Some((index, tattoo)) = held
        .iter()
        .enumerate()
        .find_map(|(index, t)| t.filter(|t| t.skill == skill).map(|t| (index, t)))
    else {
        return Err(PacketError::NotNow);
    };
    let view = ctx.view::<Reads>();
    let Some(design) = view.tattoo_of_skill(skill) else {
        return Err(PacketError::NotNow);
    };
    let change = &view.tattoos().costs().change;
    // Every skill a design names is in the same version (the content refuses a design naming a skill it does not
    // have, and no reader pins the designs): a change cannot go to a removed skill.
    let others = || design.skills.iter().copied().filter(|&other| other != skill);
    // The skills of the designs of another cast (`tchange 0`): every one a tattoo skill of the content.
    let cast_skills = |cast: u16| {
        view.tattoos()
            .designs()
            .iter()
            .filter(move |design| design.cast == cast)
            .flat_map(|design| design.skills.iter().copied())
    };
    let (list, target) = match packet.kind {
        TattooChange::SELECT => {
            let Some(target) = packet.target.map(SkillVnum::new) else {
                return Err(PacketError::NotNow);
            };
            if !others().any(|other| other == target) {
                return Err(PacketError::NotNow);
            }
            (&change.scrolls, Target::Chosen(target))
        }
        TattooChange::RANDOM if others().next().is_some() => (&change.random_scrolls, Target::Design),
        TattooChange::PATTERN => {
            let Some(cast) = packet.target else {
                return Err(PacketError::NotNow);
            };
            // A tattoo of that cast is held already (this one or the other): refused, as the reference.
            let held_cast = held.iter().flatten().any(|held| {
                view.tattoo_of_skill(held.skill)
                    .is_some_and(|design| design.cast == cast)
            });
            if held_cast || cast_skills(cast).next().is_none() {
                return Err(PacketError::NotNow);
            }
            (&change.crystals, Target::Cast(cast))
        }
        _ => return Err(PacketError::NotNow),
    };
    let Some(scroll) = ctx.player(player).and_then(|p| {
        list.iter()
            .map(|&item| ItemVnum::new(item))
            .find(|&item| item.get() != 0 && attempt::carried(p.items(), item) > 0)
    }) else {
        return Err(PacketError::NotNow);
    };
    let mut cost = Cost::gold(0);
    cost.add(scroll, 1);
    cost.spend(ctx, player, CHANGE_SOURCE);
    let new = match target {
        Target::Chosen(target) => target,
        Target::Design => {
            let count = u32::try_from(others().count()).unwrap_or(1);
            let pick = attempt::draw(ctx, player, count);
            others().nth(pick as usize).unwrap_or(skill)
        }
        Target::Cast(cast) => {
            let count = u32::try_from(cast_skills(cast).count()).unwrap_or(1);
            let pick = attempt::draw(ctx, player, count);
            cast_skills(cast).nth(pick as usize).unwrap_or(skill)
        }
    };
    set(
        ctx,
        player,
        index,
        Some(Tattoo { skill: new, ..tattoo }),
        CHANGE_SOURCE,
        "",
    );
    let line = text::switched(skill_name(view, new));
    let mut answer = Answer::new(ctx, player);
    answer.effect(SUCCESS_EFFECT);
    answer.say(ChatColor::GREEN, &line);
    answer.hold().send(&ShopEnd::PLAYER);
    Ok(())
}

/// The skill a change goes to.
#[derive(Clone, Copy)]
enum Target {
    /// `tchange 1`: the chosen skill of the design.
    Chosen(SkillVnum),
    /// `tchange 2`: another skill of the design, drawn.
    Design,
    /// `tchange 0`: a skill of the designs of this cast, drawn.
    Cast(u16),
}

fn refused(ctx: &mut Ctx<'_>, player: PlayerKey) -> Result<(), PacketError> {
    refuse::end_dancing(ctx, player);
    Err(PacketError::NotNow)
}

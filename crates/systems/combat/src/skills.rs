//! The learned skills and the quick bar (`docs/spec/combat/skills.md` §1, §2): `ski`, `qslot`, `qset`.

use crate::Reads;
use content::{SkillDef, SkillKind, SkillTarget, View};
use game_api::items::TATTOO_SLOTS;
use game_api::{Ctx, Event, PacketError, Player, PlayerKey, QUICK_BARS, QUICK_SLOTS, QuickEntry};
use ids::{Class, SkillVnum};
use packets::combat::{
    QuickBar, QuickCell, QuickCells, QuickSet, QuickSetCell, QuickSetKind, QuickSlot, SkillEntries, SkillList,
};
use std::borrow::Cow;

/// The two base skills `ski` names first for a class: the basic attack and the second base skill.
///
/// Source: reference server, the skill list generator (`200 + 20 × class` and `201 + 20 × class`; a martial artist's
/// are 1525 and 1529).
#[must_use]
pub const fn base_skills(class: Class) -> (u16, u16) {
    match class {
        Class::MartialArtist => (1525, 1529),
        other => {
            let code = other.code() as u16;
            (200 + 20 * code, 201 + 20 * code)
        }
    }
}

/// The skills a class change gives: the class's two base skills and a third (its "catch" skill; a martial artist's
/// 1565).
///
/// Source: reference server, the class change (`200 + 20 × class`, `201 + 20 × class`, then 209, 235, 236 or 237 for
/// an adventurer, swordsman, archer or mage; a martial artist 1525, 1529 and 1565).
#[must_use]
pub const fn class_change_skills(class: Class) -> [u16; 3] {
    let (base, base_2) = base_skills(class);
    let third = match class {
        Class::Adventurer => 209,
        Class::Swordsman => 235,
        Class::Archer => 236,
        Class::Mage => 237,
        Class::MartialArtist => 1565,
    };
    [base, base_2, third]
}

/// Whether a learned passive skill stays through a change to `class`: its level needed for the class is above 0 (one
/// needed by no class of the three, by its adventurer level). A martial artist keeps none.
///
/// Source: reference server, the class change (a passive skill whose minimum level for the new class is 0 is removed;
/// the martial artist has no minimum of its own).
#[must_use]
pub fn passive_stays(def: &SkillDef, class: Class) -> bool {
    let levels = def.class_levels.unwrap_or_default();
    let needed = if levels.swordsman == 0 && levels.archer == 0 && levels.mage == 0 {
        levels.adventurer
    } else {
        match class {
            Class::Adventurer => levels.adventurer,
            Class::Swordsman => levels.swordsman,
            Class::Archer => levels.archer,
            Class::Mage => levels.mage,
            Class::MartialArtist => 0,
        }
    };
    needed > 0
}

/// On `ClassChanged`: every learned skill is forgotten but the passive ones the new class keeps
/// ([`passive_stays`]), the class's [`class_change_skills`] are learned, the quick bar of its own form (morph 0) is
/// emptied; `ski`, `SkillsChanged` and `qslot` follow.
///
/// Source: reference server, the class change (the skills cleared, the passive skills filtered, the three skills
/// added, the quick list entries of morph 0 removed, the skill list and quick list refreshed).
pub fn on_class_changed(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::ClassChanged { player } = *event else {
        return;
    };
    let view = ctx.view::<Reads>();
    let Some(p) = ctx.player(player) else {
        return;
    };
    let class = p.appearance.class;
    // A game master's command, not a hot path: the short lists are copied.
    let forgotten: Vec<SkillVnum> = p
        .progress()
        .skills()
        .iter()
        .copied()
        .filter(|&skill| {
            view.skill(skill)
                .is_none_or(|def| def.kind != SkillKind::Passive || !passive_stays(def, class))
        })
        .collect();
    let emptied: Vec<(u8, u8)> = p
        .progress()
        .quick_of(0)
        .iter()
        .map(|entry| (entry.bar, entry.slot))
        .collect();
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    let progress = p.progress_mut();
    for skill in forgotten {
        progress.forget(skill);
    }
    for skill in class_change_skills(class) {
        progress.learn(SkillVnum::new(skill));
    }
    for (bar, slot) in emptied {
        progress.clear_quick(0, bar, slot);
    }
    changed(ctx, player);
    send_quick_bars(ctx, player);
}

/// The skill `player` uses for `cast_id` (`u_s`, `u_as`: `on_cell`), and its definition: transformed, among its card's
/// skills (D111); else among its learned skills and its class's two base skills, always known (plan D89: a row saved
/// before skills were saved has none learned); in both states then among its tattoos' skills. Never a passive skill;
/// a skill aimed at a cell for `u_as` only. One search through a small list, the same for both states: nothing is
/// allocated.
///
/// Source: reference server, the skill handler (the skill of that cast ID among the character's skills: the card's
/// while transformed, else its own, then its tattoos' in both states); the owner's play test 6 (2026-12-06: a tattoo
/// on the quick bar, `u_s 40 1 3`, was refused).
#[must_use]
pub fn usable<'c>(
    view: View<'c, Reads>,
    player: &Player,
    cast_id: u16,
    on_cell: bool,
) -> Option<(SkillVnum, &'c SkillDef)> {
    let fits = |skill: SkillVnum| {
        let def = view.skill(skill)?;
        let usable = def.cast_id == cast_id
            && def.kind != SkillKind::Passive
            && (def.target == SkillTarget::NonTarget) == on_cell;
        usable.then_some((skill, def))
    };
    let tattoos = player.items().tattoos();
    let tattoo = || tattoos.iter().flatten().find_map(|tattoo| fits(tattoo.skill));
    if let Some(t) = player.specialist.as_deref() {
        return t.skills.iter().find_map(fits).or_else(tattoo);
    }
    let (base, base_2) = base_skills(player.appearance.class);
    let base = [SkillVnum::new(base), SkillVnum::new(base_2)];
    player
        .progress()
        .skills()
        .iter()
        .chain(&base)
        .find_map(|&skill| fits(skill))
        .or_else(tattoo)
}

/// The most skills `ski` lists (the active ones, learned or a card's, then the learned passive ones). The full content
/// has 132 passive skills and a card at most 24 (`CARD_SKILLS`): a character knowing every passive skill and its
/// class's active ones stays far below it.
///
/// Source: the owner's play test 6 (2026-12-06): a game master knowing 129 passive skills lost its card's skills (and
/// untransformed its active ones) to the former cap of 128.
pub const SKI_ENTRIES: usize = 512;

/// World entry slot "skill list", and after every change of skills or tattoos: `ski`.
///
/// Source: reference server, the skill list generator: the base skills, each tattoo as `<skill>|<level>`, then the
/// learned skills by cast ID, the passive ones after them. A learned skill the content no longer has is left out.
/// Transformed (D111): the card's first skill (its basic attack) twice as the base skills, then the tattoos, the
/// card's skills by cast ID and the learned passive skills.
pub fn send_skill_list(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let view = ctx.view::<Reads>();
    let Some(p) = ctx.player(player) else {
        return;
    };
    let card = p.specialist.as_deref().map(|t| t.skills).filter(|set| !set.is_empty());
    let (base, base_2) = match card.as_ref().and_then(|set| set.iter().next()) {
        Some(first) => (first.get(), first.get()),
        None => base_skills(p.appearance.class),
    };
    // On the stack: `ski` is sent at every transformation and turning back (`transform_allocations`). The active
    // skills are written first, so a list longer than [`SKI_ENTRIES`] could only lose passive ones.
    let mut tattoos = [(0u16, 0u8); TATTOO_SLOTS];
    let mut tattoo_count = 0;
    for (slot, tattoo) in tattoos.iter_mut().zip(p.items().tattoos().iter().flatten()) {
        *slot = (tattoo.skill.get(), tattoo.level);
        tattoo_count += 1;
    }
    let passive = |skill: SkillVnum| view.skill(skill).map(|def| def.kind == SkillKind::Passive);
    // The active ones, (cast ID, number): transformed the card's, else the learned ones.
    let mut actives = [(0u16, 0u16); SKI_ENTRIES];
    let mut active_count = 0;
    let own = p
        .progress()
        .skills()
        .iter()
        .copied()
        .filter(|_| card.is_none())
        .filter(|&skill| passive(skill) == Some(false));
    let listed = card.iter().flat_map(|set| set.iter()).chain(own);
    for (slot, skill) in actives
        .iter_mut()
        .zip(listed.filter_map(|skill| Some((view.skill(skill)?.cast_id, skill.get()))))
    {
        *slot = skill;
        active_count += 1;
    }
    let actives = actives.get_mut(..active_count).unwrap_or_default();
    actives.sort_unstable();
    // Then the learned passive ones, by number (the learned skills are kept sorted).
    let passives = p
        .progress()
        .skills()
        .iter()
        .copied()
        .filter(|&skill| passive(skill) == Some(true));
    let mut skills = [0u16; SKI_ENTRIES];
    let mut count = 0;
    let all = actives
        .iter()
        .map(|&(_, skill)| skill)
        .chain(passives.map(SkillVnum::get));
    for (slot, skill) in skills.iter_mut().zip(all) {
        *slot = skill;
        count += 1;
    }
    let tattoos = tattoos.get(..tattoo_count).unwrap_or_default();
    let skills = skills.get(..count).unwrap_or_default();
    let entries = (!tattoos.is_empty() || !skills.is_empty()).then_some(SkillEntries {
        tattoos: Cow::Borrowed(tattoos),
        skills: Cow::Borrowed(skills),
    });
    ctx.send(
        player,
        &SkillList {
            unknown: 0,
            base,
            base_2,
            entries,
        },
    );
}

/// On `TattooChanged`: `ski` again (the skill window draws the tattoos from it).
pub fn on_tattoo_changed(ctx: &mut Ctx<'_>, event: &Event) {
    if let Event::TattooChanged { player } = *event {
        send_skill_list(ctx, player);
    }
}

/// Learns `skill`; whether it was new. `ski` follows and `SkillsChanged` (the sheet's passive source).
pub fn learn(ctx: &mut Ctx<'_>, player: PlayerKey, skill: SkillVnum) -> bool {
    let learned = ctx.player_mut(player).is_some_and(|p| p.progress_mut().learn(skill));
    if learned {
        changed(ctx, player);
    }
    learned
}

/// Forgets `skill`; whether it was known. `ski` follows and `SkillsChanged`; the quick bar keeps what it holds (the
/// client draws a slot of a skill it does not know as empty, and `u_s` refuses it).
pub fn forget(ctx: &mut Ctx<'_>, player: PlayerKey, skill: SkillVnum) -> bool {
    let forgotten = ctx.player_mut(player).is_some_and(|p| p.progress_mut().forget(skill));
    if forgotten {
        changed(ctx, player);
    }
    forgotten
}

/// On `SkillsTaught` (another system learned or forgot skills: the skill shop): [`changed`].
pub fn on_taught(ctx: &mut Ctx<'_>, event: &Event) {
    if let Event::SkillsTaught { player } = *event {
        changed(ctx, player);
    }
}

/// The skills changed: `ski` and `SkillsChanged`.
pub fn changed(ctx: &mut Ctx<'_>, player: PlayerKey) {
    send_skill_list(ctx, player);
    ctx.emit(Event::SkillsChanged { player });
}

/// World entry slot "quick list": `qslot` for each bar, its 30 slots.
///
/// Source: reference server, the quick list generator (`qslot <bar>` and 30 `<kind>.<group>.<value>`, an empty slot
/// `0.-1.-1`; bars 0 and 1).
pub fn send_quick_bars(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(morph) = ctx.player(player).map(game_api::Player::quick_morph) else {
        return;
    };
    send_quick_bars_of(ctx, player, morph);
}

/// [`send_quick_bars`] with the bars kept for `morph` (a reload's new morph, before the transformation takes it).
pub fn send_quick_bars_of(ctx: &mut Ctx<'_>, player: PlayerKey, morph: u16) {
    for bar in 0..QUICK_BARS {
        let Some(p) = ctx.player(player) else {
            return;
        };
        let mut cells = QuickCells::default();
        for entry in p.progress().quick_of(morph).iter().filter(|entry| entry.bar == bar) {
            if let Some(cell) = cells.0.get_mut(usize::from(entry.slot)) {
                *cell = QuickCell {
                    kind: entry.kind,
                    group: entry.group,
                    value: entry.value,
                };
            }
        }
        ctx.send(player, &QuickBar { bar, cells });
    }
}

/// `qset <kind> <bar> <slot> [<group> <value>]`: puts an item or a skill on a slot (`qset` back with it), swaps two
/// slots of a bar (`value` is the slot moved from, `group` is not read; `qset` back for both, an empty one when the target was empty),
/// or empties a slot (`qset` back, empty). The slot is not checked against the inventory or the skills: the client
/// draws what it set, and a use goes through `u_s` or the item's own packet, which check.
///
/// Source: reference server, the quick list handler and its add, swap and remove events.
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `qset`; [`PacketError::NotNow`] for a bar or slot out of range,
/// an add without its group and value, a swap from an empty slot or a removal of an empty one.
pub fn quick_set(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: QuickSet = game_api::decode(line)?;
    let in_range = |bar: u8, slot: u8| bar < QUICK_BARS && slot < QUICK_SLOTS;
    if !in_range(packet.bar, packet.slot) {
        return Err(PacketError::NotNow);
    }
    let (bar, slot) = (packet.bar, packet.slot);
    // The bars of the card it is transformed with, or its own (D111).
    let morph = ctx.player(player).ok_or(PacketError::NotNow)?.quick_morph();
    match packet.kind {
        QuickSetKind::Item | QuickSetKind::Skill => {
            let (Some(group), Some(value)) = (packet.group, packet.value) else {
                return Err(PacketError::NotNow);
            };
            let entry = QuickEntry {
                morph,
                bar,
                slot,
                kind: u8::from(packet.kind == QuickSetKind::Skill),
                group,
                value,
            };
            ctx.player_mut(player)
                .ok_or(PacketError::NotNow)?
                .progress_mut()
                .set_quick(entry);
            send_slot(ctx, player, bar, slot, Some(entry));
        }
        QuickSetKind::Swap => {
            let from = packet
                .value
                .and_then(|value| u8::try_from(value).ok())
                .filter(|&from| in_range(bar, from))
                .ok_or(PacketError::NotNow)?;
            let progress = ctx.player_mut(player).ok_or(PacketError::NotNow)?.progress_mut();
            let moved = progress.clear_quick(morph, bar, from).ok_or(PacketError::NotNow)?;
            let there = progress.clear_quick(morph, bar, slot);
            progress.set_quick(QuickEntry { slot, ..moved });
            let back = there.map(|entry| QuickEntry { slot: from, ..entry });
            if let Some(back) = back {
                progress.set_quick(back);
            }
            send_slot(ctx, player, bar, from, back);
            send_slot(ctx, player, bar, slot, Some(QuickEntry { slot, ..moved }));
        }
        QuickSetKind::Remove => {
            ctx.player_mut(player)
                .ok_or(PacketError::NotNow)?
                .progress_mut()
                .clear_quick(morph, bar, slot)
                .ok_or(PacketError::NotNow)?;
            send_slot(ctx, player, bar, slot, None);
        }
    }
    Ok(())
}

/// `qset <bar> <slot> <kind>.<group>.<value>.0` for one slot, `0.-1.-1.0` when empty.
fn send_slot(ctx: &mut Ctx<'_>, player: PlayerKey, bar: u8, slot: u8, entry: Option<QuickEntry>) {
    let cell = entry.map_or(
        QuickSetCell {
            kind: 0,
            group: -1,
            value: -1,
            unknown: 0,
        },
        |entry| QuickSetCell {
            kind: entry.kind,
            group: entry.group,
            value: entry.value,
            unknown: 0,
        },
    );
    ctx.send(player, &QuickSlot { bar, slot, cell });
}

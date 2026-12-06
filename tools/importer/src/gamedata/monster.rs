//! `monster.dat` rows to `[[monster]]` documents (`docs/spec/content/import.md` §7). Source: the reference server's
//! monster reader (its monster codec and adapter).

use super::block::Block;
use super::slots::{self, Slot, Stored};
use crate::dat::{DataError, Notes, Take};
use content::{
    AddedDefence, AttackKind, Crit, DropDoc, Element, ElementDoc, MonsterAttack, MonsterDefence, MonsterDoc,
    MonsterEffectDoc, MonsterSkillDoc, Race, Resistances,
};
use std::collections::BTreeMap;

/// The file.
pub const FILE: &str = "monster.dat";

/// The unit of a drop slot's chance: the reference server rolls the client's chances out of 100,000.
pub const DROP_CHANCE_IN: u32 = 100_000;
/// The drop slots of `ITEM`.
pub const DROP_SLOTS: usize = 20;

/// A monster's document from its block, and its drop list (`ITEM`); `items` says whether the client has an item.
///
/// # Errors
///
/// A row that is missing or not numbers.
pub fn monster(
    mut block: Block<'_>,
    notes: &mut Notes,
    items: &dyn Fn(u32) -> bool,
) -> Result<(MonsterDoc, Vec<DropDoc>), DataError> {
    let start = block.line();
    let mut vnum = block.take("VNUM")?;
    let id = vnum.get(0);
    let id = u32::try_from(id).map_err(|_| block.error(start, format!("monster number {id}")))?;
    let Some((name, _)) = block.key("NAME") else {
        return Err(block.error(start, format!("monster {id} has no name key")));
    };
    let mut rows: BTreeMap<&str, Take> = BTreeMap::new();
    for key in [
        "LEVEL", "RACE", "ATTRIB", "HP/MP", "EXP", "PREATT", "SETTING", "ETC", "PETINFO", "EFF", "ZSKILL", "WINFO",
        "WEAPON", "AINFO", "ARMOR", "SKILL", "BASIC", "CARD", "MODE", "ITEM",
    ] {
        rows.insert(key, block.take(key)?);
    }
    let mut row = |key: &str| rows.remove(key).unwrap_or_else(|| Take::of(key, Vec::new()));
    let (mut level, mut race, mut attrib, mut hp_mp, mut exp) =
        (row("LEVEL"), row("RACE"), row("ATTRIB"), row("HP/MP"), row("EXP"));
    let (mut preatt, mut setting, mut etc, mut petinfo, mut eff) =
        (row("PREATT"), row("SETTING"), row("ETC"), row("PETINFO"), row("EFF"));
    let (mut zskill, mut winfo, mut weapon, mut ainfo, mut armor) =
        (row("ZSKILL"), row("WINFO"), row("WEAPON"), row("AINFO"), row("ARMOR"));
    let (mut skill, mut basic, mut card, mut mode) = (row("SKILL"), row("BASIC"), row("CARD"), row("MODE"));
    let mut item = row("ITEM");
    let drops = drops(&mut item, items);
    let race_code: u8 = race.int(0);
    let race_sub: u8 = race.int(1);
    let element = element(&mut attrib);
    let resistances = Resistances {
        fire: attrib.int(2),
        water: attrib.int(3),
        light: attrib.int(4),
        dark: attrib.int(5),
    };
    let mut ai = BTreeMap::new();
    // PREATT: hostility, group attack, notice range, speed (a field), respawn time.
    name_value(&mut ai, "hostility", preatt.get(0));
    name_value(&mut ai, "group_attack", preatt.get(1));
    name_value(&mut ai, "notice_range", preatt.get(2));
    name_value(&mut ai, "respawn_time", preatt.get(4));
    // SETTING: icon, spawned monster or colour, (item a race-8 collectable or teleporter needs), sprite and cell size.
    name_value(&mut ai, "icon", setting.get(0));
    name_value(&mut ai, "spawn_or_color", setting.get(1));
    if race_code == 8 && matches!(race_sub, 6 | 7) {
        name_value(&mut ai, "required_item", setting.get(2));
    }
    name_value(&mut ai, "sprite_size", setting.get(3));
    name_value(&mut ai, "cell_size", setting.get(4));
    // ETC: the behaviour bits, then flags: damage in percent, hit only by the last skill, drops to the inventory.
    name_value(&mut ai, "behaviour", etc.get(0));
    name_value(&mut ai, "percent_damage", etc.get(2));
    name_value(&mut ai, "last_skill_only", etc.get(3));
    name_value(&mut ai, "drops_to_inventory", etc.get(5));
    // PETINFO: race 8 collectables (tries, cooldown, amount, dance time) and teleporters (item, amount, consumed);
    // the others' HP, ranged-dodge and MP factors of the base-stat curves.
    match (race_code, race_sub) {
        (8, 7) => {
            name_value(&mut ai, "collect_tries", petinfo.get(0));
            name_value(&mut ai, "collect_cooldown", petinfo.get(1));
            name_value(&mut ai, "collect_amount", petinfo.get(2));
            name_value(&mut ai, "collect_dance_time", petinfo.get(3));
        }
        (8, 5) => {
            name_value(&mut ai, "teleport_item", petinfo.get(0));
            name_value(&mut ai, "teleport_amount", petinfo.get(1));
            name_value(&mut ai, "teleport_consumes", petinfo.get(2));
        }
        (8, _) => {}
        _ => {
            name_value(&mut ai, "hp_factor", petinfo.get(0));
            name_value(&mut ai, "ranged_dodge_factor", petinfo.get(1));
            name_value(&mut ai, "mp_factor", petinfo.get(2));
        }
    }
    // EFF: the effects shown on attack, always and on death.
    name_value(&mut ai, "attack_effect", eff.get(0));
    name_value(&mut ai, "permanent_effect", eff.get(1));
    name_value(&mut ai, "death_effect", eff.get(2));
    // ZSKILL: the basic attack's hit chance, cast time and dash speed (its kind, range and cooldown are fields).
    name_value(&mut ai, "basic_hit_chance", zskill.get(2));
    name_value(&mut ai, "basic_cast_time", zskill.get(3));
    name_value(&mut ai, "basic_dash_speed", zskill.get(5));
    // WINFO: the second value enters the attack formula (reference server: its weapon-info value).
    name_value(&mut ai, "weapon_info", winfo.get(1));
    // MODE after its five slots: trigger, limiter, HP threshold or item, range threshold, morph, least attack range,
    // hits required.
    for (at, name) in [
        "mode_trigger",
        "mode_limiter",
        "mode_threshold",
        "mode_range",
        "mode_morph",
        "min_attack_range",
        "hits_required",
    ]
    .into_iter()
    .enumerate()
    {
        name_value(&mut ai, name, mode.get(25 + at));
    }
    let attack = MonsterAttack {
        kind: match zskill.get(0) {
            0 => Some(AttackKind::Melee),
            1 => Some(AttackKind::Ranged),
            2 => Some(AttackKind::Magic),
            _ => {
                zskill.keep();
                None
            }
        },
        level: weapon.int(0),
        upgrade: winfo.int(2),
        damage: [weapon.int(2), weapon.int(3)],
        hit_rate: weapon.int(4),
        crit: Crit {
            chance: weapon.int(5),
            damage: weapon.int(6),
        },
        range: zskill.int(1),
        cooldown: zskill.int(4),
    };
    let defence = MonsterDefence {
        level: armor.int(0),
        upgrade: ainfo.int(1),
        added: AddedDefence {
            melee: armor.int(1),
            ranged: armor.int(2),
            magic: armor.int(3),
            dodge: armor.int(4),
        },
    };
    let skills = skills(&mut skill);
    let doc = MonsterDoc {
        id,
        name,
        level: level.int(0),
        race: Race {
            race: race_code,
            sub: race_sub,
        },
        element,
        resistances: (resistances != Resistances::default()).then_some(resistances),
        hp: hp_mp.int(0),
        mp: hp_mp.int(1),
        xp: exp.int(0),
        job_xp: exp.int(1),
        speed: preatt.int(3),
        attack,
        defence,
        skills,
        basic_effects: effects(&mut basic, 10),
        card_effects: effects(&mut card, 4),
        mode_effects: effects(&mut mode, 5),
        ai,
        unknown: BTreeMap::new(),
    };
    let mut doc = doc;
    for take in [
        vnum, level, race, attrib, hp_mp, exp, preatt, setting, etc, petinfo, eff, zskill, winfo, weapon, ainfo, armor,
        skill, basic, card, mode, item,
    ] {
        take.finish(&mut doc.unknown, notes);
    }
    block.finish(&mut doc.unknown, notes)?;
    Ok((doc, drops))
}

/// `ITEM`: 20 slots of (item, chance, amount), the monster's drop list (owner, 2026-12-06: the client's lists are the
/// monsters' drops), each chance in [`DROP_CHANCE_IN`]. A slot of item 0 or -1 holding nothing else is empty. A slot the
/// content cannot take (values in an empty slot, an item the client lacks, a chance outside 1 to the unit, an amount
/// below 1) is not written and keeps the row whole in `unknown.item`, so no value vanishes.
fn drops(row: &mut Take, items: &dyn Fn(u32) -> bool) -> Vec<DropDoc> {
    let mut drops = Vec::new();
    for slot in 0..DROP_SLOTS {
        let at = slot * 3;
        let (item, chance, amount) = (row.get(at), row.get(at + 1), row.get(at + 2));
        if matches!(item, 0 | -1) && chance == 0 && amount == 0 {
            continue;
        }
        let item = u32::try_from(item).ok().filter(|&item| item > 0 && items(item));
        let chance = u32::try_from(chance)
            .ok()
            .filter(|chance| (1..=DROP_CHANCE_IN).contains(chance));
        let amount = u32::try_from(amount).ok().filter(|&amount| amount > 0);
        match (item, chance, amount) {
            (Some(item), Some(chance), Some(amount)) => drops.push(DropDoc { item, chance, amount }),
            _ => row.keep(),
        }
    }
    drops
}

/// Names a value of the `ai` map; 0 is left out.
fn name_value(ai: &mut BTreeMap<String, i64>, name: &str, value: i64) {
    if value != 0 {
        ai.insert(name.to_owned(), value);
    }
}

/// `ATTRIB`'s element and rate.
fn element(attrib: &mut Take) -> Option<ElementDoc> {
    let element = match attrib.get(0) {
        0 => Element::Neutral,
        1 => Element::Fire,
        2 => Element::Water,
        3 => Element::Light,
        4 => Element::Shadow,
        _ => {
            attrib.keep();
            Element::Neutral
        }
    };
    let rate: u16 = attrib.int(1);
    (element != Element::Neutral || rate != 0).then_some(ElementDoc {
        element,
        rate,
        max_rate: 0,
    })
}

/// `SKILL`: five slots of (skill, chance, kind); the kind (basic attack, ignores the hit chance) has no field, so a row
/// with one is kept. A slot of skill 0 is empty; slots are written in order and a gap keeps the row.
fn skills(row: &mut Take) -> Vec<MonsterSkillDoc> {
    let mut skills = Vec::new();
    let mut canonical = Vec::with_capacity(15);
    for slot in 0..5 {
        let at = slot * 3;
        let (skill, chance, kind) = (row.get(at), row.get(at + 1), row.get(at + 2));
        if skill == 0 {
            continue;
        }
        let (Ok(skill), Ok(chance)) = (u16::try_from(skill), u16::try_from(chance)) else {
            row.keep();
            continue;
        };
        if kind != 0 {
            row.keep();
        }
        canonical.extend([i64::from(skill), i64::from(chance), kind]);
        skills.push(MonsterSkillDoc { skill, chance });
    }
    canonical.resize(15, 0);
    if (0..15).any(|at| row.peek(at) != canonical.get(at).copied().unwrap_or(0)) {
        row.keep();
    }
    skills
}

/// A row of `count` effect slots of (type, first, second, sub-type, cast), each written with its slot number.
fn effects(row: &mut Take, count: usize) -> Vec<MonsterEffectDoc> {
    let mut effects = Vec::new();
    for slot in 0..count {
        let at = slot * 5;
        let stored = Stored {
            kind: row.get(at),
            first: row.get(at + 1),
            second: row.get(at + 2),
            sub: row.get(at + 3),
            cast: row.get(at + 4),
        };
        match slots::convert(stored) {
            Slot::Empty => {}
            Slot::Effect { written, exact } => {
                if !exact {
                    row.keep();
                }
                effects.push(MonsterEffectDoc {
                    slot: u8::try_from(slot + 1).unwrap_or(u8::MAX),
                    bcard: written.bcard,
                    first: written.first,
                    second: written.second,
                    scale: written.scale,
                    second_scale: written.second_scale,
                    cast: written.cast,
                });
            }
            Slot::Unwritable => row.keep(),
        }
    }
    effects
}

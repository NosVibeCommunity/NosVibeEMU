//! `Skill.dat` rows to `[[skill]]` documents (`docs/spec/content/import.md` §6). Source: the reference server's skill
//! reader (its skill codec and adapter).

use super::block::Block;
use super::slots::{self, Slot, Stored};
use crate::dat::{DataError, Notes, Take, text_key};
use content::{
    Cell, ClassLevels, Combo, EffectDoc, Element, SkillAffects, SkillAttack, SkillDoc, SkillHit, SkillKind, SkillTarget,
};
use std::collections::BTreeMap;

/// The file.
pub const FILE: &str = "Skill.dat";

/// A skill's document from its block.
///
/// # Errors
///
/// A row that is missing or not numbers.
pub fn skill(mut block: Block<'_>, notes: &mut Notes) -> Result<SkillDoc, DataError> {
    let start = block.line();
    let mut vnum = block.take("VNUM")?;
    let id = vnum.get(0);
    let id = u16::try_from(id).map_err(|_| block.error(start, format!("skill number {id}")))?;
    let Some((name, _)) = block.key("NAME") else {
        return Err(block.error(start, format!("skill {id} has no name key")));
    };
    let mut kind_row = block.take("TYPE")?;
    let mut cost = block.take("COST")?;
    let mut level = block.take("LEVEL")?;
    let mut look = block.take("EFFECT")?;
    let mut target = block.take("TARGET")?;
    let mut data = block.take("DATA")?;
    let mut combo = block.take("FCOMBO")?;
    let mut cell = block.take("CELL")?;
    let mut lines = block.take("Z_DESC")?;
    // The five BASIC rows as one, each padded to the widest (at least the six positions a slot reads), so a position
    // past the sixth is kept too: `unknown.basic` when it holds anything but 0, its rows `width` values each.
    let rows = (0..5).map(|_| block.take("BASIC")).collect::<Result<Vec<_>, _>>()?;
    let width = rows.iter().map(Take::len).max().unwrap_or(0).max(BASIC_SLOT);
    let mut basic = Vec::with_capacity(5 * width);
    for row in &rows {
        basic.extend((0..width).map(|at| row.peek(at)));
    }
    let mut basic = Take::of("BASIC", basic);
    let kind = pick(
        &mut kind_row,
        0,
        &[
            SkillKind::Passive,
            SkillKind::Player,
            SkillKind::Upgrade,
            SkillKind::ActionOrEmote,
            SkillKind::Monster,
            SkillKind::Partner,
        ],
    );
    let mut doc = SkillDoc {
        id,
        name,
        description: Vec::new(),
        kind,
        cast_id: kind_row.int(1),
        class: kind_row.int(2),
        attack: pick(
            &mut kind_row,
            3,
            &[
                SkillAttack::Melee,
                SkillAttack::Ranged,
                SkillAttack::Magic,
                SkillAttack::Other,
                SkillAttack::Charge,
                SkillAttack::Dash,
            ],
        ),
        element: pick(
            &mut kind_row,
            5,
            &[
                Element::Neutral,
                Element::Fire,
                Element::Water,
                Element::Light,
                Element::Shadow,
            ],
        ),
        target: pick(
            &mut target,
            0,
            &[
                SkillTarget::Target,
                SkillTarget::User,
                SkillTarget::SelfOrTarget,
                SkillTarget::NonTarget,
            ],
        ),
        hit: pick(
            &mut target,
            1,
            &[
                SkillHit::TargetOnly,
                SkillHit::EnemiesInArea,
                SkillHit::AlliesInArea,
                SkillHit::SpecialArea,
                SkillHit::PlayerAndMates,
                SkillHit::SpecialZone,
            ],
        ),
        affects: pick(
            &mut target,
            4,
            &[
                SkillAffects::Enemies,
                SkillAffects::DebuffForEnemies,
                SkillAffects::BuffForAllies,
                SkillAffects::None,
            ],
        ),
        range: target.int(2),
        area: target.int(3),
        cast_time: data.int(4),
        cooldown: data.int(5),
        mp_cost: data.int(8),
        cp_cost: cost.int(0),
        price: cost.int(1),
        level: level.int(0),
        class_levels: None,
        secondary_weapon: false,
        upgrade_of: None,
        upgrade_type: data.int(1),
        passive_bonus: 0,
        dash_speed: data.int(9),
        special_cost: cost.int(2),
        icon: look.int(0),
        cast_effect: look.int(1),
        cast_animation: look.int(2),
        hit_effect: look.int(3),
        hit_animation: look.int(4),
        combos: Vec::new(),
        cells: Vec::new(),
        effects: Vec::new(),
        unknown: BTreeMap::new(),
    };
    doc.secondary_weapon = match kind_row.get(4) {
        0 => false,
        1 => true,
        _ => {
            kind_row.keep();
            false
        }
    };
    let class_levels = ClassLevels {
        adventurer: level.int(1),
        swordsman: level.int(2),
        archer: level.int(3),
        mage: level.int(4),
    };
    doc.class_levels = (class_levels != ClassLevels::default()).then_some(class_levels);
    // The first DATA value: an upgrade's base skill, a passive skill's bonus (reference server).
    match kind {
        SkillKind::Upgrade => {
            let base: u16 = data.int(0);
            doc.upgrade_of = Some(base);
        }
        SkillKind::Passive => doc.passive_bonus = data.int(0),
        _ => {}
    }
    combos(&mut doc, &mut combo);
    cells(&mut doc, &mut cell, &mut cost);
    doc.effects = effects(&mut basic, width);
    let count = lines.get(0);
    for &(_, text) in block.texts() {
        match text_key(text) {
            Some(key) => doc.description.push(key),
            None => lines.keep(),
        }
    }
    if usize::try_from(count).ok() != Some(doc.description.len()) {
        lines.keep();
    }
    let mut unknown = BTreeMap::new();
    for take in [
        vnum, kind_row, cost, level, look, target, data, combo, cell, lines, basic,
    ] {
        take.finish(&mut unknown, notes);
    }
    block.finish(&mut unknown, notes)?;
    doc.unknown = unknown;
    Ok(doc)
}

/// The value at a position as one of `codes` (by its code, from 0); another code keeps the row and gives the first.
fn pick<T: Copy>(row: &mut Take, at: usize, codes: &[T]) -> T {
    let code = row.get(at);
    match usize::try_from(code).ok().and_then(|code| codes.get(code)) {
        Some(&value) => value,
        None => {
            row.keep();
            codes[0]
        }
    }
}

/// `FCOMBO`: whether the skill uses combos, then five steps of (hit, animation, effect). The steps are written when the
/// flag is set, trailing empty steps left out.
fn combos(doc: &mut SkillDoc, row: &mut Take) {
    let uses = row.get(0);
    let mut steps: Vec<Combo> = (0..5)
        .map(|step| Combo {
            hit: row.int(1 + step * 3),
            animation: row.int(2 + step * 3),
            effect: row.int(3 + step * 3),
        })
        .collect();
    while steps.last().is_some_and(|step| *step == Combo::default()) {
        steps.pop();
    }
    match uses {
        1 => doc.combos = steps,
        0 if steps.is_empty() => {}
        _ => row.keep(),
    }
}

/// The 40 area cells: `CELL` holds the width, the height, cells 0–29 (x, y, flag) and one more value; `COST` cells
/// 30–39 after its three costs. Trailing empty cells are left out.
fn cells(doc: &mut SkillDoc, cell: &mut Take, cost: &mut Take) {
    let mut cells: Vec<Cell> = Vec::with_capacity(40);
    for index in 0..30 {
        let at = 2 + index * 3;
        cells.push(Cell {
            x: cell.int(at),
            y: cell.int(at + 1),
            flag: cell.int(at + 2),
        });
    }
    for index in 0..10 {
        let at = 3 + index * 3;
        cells.push(Cell {
            x: cost.int(at),
            y: cost.int(at + 1),
            flag: cost.int(at + 2),
        });
    }
    while cells.last().is_some_and(|last| *last == Cell::default()) {
        cells.pop();
    }
    doc.cells = cells;
}

/// The values of a `BASIC` row a slot reads: (slot, type, sub-type, first, second, cast).
const BASIC_SLOT: usize = 6;

/// The five `BASIC` rows, `width` values each: (slot, type, sub-type, first, second, cast) and what follows, kept when
/// not written exactly or when a position past the sixth holds anything.
fn effects(basic: &mut Take, width: usize) -> Vec<EffectDoc> {
    let mut effects = Vec::new();
    // A slot after an empty one: the list cannot say where it was.
    let mut gap = false;
    for slot in 0..5 {
        let at = slot * width;
        let number = basic.get(at);
        let stored = Stored {
            kind: basic.get(at + 1),
            sub: basic.get(at + 2),
            first: basic.get(at + 3),
            second: basic.get(at + 4),
            cast: basic.get(at + 5),
        };
        match slots::convert(stored) {
            Slot::Empty => gap = true,
            Slot::Effect { written, exact } => {
                if !exact {
                    basic.keep();
                }
                if gap {
                    basic.keep();
                }
                effects.push(EffectDoc {
                    bcard: written.bcard,
                    first: written.first,
                    second: written.second,
                    scale: written.scale,
                    second_scale: written.second_scale,
                    cast: written.cast,
                });
            }
            Slot::Unwritable => basic.keep(),
        }
        if usize::try_from(number).ok() != Some(slot) {
            basic.keep();
        }
    }
    effects
}

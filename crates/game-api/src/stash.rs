//! A whole item as one word of text (D164, `docs/spec/families/warehouse.md` §4): how an item travels through the
//! realm when it leaves its character for an escrow (the family warehouse) and comes back to another, on any
//! channel. The realm keeps the word without reading it ([`realm::family_msg::StashItem::data`]); the shard that
//! takes the item out reads it back, every value and line kept (lines version 3). The host converts the same word to
//! the warehouse's stored snapshot and back.
//!
//! The form is `realm::wire`'s: each value in a fixed order.

use content::{Element, ShellGrade};
use ids::{CellonOptionId, CharacterId, ItemInstanceId, ItemVnum, Rarity, RuneId, ShellOptionId, SkillVnum};
use realm::wire::{Tokens, Wire, of_word, to_word};
use rules::items::RarityBonus;
use world::items::{
    CellonLine, ItemInstance, Lines, PartnerProgress, PartnerSkill, Perfection, RuneLine, RuneLines, ShellLine,
    ShellLines, SpecialistProgress, WallTime,
};

/// `item` as one word.
#[must_use]
pub fn item_text(item: &ItemInstance) -> Box<str> {
    to_word(&Item(item.clone())).into_boxed_str()
}

/// An item as [`item_text`] writes it; `None` when it does not read.
#[must_use]
pub fn item_of_text(text: &str) -> Option<ItemInstance> {
    of_word::<Item>(text).map(|item| item.0)
}

/// The wrapper the text form is written for.
struct Item(ItemInstance);

fn put<T: Wire>(value: &T, out: &mut String) {
    value.put(out);
}

fn take<T: Wire>(tokens: &mut Tokens<'_>) -> Option<T> {
    T::take(tokens)
}

fn grade_code(grade: ShellGrade) -> u8 {
    ShellGrade::ALL
        .iter()
        .position(|&g| g == grade)
        .map_or(0, |at| u8::try_from(at).unwrap_or(0))
}

impl Wire for Item {
    fn put(&self, out: &mut String) {
        let item = &self.0;
        put(&item.id, out);
        put(&item.vnum.get(), out);
        put(&item.amount, out);
        put(&item.rarity.get(), out);
        put(&item.upgrade, out);
        let b = item.bonus;
        put(
            &[
                b.min_damage,
                b.max_damage,
                b.hit_rate,
                b.melee_defence,
                b.ranged_defence,
                b.magic_defence,
                b.dodge,
            ],
            out,
        );
        put(&item.bound, out);
        put(&item.expires_at.map(|at| at.0), out);
        match item.lines.as_deref() {
            None => put(&false, out),
            Some(lines) => {
                put(&true, out);
                put_lines(lines, out);
            }
        }
    }

    fn take(tokens: &mut Tokens<'_>) -> Option<Self> {
        let id: ItemInstanceId = take(tokens)?;
        let vnum = ItemVnum::new(take(tokens)?);
        let amount: u16 = take(tokens)?;
        let rarity = Rarity::new(take(tokens)?)?;
        let upgrade: u8 = take(tokens)?;
        let [
            min_damage,
            max_damage,
            hit_rate,
            melee_defence,
            ranged_defence,
            magic_defence,
            dodge,
        ]: [i32; 7] = take(tokens)?;
        let bound: Option<CharacterId> = take(tokens)?;
        let expires: Option<i64> = take(tokens)?;
        let lines = if take::<bool>(tokens)? {
            Some(Box::new(take_lines(tokens)?))
        } else {
            None
        };
        Some(Self(ItemInstance {
            id,
            vnum,
            amount,
            rarity,
            upgrade,
            bonus: RarityBonus {
                min_damage,
                max_damage,
                hit_rate,
                melee_defence,
                ranged_defence,
                magic_defence,
                dodge,
            },
            bound,
            lines,
            expires_at: expires.map(WallTime),
        }))
    }
}

fn put_lines(lines: &Lines, out: &mut String) {
    match &lines.shell {
        None => put(&false, out),
        Some(shell) => {
            put(&true, out);
            put(&shell.level, out);
            put(&shell.lines.len(), out);
            for line in &shell.lines {
                put(&grade_code(line.grade), out);
                put(&line.option.get(), out);
                put(&line.value, out);
                put(&line.weight, out);
            }
            put(&shell.last, out);
            put(&shell.solvent_used, out);
        }
    }
    match &lines.runes {
        None => put(&false, out),
        Some(runes) => {
            put(&true, out);
            put(&runes.level, out);
            put(&runes.lines.len(), out);
            for line in &runes.lines {
                put(&line.rune.get(), out);
                put(&line.tier, out);
            }
            put(&runes.ruined, out);
            put(&runes.solvent_used, out);
        }
    }
    put(&lines.cellons.len(), out);
    for line in &lines.cellons {
        put(&line.option.get(), out);
        put(&line.value, out);
    }
    put(&lines.fairy_rate, out);
    match &lines.specialist {
        None => put(&false, out),
        Some(card) => {
            put(&true, out);
            put(&card.level, out);
            put(&card.xp, out);
            put(&card.points, out);
            put(&card.wings, out);
            put(&card.destroyed, out);
            put(&card.perfection.count, out);
            put(&card.perfection.values, out);
            put(&card.gem_element.map(|e| e as u8), out);
            put(&card.wings_look, out);
        }
    }
    match &lines.partner {
        None => put(&false, out),
        Some(card) => {
            put(&true, out);
            put(&card.agility, out);
            for skill in &card.skills {
                put(&skill.map(|s| (s.skill.get(), s.rank)), out);
            }
        }
    }
    put(&lines.fixed, out);
    put(&lines.charges, out);
    put(&lines.resistances, out);
    put(&lines.original.map(ItemVnum::get), out);
}

fn take_lines(tokens: &mut Tokens<'_>) -> Option<Lines> {
    let shell = if take::<bool>(tokens)? {
        let level: u16 = take(tokens)?;
        let count: usize = take(tokens)?;
        let mut lines = Vec::with_capacity(count.min(16));
        for _ in 0..count {
            let grade = *ShellGrade::ALL.get(usize::from(take::<u8>(tokens)?))?;
            lines.push(ShellLine {
                grade,
                option: ShellOptionId::new(take(tokens)?),
                value: take(tokens)?,
                weight: take(tokens)?,
            });
        }
        Some(ShellLines {
            level,
            lines: lines.into_boxed_slice(),
            last: take(tokens)?,
            solvent_used: take(tokens)?,
        })
    } else {
        None
    };
    let runes = if take::<bool>(tokens)? {
        let level: u8 = take(tokens)?;
        let count: usize = take(tokens)?;
        let mut lines = Vec::with_capacity(count.min(16));
        for _ in 0..count {
            lines.push(RuneLine {
                rune: RuneId::new(take(tokens)?),
                tier: take(tokens)?,
            });
        }
        Some(RuneLines {
            level,
            lines: lines.into_boxed_slice(),
            ruined: take(tokens)?,
            solvent_used: take(tokens)?,
        })
    } else {
        None
    };
    let count: usize = take(tokens)?;
    let mut cellons = Vec::with_capacity(count.min(16));
    for _ in 0..count {
        cellons.push(CellonLine {
            option: CellonOptionId::new(take(tokens)?),
            value: take(tokens)?,
        });
    }
    let fairy_rate = take(tokens)?;
    let specialist = if take::<bool>(tokens)? {
        let level = take(tokens)?;
        let xp = take(tokens)?;
        let points = take(tokens)?;
        let wings = take(tokens)?;
        let destroyed = take(tokens)?;
        let count = take(tokens)?;
        let values = take(tokens)?;
        let gem: Option<u8> = take(tokens)?;
        let gem_element = match gem {
            None => None,
            Some(code) => Some(*Element::ALL.get(usize::from(code))?),
        };
        Some(SpecialistProgress {
            level,
            xp,
            points,
            wings,
            destroyed,
            perfection: Perfection { count, values },
            gem_element,
            wings_look: take(tokens)?,
        })
    } else {
        None
    };
    let partner = if take::<bool>(tokens)? {
        let agility = take(tokens)?;
        let mut skills = [None; 3];
        for slot in &mut skills {
            let skill: Option<(u16, u8)> = take(tokens)?;
            *slot = skill.map(|(skill, rank)| PartnerSkill {
                skill: SkillVnum::new(skill),
                rank,
            });
        }
        Some(PartnerProgress { agility, skills })
    } else {
        None
    };
    Some(Lines {
        shell,
        runes,
        cellons: cellons.into_boxed_slice(),
        fairy_rate,
        specialist,
        partner,
        fixed: take(tokens)?,
        charges: take(tokens)?,
        resistances: take(tokens)?,
        original: take::<Option<u32>>(tokens)?.map(ItemVnum::new),
    })
}

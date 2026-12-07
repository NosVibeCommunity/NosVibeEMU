//! An item instance as one line of text, whole (its number, values and every line): how an item crosses the realm
//! (a mail parcel's item, `docs/spec/mail/parcels.md`), which carries it as opaque text between the host's store and
//! the shard that takes it. [`item_of_text`] reads exactly what [`item_text`] writes.
//!
//! The line is `key=value` words separated by one space; lists are `,`-separated, an entry's parts `:`-separated, `-`
//! for none:
//! `id=… vnum=… amount=… rarity=… upgrade=… bonus=<7 numbers> bound=… expires=…`, then, when it has lines,
//! `shell=<level>:<last>:<solvent>[,<grade>:<option>:<value>:<weight>]… runes=<level>:<ruined>:<solvent>[,<rune>:<tier>]…
//! cellons=<option>:<value>,… fairy=… sp=<level>:<xp>:<4 points>:<wings>:<destroyed>:<perfections>:<8 values>:<gem>:<wings look>
//! partner=<agility>[,<skill>:<rank>|-]… fixed=… charges=… res=<4 numbers> orig=…`.

use super::instance::{
    CellonLine, ItemInstance, Lines, PartnerProgress, PartnerSkill, Perfection, RarityBonus, RuneLine, RuneLines,
    ShellLine, ShellLines, SpecialistProgress, WallTime,
};
use content::{Element, ShellGrade};
use core::fmt::Write as _;
use ids::{CellonOptionId, CharacterId, ItemInstanceId, ItemVnum, Rarity, RuneId, ShellOptionId, SkillVnum};

const fn grade_name(grade: ShellGrade) -> &'static str {
    match grade {
        ShellGrade::C => "c",
        ShellGrade::B => "b",
        ShellGrade::A => "a",
        ShellGrade::S => "s",
        ShellGrade::Pvp => "pvp",
    }
}

fn grade_of(name: &str) -> Option<ShellGrade> {
    Some(match name {
        "c" => ShellGrade::C,
        "b" => ShellGrade::B,
        "a" => ShellGrade::A,
        "s" => ShellGrade::S,
        "pvp" => ShellGrade::Pvp,
        _ => return None,
    })
}

fn opt<T: core::fmt::Display>(value: Option<T>) -> String {
    value.map_or_else(|| "-".to_owned(), |value| value.to_string())
}

fn opt_of<T: core::str::FromStr>(text: &str) -> Option<Option<T>> {
    if text == "-" {
        Some(None)
    } else {
        text.parse().ok().map(Some)
    }
}

fn flag_of(text: &str) -> Option<bool> {
    match text {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

fn numbers<T: core::str::FromStr, const N: usize>(text: &str) -> Option<[T; N]> {
    let values: Vec<T> = text.split(',').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    values.try_into().ok()
}

/// The item as one line (see the module documentation).
#[must_use]
pub fn item_text(item: &ItemInstance) -> String {
    let b = item.bonus;
    let mut out = format!(
        "id={} vnum={} amount={} rarity={} upgrade={} bonus={},{},{},{},{},{},{} bound={} expires={}",
        item.id.get(),
        item.vnum.get(),
        item.amount,
        item.rarity.get(),
        item.upgrade,
        b.min_damage,
        b.max_damage,
        b.hit_rate,
        b.melee_defence,
        b.ranged_defence,
        b.magic_defence,
        b.dodge,
        opt(item.bound.map(CharacterId::get)),
        opt(item.expires_at.map(|at| at.0)),
    );
    let Some(lines) = item.lines.as_deref() else {
        return out;
    };
    out.push_str(" shell=");
    match &lines.shell {
        Some(shell) => {
            let _ = write!(
                out,
                "{}:{}:{}",
                shell.level,
                opt(shell.last),
                u8::from(shell.solvent_used)
            );
            for line in &shell.lines {
                let _ = write!(
                    out,
                    ",{}:{}:{}:{}",
                    grade_name(line.grade),
                    line.option.get(),
                    line.value,
                    line.weight
                );
            }
        }
        None => out.push('-'),
    }
    out.push_str(" runes=");
    match &lines.runes {
        Some(runes) => {
            let _ = write!(
                out,
                "{}:{}:{}",
                runes.level,
                u8::from(runes.ruined),
                u8::from(runes.solvent_used)
            );
            for line in &runes.lines {
                let _ = write!(out, ",{}:{}", line.rune.get(), line.tier);
            }
        }
        None => out.push('-'),
    }
    out.push_str(" cellons=");
    if lines.cellons.is_empty() {
        out.push('-');
    }
    for (n, line) in lines.cellons.iter().enumerate() {
        let _ = write!(
            out,
            "{}{}:{}",
            if n > 0 { "," } else { "" },
            line.option.get(),
            line.value
        );
    }
    let _ = write!(out, " fairy={} sp=", opt(lines.fairy_rate));
    match lines.specialist {
        Some(card) => {
            let [a, d, e, h] = card.points;
            let _ = write!(
                out,
                "{}:{}:{a},{d},{e},{h}:{}:{}:{}:",
                card.level,
                card.xp,
                card.wings,
                u8::from(card.destroyed),
                card.perfection.count
            );
            for (n, value) in card.perfection.values.iter().enumerate() {
                let _ = write!(out, "{}{value}", if n > 0 { "," } else { "" });
            }
            let _ = write!(
                out,
                ":{}:{}",
                opt(card.gem_element.map(|element| element as u8)),
                card.wings_look
            );
        }
        None => out.push('-'),
    }
    out.push_str(" partner=");
    match lines.partner {
        Some(card) => {
            let _ = write!(out, "{}", card.agility);
            for slot in card.skills {
                match slot {
                    Some(learned) => {
                        let _ = write!(out, ",{}:{}", learned.skill.get(), learned.rank);
                    }
                    None => out.push_str(",-"),
                }
            }
        }
        None => out.push('-'),
    }
    let [f, w, l, s] = lines.resistances;
    let _ = write!(
        out,
        " fixed={} charges={} res={f},{w},{l},{s} orig={}",
        u8::from(lines.fixed),
        opt(lines.charges),
        opt(lines.original.map(ItemVnum::get)),
    );
    out
}

fn shell_of(text: &str) -> Option<Option<ShellLines>> {
    if text == "-" {
        return Some(None);
    }
    let mut parts = text.split(',');
    let head: Vec<&str> = parts.next()?.split(':').collect();
    let &[level, last, solvent] = head.as_slice() else {
        return None;
    };
    let lines = parts
        .map(|word| {
            let p: Vec<&str> = word.split(':').collect();
            let &[grade, option, value, weight] = p.as_slice() else {
                return None;
            };
            Some(ShellLine {
                grade: grade_of(grade)?,
                option: ShellOptionId::new(option.parse().ok()?),
                value: value.parse().ok()?,
                weight: weight.parse().ok()?,
            })
        })
        .collect::<Option<Box<[_]>>>()?;
    let mut shell = ShellLines::new(level.parse().ok()?, lines);
    shell.last = opt_of(last)?;
    shell.solvent_used = flag_of(solvent)?;
    Some(Some(shell))
}

fn runes_of(text: &str) -> Option<Option<RuneLines>> {
    if text == "-" {
        return Some(None);
    }
    let mut parts = text.split(',');
    let head: Vec<&str> = parts.next()?.split(':').collect();
    let &[level, ruined, solvent] = head.as_slice() else {
        return None;
    };
    let lines = parts
        .map(|word| {
            let (rune, tier) = word.split_once(':')?;
            Some(RuneLine {
                rune: RuneId::new(rune.parse().ok()?),
                tier: tier.parse().ok()?,
            })
        })
        .collect::<Option<Box<[_]>>>()?;
    let mut runes = RuneLines::new(level.parse().ok()?, lines);
    runes.ruined = flag_of(ruined)?;
    runes.solvent_used = flag_of(solvent)?;
    Some(Some(runes))
}

fn cellons_of(text: &str) -> Option<Box<[CellonLine]>> {
    if text == "-" {
        return Some(Box::default());
    }
    text.split(',')
        .map(|word| {
            let (option, value) = word.split_once(':')?;
            Some(CellonLine {
                option: CellonOptionId::new(option.parse().ok()?),
                value: value.parse().ok()?,
            })
        })
        .collect()
}

fn specialist_of(text: &str) -> Option<Option<SpecialistProgress>> {
    if text == "-" {
        return Some(None);
    }
    let p: Vec<&str> = text.split(':').collect();
    let &[level, xp, points, wings, destroyed, count, values, gem, wings_look] = p.as_slice() else {
        return None;
    };
    Some(Some(SpecialistProgress {
        level: level.parse().ok()?,
        xp: xp.parse().ok()?,
        points: numbers(points)?,
        wings: wings.parse().ok()?,
        destroyed: flag_of(destroyed)?,
        perfection: Perfection {
            count: count.parse().ok()?,
            values: numbers(values)?,
        },
        gem_element: match opt_of::<usize>(gem)? {
            None => None,
            Some(code) => Some(*Element::ALL.get(code)?),
        },
        wings_look: wings_look.parse().ok()?,
    }))
}

fn partner_of(text: &str) -> Option<Option<PartnerProgress>> {
    if text == "-" {
        return Some(None);
    }
    let mut parts = text.split(',');
    let mut card = PartnerProgress::NEW;
    card.agility = parts.next()?.parse().ok()?;
    for slot in &mut card.skills {
        *slot = match parts.next()? {
            "-" => None,
            word => {
                let (skill, rank) = word.split_once(':')?;
                Some(PartnerSkill {
                    skill: SkillVnum::new(skill.parse().ok()?),
                    rank: rank.parse().ok()?,
                })
            }
        };
    }
    parts.next().is_none().then_some(Some(card))
}

/// An item as [`item_text`] writes it; `None` when the line does not read.
#[must_use]
pub fn item_of_text(text: &str) -> Option<ItemInstance> {
    let pairs: Vec<(&str, &str)> = text
        .split(' ')
        .map(|word| word.split_once('='))
        .collect::<Option<_>>()?;
    let get = |key: &str| pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
    let [
        min_damage,
        max_damage,
        hit_rate,
        melee_defence,
        ranged_defence,
        magic_defence,
        dodge,
    ] = numbers::<i32, 7>(get("bonus")?)?;
    let lines = match get("shell") {
        None => None,
        Some(shell) => Some(Box::new(Lines {
            shell: shell_of(shell)?,
            runes: runes_of(get("runes")?)?,
            cellons: cellons_of(get("cellons")?)?,
            fairy_rate: opt_of(get("fairy")?)?,
            specialist: specialist_of(get("sp")?)?,
            partner: partner_of(get("partner")?)?,
            fixed: flag_of(get("fixed")?)?,
            charges: opt_of(get("charges")?)?,
            resistances: numbers(get("res")?)?,
            original: opt_of::<u32>(get("orig")?)?.map(ItemVnum::new),
        })),
    };
    let amount: u16 = get("amount")?.parse().ok()?;
    let id: u64 = get("id")?.parse().ok()?;
    if amount == 0 || id == 0 {
        return None;
    }
    Some(ItemInstance {
        id: ItemInstanceId::new(id),
        vnum: ItemVnum::new(get("vnum")?.parse().ok()?),
        amount,
        rarity: Rarity::new(get("rarity")?.parse().ok()?)?,
        upgrade: get("upgrade")?.parse().ok()?,
        bonus: RarityBonus {
            min_damage,
            max_damage,
            hit_rate,
            melee_defence,
            ranged_defence,
            magic_defence,
            dodge,
        },
        bound: opt_of::<u64>(get("bound")?)?.map(CharacterId::new),
        lines,
        expires_at: opt_of::<i64>(get("expires")?)?.map(WallTime),
    })
}

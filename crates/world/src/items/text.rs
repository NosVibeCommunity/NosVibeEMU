//! An item's values as one line of `key=value` words (`docs/spec/toolkit/recorder.md`): the one text form of an item
//! instance, whole (its number, values and every line). A shard's recording writes the items of its players with it,
//! and the realm's messages carry an item held in escrow with it as opaque text between the host's store and the shard
//! that takes it (a mail parcel's item, `docs/spec/mail/parcels.md`; a bazaar listing's, D167). [`read_item`] reads
//! exactly what [`write_item`] writes, a field later versions added reading as none when absent; [`item_text`] and
//! [`item_of_text`] are the same pair for a whole line.
use super::{
    CellonLine, ItemInstance, Lines, PartnerProgress, PartnerSkill, Perfection, RarityBonus, RuneLine, RuneLines,
    ShellLine, ShellLines, SpecialistProgress, WallTime,
};
use content::{Element, ShellGrade};
use core::fmt::{self, Write as _};
use core::str::FromStr;
use ids::{CellonOptionId, CharacterId, ItemInstanceId, ItemVnum, Rarity, RuneId, ShellOptionId, SkillVnum};

/// Why an item's words do not read: the field, and whether it is missing or does not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemTextError {
    /// The field.
    pub key: &'static str,
    /// Whether it is missing (else: it does not read).
    pub missing: bool,
}

impl ItemTextError {
    const fn bad(key: &'static str) -> Self {
        Self { key, missing: false }
    }
}

impl fmt::Display for ItemTextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.missing {
            write!(f, "field `{}` is missing", self.key)
        } else {
            write!(f, "field `{}` does not read", self.key)
        }
    }
}

/// The `key=value` words of a line, as [`read_item`] reads them.
#[derive(Clone, Debug, Default)]
pub struct ItemFields<'a> {
    words: Vec<(&'a str, &'a str)>,
}

impl<'a> ItemFields<'a> {
    /// The words of `text`, split at spaces; a word without `=` is skipped.
    #[must_use]
    pub fn new(text: &'a str) -> Self {
        Self {
            words: text
                .split(' ')
                .filter(|word| !word.is_empty())
                .filter_map(|word| word.split_once('='))
                .collect(),
        }
    }

    /// Words already split.
    #[must_use]
    pub fn of(words: &[(&'a str, &'a str)]) -> Self {
        Self { words: words.to_vec() }
    }

    fn raw(&self, key: &'static str) -> Result<&'a str, ItemTextError> {
        self.words
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| *value)
            .ok_or(ItemTextError { key, missing: true })
    }

    fn has(&self, key: &'static str) -> bool {
        self.words.iter().any(|(name, _)| *name == key)
    }

    fn num<T: FromStr>(&self, key: &'static str) -> Result<T, ItemTextError> {
        self.raw(key)?.parse().map_err(|_| ItemTextError::bad(key))
    }

    fn optional(&self, key: &'static str) -> Result<Option<u64>, ItemTextError> {
        match self.raw(key)? {
            "-" => Ok(None),
            _ => self.num(key).map(Some),
        }
    }

    fn flag(&self, key: &'static str) -> Result<bool, ItemTextError> {
        match self.raw(key)? {
            "0" => Ok(false),
            "1" => Ok(true),
            _ => Err(ItemTextError::bad(key)),
        }
    }

    fn numbers<T: FromStr>(&self, key: &'static str) -> Result<Vec<T>, ItemTextError> {
        let raw = self.raw(key)?;
        if raw.is_empty() {
            return Ok(Vec::new());
        }
        raw.split(',')
            .map(|n| n.parse().map_err(|_| ItemTextError::bad(key)))
            .collect()
    }

    fn mapped<T>(&self, key: &'static str, map: impl FnOnce(&str) -> Option<T>) -> Result<T, ItemTextError> {
        map(self.raw(key)?).ok_or(ItemTextError::bad(key))
    }

    fn mapped_optional<T>(
        &self,
        key: &'static str,
        map: impl FnOnce(&str) -> Option<T>,
    ) -> Result<Option<T>, ItemTextError> {
        match self.raw(key)? {
            "-" => Ok(None),
            raw => map(raw).map(Some).ok_or(ItemTextError::bad(key)),
        }
    }
}

/// An optional number as its digits, or `-`.
fn optional(value: Option<u64>) -> String {
    value.map_or_else(|| "-".to_owned(), |value| value.to_string())
}

/// The item as one line of words without its line end: `id=… vnum=… amount=… rarity=… upgrade=… bonus=… bound=…
/// expires=… lines=0|1` and, with lines, its shell, runes, cellons, fairy rate, card progress, marks and original.
pub fn write_item(out: &mut String, item: &ItemInstance) -> fmt::Result {
    let b = item.bonus;
    write!(
        out,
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
        optional(item.bound.map(CharacterId::get)),
        item.expires_at.map_or_else(|| "-".to_owned(), |at| at.0.to_string()),
    )?;
    let Some(lines) = item.lines.as_deref() else {
        return write!(out, " lines=0");
    };
    out.push_str(" lines=1 shell=");
    match &lines.shell {
        Some(shell) => {
            write!(out, "{}", shell.level)?;
            for line in &shell.lines {
                write!(out, ",{}:{}:{}", grade_name(line.grade), line.option.get(), line.value)?;
                if line.weight > 0 {
                    write!(out, ":{}", line.weight)?;
                }
            }
        }
        None => out.push('-'),
    }
    out.push_str(" runes=");
    match &lines.runes {
        Some(runes) => {
            write!(out, "{}", runes.level)?;
            for line in &runes.lines {
                write!(out, ",{}:{}", line.rune.get(), line.tier)?;
            }
        }
        None => out.push('-'),
    }
    out.push_str(" cellons=");
    if lines.cellons.is_empty() {
        out.push('-');
    }
    for (n, line) in lines.cellons.iter().enumerate() {
        if n > 0 {
            out.push(',');
        }
        write!(out, "{}:{}", line.option.get(), line.value)?;
    }
    write!(out, " fairy={} sp=", optional(lines.fairy_rate.map(u64::from)))?;
    match lines.specialist {
        Some(card) => {
            let [a, d, e, h] = card.points;
            write!(out, "{},{},{},{},{},{},{}", card.level, card.xp, a, d, e, h, card.wings)?;
        }
        None => out.push('-'),
    }
    out.push_str(" partner=");
    match lines.partner {
        Some(card) => {
            write!(out, "{}", card.agility)?;
            for slot in card.skills {
                match slot {
                    Some(learned) => write!(out, ",{}:{}", learned.skill.get(), learned.rank)?,
                    None => out.push_str(",-"),
                }
            }
        }
        None => out.push('-'),
    }
    // Lines version 3 (D145): absent from a recording of format 13's first writer, read as none.
    write!(
        out,
        " fixed={} charges={} res={},{},{},{} shell_marks={} rune_marks={} sp_v3=",
        u8::from(lines.fixed),
        optional(lines.charges.map(u64::from)),
        lines.resistances[0],
        lines.resistances[1],
        lines.resistances[2],
        lines.resistances[3],
        lines.shell.as_ref().map_or_else(
            || "-".to_owned(),
            |shell| format!(
                "{},{}",
                shell.last.map_or_else(|| "-".to_owned(), |last| last.to_string()),
                u8::from(shell.solvent_used)
            )
        ),
        lines.runes.as_ref().map_or_else(
            || "-".to_owned(),
            |runes| format!("{},{}", u8::from(runes.ruined), u8::from(runes.solvent_used))
        ),
    )?;
    match lines.specialist {
        Some(card) => {
            write!(
                out,
                "{},{},{}",
                u8::from(card.destroyed),
                card.perfection.count,
                card.gem_element
                    .map_or_else(|| "-".to_owned(), |e| (e as u8).to_string()),
            )?;
            for value in card.perfection.values {
                write!(out, ",{value}")?;
            }
            write!(out, ",{}", card.wings_look)?;
        }
        None => out.push('-'),
    }
    // A converted partner item's original (council P7B U10): absent from earlier format 13 recordings, read as none.
    write!(
        out,
        " orig={}",
        optional(lines.original.map(|vnum| u64::from(vnum.get())))
    )?;
    Ok(())
}

/// `item` as one line (see the module documentation).
#[must_use]
pub fn item_text(item: &ItemInstance) -> String {
    let mut out = String::new();
    // Writing to a `String` does not fail.
    let _ = write_item(&mut out, item);
    out
}

/// An item as [`item_text`] writes it; `None` when the line does not read, or holds an item without a number or
/// amount (an escrow never holds one).
#[must_use]
pub fn item_of_text(text: &str) -> Option<ItemInstance> {
    read_item(&ItemFields::new(text))
        .ok()
        .filter(|item| item.id.get() != 0 && item.amount != 0)
}

/// An item as [`write_item`] writes it.
///
/// # Errors
/// [`ItemTextError`]: the first field missing or not reading.
pub fn read_item(f: &ItemFields<'_>) -> Result<ItemInstance, ItemTextError> {
    let bonus: Vec<i32> = f.numbers("bonus")?;
    let &[
        min_damage,
        max_damage,
        hit_rate,
        melee_defence,
        ranged_defence,
        magic_defence,
        dodge,
    ] = bonus.as_slice()
    else {
        return Err(ItemTextError::bad("bonus"));
    };
    let lines = if f.has("lines") {
        if f.flag("lines")? {
            let mut lines = Box::new(Lines {
                shell: f.mapped("shell", shell_of)?,
                runes: f.mapped("runes", runes_of_text)?,
                cellons: f.mapped("cellons", cellons_of)?,
                fairy_rate: f
                    .optional("fairy")?
                    .map(u16::try_from)
                    .transpose()
                    .map_err(|_| ItemTextError::bad("fairy"))?,
                specialist: f.mapped("sp", specialist_of)?,
                partner: f.mapped("partner", partner_of)?,
                fixed: f.has("fixed") && f.flag("fixed")?,
                charges: if f.has("charges") {
                    f.optional("charges")?
                        .map(u16::try_from)
                        .transpose()
                        .map_err(|_| ItemTextError::bad("charges"))?
                } else {
                    None
                },
                resistances: if f.has("res") {
                    let values: Vec<i16> = f.numbers("res")?;
                    <[i16; 4]>::try_from(values).map_err(|_| ItemTextError::bad("res"))?
                } else {
                    [0; 4]
                },
                original: if f.has("orig") {
                    f.optional("orig")?
                        .map(u32::try_from)
                        .transpose()
                        .map_err(|_| ItemTextError::bad("orig"))?
                        .map(ItemVnum::new)
                } else {
                    None
                },
            });
            read_marks(f, &mut lines)?;
            Some(lines)
        } else {
            None
        }
    } else if f.has("shell") {
        Some(Box::new(read_legacy_lines(f)?))
    } else {
        None
    };
    let item = ItemInstance {
        id: ItemInstanceId::new(f.num("id")?),
        vnum: ItemVnum::new(f.num("vnum")?),
        amount: f.num("amount")?,
        rarity: f.mapped("rarity", |v| Rarity::new(v.parse().ok()?))?,
        upgrade: f.num("upgrade")?,
        bonus: RarityBonus {
            min_damage,
            max_damage,
            hit_rate,
            melee_defence,
            ranged_defence,
            magic_defence,
            dodge,
        },
        bound: f.optional("bound")?.map(CharacterId::new),
        expires_at: f.mapped("expires", |v| match v {
            "-" => Some(None),
            v => Some(Some(WallTime(v.parse().ok()?))),
        })?,
        lines,
    };
    Ok(item)
}

/// The marks of lines version 3 as [`write_item`] writes them (`shell_marks=<last|->,<solvent>`,
/// `rune_marks=<ruined>,<solvent>`, `sp_v3=<destroyed>,<perfections>,<gem|->,<eight values>,<wings look>`), each `-`
/// for none; absent from a recording of format 13's first writer, read as none.
fn read_marks(f: &ItemFields<'_>, lines: &mut Lines) -> Result<(), ItemTextError> {
    if f.has("shell_marks")
        && let Some((last, solvent)) = f.mapped_optional("shell_marks", |v| {
            let (last, solvent) = v.split_once(',')?;
            let last = match last {
                "-" => None,
                last => Some(last.parse().ok()?),
            };
            Some((last, flag_of(solvent)?))
        })?
    {
        let shell = lines.shell.as_mut().ok_or_else(|| ItemTextError::bad("shell_marks"))?;
        shell.last = last;
        shell.solvent_used = solvent;
    }
    if f.has("rune_marks")
        && let Some((ruined, solvent)) = f.mapped_optional("rune_marks", |v| {
            let (ruined, solvent) = v.split_once(',')?;
            Some((flag_of(ruined)?, flag_of(solvent)?))
        })?
    {
        let runes = lines.runes.as_mut().ok_or_else(|| ItemTextError::bad("rune_marks"))?;
        runes.ruined = ruined;
        runes.solvent_used = solvent;
    }
    if f.has("sp_v3")
        && let Some(marks) = f.mapped_optional("sp_v3", |v| {
            let mut n = v.split(',');
            let destroyed = flag_of(n.next()?)?;
            let count = n.next()?.parse().ok()?;
            let gem_element = match n.next()? {
                "-" => None,
                code => Some(*Element::ALL.get(code.parse::<usize>().ok()?)?),
            };
            let mut values = [0; 8];
            for value in &mut values {
                *value = n.next()?.parse().ok()?;
            }
            let wings_look = n.next()?.parse().ok()?;
            n.next()
                .is_none()
                .then_some((destroyed, Perfection { count, values }, gem_element, wings_look))
        })?
    {
        let card = lines.specialist.as_mut().ok_or_else(|| ItemTextError::bad("sp_v3"))?;
        (card.destroyed, card.perfection, card.gem_element, card.wings_look) = marks;
    }
    Ok(())
}

fn flag_of(text: &str) -> Option<bool> {
    match text {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

/// A shell as [`write_item`] writes it: `<level>[,<grade>:<option>:<value>[:<weight>]]…`, or `-` (the weight absent
/// when 0).
fn shell_of(text: &str) -> Option<Option<ShellLines>> {
    if text == "-" {
        return Some(None);
    }
    let mut words = text.split(',');
    let level = words.next()?.parse().ok()?;
    let lines = words
        .map(|word| {
            let mut parts = word.split(':');
            let line = ShellLine {
                grade: grade_of(parts.next()?)?,
                option: ShellOptionId::new(parts.next()?.parse().ok()?),
                value: parts.next()?.parse().ok()?,
                weight: match parts.next() {
                    Some(weight) => weight.parse().ok()?,
                    None => 0,
                },
            };
            parts.next().is_none().then_some(line)
        })
        .collect::<Option<Box<[_]>>>()?;
    Some(Some(ShellLines::new(level, lines)))
}

/// Runes as `<level>[,<rune>:<tier>]…`, or `-`.
fn runes_of_text(text: &str) -> Option<Option<RuneLines>> {
    if text == "-" {
        return Some(None);
    }
    let mut words = text.split(',');
    let level = words.next()?.parse().ok()?;
    let lines = words
        .map(|word| {
            let (rune, tier) = word.split_once(':')?;
            Some(RuneLine {
                rune: RuneId::new(rune.parse().ok()?),
                tier: tier.parse().ok()?,
            })
        })
        .collect::<Option<Box<[_]>>>()?;
    Some(Some(RuneLines::new(level, lines)))
}

/// Cellon lines as `<option>:<value>,…`, or `-` for none.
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

/// A specialist card's progress as [`write_item`] writes it: `<level>,<xp>,<a>,<d>,<e>,<h>,<wings>`, or `-`.
fn specialist_of(text: &str) -> Option<Option<SpecialistProgress>> {
    if text == "-" {
        return Some(None);
    }
    let mut n = text.split(',');
    let card = SpecialistProgress {
        level: n.next()?.parse().ok()?,
        xp: n.next()?.parse().ok()?,
        points: [
            n.next()?.parse().ok()?,
            n.next()?.parse().ok()?,
            n.next()?.parse().ok()?,
            n.next()?.parse().ok()?,
        ],
        wings: n.next()?.parse().ok()?,
        ..SpecialistProgress::NEW
    };
    n.next().is_none().then_some(Some(card))
}

/// A partner card's progress as [`write_item`] writes it: `<agility>` and each slot's `,<skill>:<rank>` or `,-`, or
/// `-`.
fn partner_of(text: &str) -> Option<Option<PartnerProgress>> {
    if text == "-" {
        return Some(None);
    }
    let mut n = text.split(',');
    let mut card = PartnerProgress {
        agility: n.next()?.parse().ok()?,
        ..PartnerProgress::NEW
    };
    for slot in &mut card.skills {
        *slot = match n.next()? {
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
    n.next().is_none().then_some(Some(card))
}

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

/// Reads the pre-unification Batch B parcel item lines (format 14 recordings written without `lines=`).
fn read_legacy_lines(f: &ItemFields<'_>) -> Result<Lines, ItemTextError> {
    let resistances: Vec<i16> = f.numbers("res")?;
    let resistances = <[i16; 4]>::try_from(resistances).map_err(|_| ItemTextError::bad("res"))?;
    Ok(Lines {
        shell: f.mapped("shell", legacy_shell_of)?,
        runes: f.mapped("runes", legacy_runes_of)?,
        cellons: f.mapped("cellons", cellons_of)?,
        fairy_rate: f
            .optional("fairy")?
            .map(u16::try_from)
            .transpose()
            .map_err(|_| ItemTextError::bad("fairy"))?,
        specialist: f.mapped("sp", legacy_specialist_of)?,
        partner: f.mapped("partner", partner_of)?,
        fixed: f.flag("fixed")?,
        charges: f
            .optional("charges")?
            .map(u16::try_from)
            .transpose()
            .map_err(|_| ItemTextError::bad("charges"))?,
        resistances,
        original: f
            .optional("orig")?
            .map(u32::try_from)
            .transpose()
            .map_err(|_| ItemTextError::bad("orig"))?
            .map(ItemVnum::new),
    })
}

fn legacy_shell_of(text: &str) -> Option<Option<ShellLines>> {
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
    shell.last = if last == "-" { None } else { Some(last.parse().ok()?) };
    shell.solvent_used = flag_of(solvent)?;
    Some(Some(shell))
}

fn legacy_runes_of(text: &str) -> Option<Option<RuneLines>> {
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

fn legacy_specialist_of(text: &str) -> Option<Option<SpecialistProgress>> {
    if text == "-" {
        return Some(None);
    }
    let p: Vec<&str> = text.split(':').collect();
    let &[level, xp, points, wings, destroyed, count, values, gem, wings_look] = p.as_slice() else {
        return None;
    };
    let points: Vec<u16> = points.split(',').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    let values: Vec<u8> = values.split(',').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    Some(Some(SpecialistProgress {
        level: level.parse().ok()?,
        xp: xp.parse().ok()?,
        points: points.try_into().ok()?,
        wings: wings.parse().ok()?,
        destroyed: flag_of(destroyed)?,
        perfection: Perfection {
            count: count.parse().ok()?,
            values: values.try_into().ok()?,
        },
        gem_element: if gem == "-" {
            None
        } else {
            Some(*Element::ALL.get(gem.parse::<usize>().ok()?)?)
        },
        wings_look: wings_look.parse().ok()?,
    }))
}

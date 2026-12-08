//! What a version holds, for people: the counts of its game data, the coverage report (per server id its uses and its
//! verification: plan §8.1, `docs/spec/content/format.md` §3) and the texts' report (fallbacks to `uk`, `%s` counts
//! that differ). `importer check` prints it; `content.status` answers the same as data.

use crate::version::Content;
use core::fmt;
use effects::{CoverageClass, CoverageEntry};

/// The data's counts, two lines: the game data (`items 13, cards 2, ...`), then the server data (`spawns: ...`).
#[derive(Clone, Copy, Debug)]
pub struct Counts<'c>(pub &'c Content);

impl fmt::Display for Counts<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let content = self.0;
        write!(
            f,
            "items {}, cards {}, skills {}, monsters {}, shell options {}, runes {}, cellon options {}, tattoo designs \
             {}, classes {}, texts {}, bcard templates {}",
            content.items().len(),
            content.cards().len(),
            content.skills().len(),
            content.monsters().len(),
            content.shells().options().len(),
            content.runes().runes().len(),
            content.cellons().options().len(),
            content.tattoos().designs().len(),
            content.classes().all().len(),
            content.texts().len(),
            content.texts().templates().all().len(),
        )?;
        let spawns = content.spawns();
        let monsters: usize = spawns.iter().map(|on| on.monsters().len()).sum();
        let drops: usize = content.drops().iter().map(|list| list.drops.len()).sum();
        write!(
            f,
            "\nspawns: {monsters} monsters and {} npcs on {} maps; drops: {drops} in {} monster lists, {} map drops; \
             progression: {}\nspecialists: {}; companions: {}\neconomy: {} dialogs; {} shops ({} item rows, {} \
             skill rows); {} recipes; upgrade rules: {}\nsocial rules: {}; family rules: {}; bazaar rules: {}",
            spawns.len() - monsters,
            spawns.iter().count(),
            content.drops().len(),
            content.map_drops().all().len(),
            present(content.progression().is_present()),
            specialists(content),
            companions(content),
            content.dialogs().all().len(),
            content.shops().len(),
            content.shops().iter().map(|(_, shop)| shop.items.len()).sum::<usize>(),
            content.shops().iter().map(|(_, shop)| shop.skills.len()).sum::<usize>(),
            content.recipes().all().len(),
            present(content.upgrade_rules().is_present()),
            present(content.social_rules().is_present()),
            present(content.family_rules().is_present()),
            present(content.bazaar_rules().is_present()),
        )
    }
}

const fn present(present: bool) -> &'static str {
    if present { "present" } else { "none" }
}

/// `specialists.toml` in a few numbers.
fn specialists(content: &Content) -> String {
    let specialists = content.specialists();
    if !specialists.is_present() {
        return "none".to_owned();
    }
    let cards = content
        .items()
        .iter()
        .filter(|item| item.stats().specialist.is_some())
        .count();
    let skills = content
        .skills()
        .iter()
        .filter(|skill| skill.specialist_level > 0)
        .count();
    format!(
        "card level {}, {} wings designs; {cards} cards, {skills} skills with a card level",
        specialists.experience().max_level,
        specialists.all_wings().len()
    )
}

/// `companions.toml` in a few numbers.
fn companions(content: &Content) -> String {
    let companions = content.companions();
    if !companions.is_present() {
        return "none".to_owned();
    }
    let doc = companions.doc();
    format!(
        "level {}, {} races, {} partner cards, {} pets with buffs",
        companions.limits().max_level,
        doc.stats.len(),
        doc.partner_card.len(),
        doc.pet_buffs.len()
    )
}

/// Every server id the content's slots use, in table order.
pub fn coverage(content: &Content) -> impl Iterator<Item = CoverageEntry> + '_ {
    content.coverage().entries()
}

/// The coverage report as text: the totals per class, then one line per used server id with its uses, its class
/// and its verification.
///
/// ```text
/// coverage: decoded 4 ids (6 uses), dormant 0 ids (0 uses), inert 0 ids (0 uses), unknown 0 ids (0 uses)
///   3.11: uses 3, decoded, verified (reference)
/// ```
#[derive(Clone, Copy, Debug)]
pub struct CoverageText<'c>(pub &'c Content);

impl fmt::Display for CoverageText<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let report = self.0.coverage();
        f.write_str("coverage:")?;
        for (index, class) in CoverageClass::ALL.into_iter().enumerate() {
            let totals = report.totals(class);
            let comma = if index == 0 { "" } else { "," };
            write!(f, "{comma} {} {} ids ({} uses)", class.name(), totals.ids, totals.uses)?;
        }
        for entry in report.entries() {
            write!(
                f,
                "\n  {}: uses {}, {}, {}",
                entry.id,
                entry.uses,
                entry.class.name(),
                entry.status.name()
            )?;
        }
        Ok(())
    }
}

/// The texts' report as text: the languages without texts, the keys each language lacks (they fall back to `uk`),
/// and the texts whose `%s` count differs from `uk`'s.
#[derive(Clone, Copy, Debug)]
pub struct TextsText<'c>(pub &'c Content);

impl fmt::Display for TextsText<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let report = self.0.texts().report();
        f.write_str("texts:")?;
        if !report.absent.is_empty() {
            f.write_str(" no file for")?;
            for lang in &report.absent {
                write!(f, " {}", lang.code())?;
            }
            f.write_str(";")?;
        }
        f.write_str(" fall back to uk:")?;
        if report.fallbacks.is_empty() {
            f.write_str(" none")?;
        }
        for (index, (lang, missing)) in report.fallbacks.iter().enumerate() {
            let comma = if index == 0 { "" } else { "," };
            write!(f, "{comma} {} {missing}", lang.code())?;
        }
        write!(f, "; %s differs from uk: {}", report.placeholders.len())?;
        for (lang, key) in &report.placeholders {
            write!(f, "\n  {} {key}", lang.code())?;
        }
        Ok(())
    }
}

/// The gaps as text: how many texts `uk` lacks and definitions effect slots name that the content lacks, then up to
/// [`GAPS_SHOWN`] of each.
///
/// ```text
/// gaps: 2 texts uk lacks (3 names), 1 definitions effect slots name (1 slots)
///   text item:zts5e (2)
///   monster 900 (1)
/// ```
#[derive(Clone, Copy, Debug)]
pub struct GapsText<'c>(pub &'c Content);

/// The most entries of each list [`GapsText`] writes.
pub const GAPS_SHOWN: usize = 20;

impl fmt::Display for GapsText<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let gaps = self.0.gaps();
        let names: u32 = gaps.texts.iter().map(|&(_, uses)| uses).sum();
        let slots: u32 = gaps.definitions.iter().map(|&(_, _, uses)| uses).sum();
        write!(
            f,
            "gaps: {} texts uk lacks ({names} names), {} definitions effect slots name ({slots} slots)",
            gaps.texts.len(),
            gaps.definitions.len()
        )?;
        for (key, uses) in gaps.texts.iter().take(GAPS_SHOWN) {
            write!(f, "\n  text {key} ({uses})")?;
        }
        if gaps.texts.len() > GAPS_SHOWN {
            write!(f, "\n  ... {} more texts", gaps.texts.len() - GAPS_SHOWN)?;
        }
        for (kind, id, uses) in gaps.definitions.iter().take(GAPS_SHOWN) {
            write!(f, "\n  {} {id} ({uses})", kind.name())?;
        }
        if gaps.definitions.len() > GAPS_SHOWN {
            write!(f, "\n  ... {} more definitions", gaps.definitions.len() - GAPS_SHOWN)?;
        }
        if !gaps.cardless_skills.is_empty() {
            write!(f, "\n  specialist skills of no card: {}", gaps.cardless_skills.len())?;
            for skill in gaps.cardless_skills.iter().take(GAPS_SHOWN) {
                write!(f, " {skill}")?;
            }
        }
        if !gaps.missing_dialogs.is_empty() {
            write!(
                f,
                "\n  dialogs placements name that dialogs.toml lacks: {}",
                gaps.missing_dialogs.len()
            )?;
            for dialog in gaps.missing_dialogs.iter().take(GAPS_SHOWN) {
                write!(f, " {dialog}")?;
            }
        }
        Ok(())
    }
}

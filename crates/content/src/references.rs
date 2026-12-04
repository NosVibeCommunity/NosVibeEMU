//! The whole-candidate checks of the game data (`docs/spec/content/format.md` §3, "References" and "Texts"): every
//! definition a definition names exists in the candidate, and every text it names exists in `uk`. Each file was
//! checked alone when it was read; these run over every table at each prepare, reading the chunks in place (a lookup
//! each, no copy of a definition).

use crate::chunk::{Chunk, ChunkedTable, NumberedId};
use crate::data::Data;
use crate::kinds::effect::Slot;
use crate::problem::{Location, Problem, Reason};
use crate::reload::ContentKind;
use crate::source::{CELLONS_FILE, SHELLS_FILE, TATTOOS_FILE, TEMPLATES_FILE};
use crate::table::Definition;
use effects::Reference;
use ids::{TextKey, TextTable};
use std::sync::Arc;

/// Lists every reference of `data` to a definition or a `uk` text it does not hold.
pub(crate) fn check(data: &Data, problems: &mut Vec<Problem>) {
    let mut refs = Refs { data, problems };
    each(&data.items, |item, at| {
        let attributes = item.attributes();
        refs.text(TextTable::Item, attributes.name, at("name"));
        if let Some(description) = attributes.description {
            refs.text(TextTable::Item, description, at("description"));
        }
        refs.slots(item.stats().effects.iter(), &at("effects"));
    });
    each(&data.cards, |card, at| {
        refs.text(TextTable::Card, card.name, at("name"));
        if let Some(description) = card.description {
            refs.text(TextTable::Card, description, at("description"));
        }
        if let Some((expiry, _)) = card.on_expiry {
            refs.exists(Reference::Card(expiry), at("on_expiry.card"));
        }
        refs.slots(card.effects.iter().map(|slot| &slot.effect), &at("effects"));
        refs.slots(card.side_effects.iter().map(|slot| &slot.effect), &at("side_effects"));
    });
    each(&data.skills, |skill, at| {
        refs.text(TextTable::Skill, skill.name, at("name"));
        for &line in &skill.description {
            refs.text(TextTable::Skill, line, at("description"));
        }
        if let Some(base) = skill.upgrade_of {
            refs.exists(Reference::Skill(base), at("upgrade_of"));
        }
        refs.slots(skill.effects.iter(), &at("effects"));
    });
    each(&data.monsters, |monster, at| {
        refs.text(TextTable::Monster, monster.name, at("name"));
        for skill in &monster.skills {
            refs.exists(Reference::Skill(skill.skill), at("skills"));
        }
        refs.slots(monster.effects.iter().map(|effect| &effect.effect), &at("effects"));
    });
    for option in data.shells.options() {
        refs.text(
            TextTable::Client,
            option.text,
            Location::file(SHELLS_FILE).field("option.text"),
        );
    }
    for option in data.cellons.options() {
        refs.text(
            TextTable::Client,
            option.text,
            Location::file(CELLONS_FILE).field("option.text"),
        );
    }
    let runes = Location::file(crate::source::RUNES_FILE).field("rune");
    for rune in data.runes.runes() {
        refs.slots(rune.tiers.iter(), &runes);
    }
    for design in data.tattoos.designs() {
        let at = Location::file(TATTOOS_FILE);
        refs.exists(Reference::Item(design.item), at.field("tattoo.item"));
        for &skill in &design.skills {
            refs.exists(Reference::Skill(skill), at.field("tattoo.skills"));
        }
    }
    for template in data.texts.templates().all() {
        let at = Location::file(TEMPLATES_FILE);
        refs.text(TextTable::BCard, template.text, at.field("bcard.text"));
        refs.text(TextTable::BCard, template.negative, at.field("bcard.negative"));
    }
}

/// The checks' state: the candidate and where problems go.
struct Refs<'a> {
    data: &'a Data,
    problems: &'a mut Vec<Problem>,
}

impl Refs<'_> {
    /// Refuses a reference to a definition the candidate does not hold.
    fn exists(&mut self, reference: Reference, location: Location) {
        let (kind, id, found) = match reference {
            Reference::Card(card) => (ContentKind::Card, u32::from(card.get()), self.data.cards.contains(card)),
            Reference::Skill(skill) => (
                ContentKind::Skill,
                u32::from(skill.get()),
                self.data.skills.contains(skill),
            ),
            Reference::Monster(monster) => (
                ContentKind::Monster,
                monster.get(),
                self.data.monsters.contains(monster),
            ),
            Reference::Item(item) => (ContentKind::Item, item.get(), self.data.items.contains(item)),
        };
        if !found {
            self.problems.push(Problem::new(location, Reason::Unknown { kind, id }));
        }
    }

    /// Refuses every definition a slot's decoded values name that the candidate does not hold (value formats 3, 4, 6
    /// and 7 of the catalogue: a card, a monster, a skill; `effects::Decoded::references`).
    fn slots<'s>(&mut self, slots: impl Iterator<Item = &'s Slot>, location: &Location) {
        for slot in slots {
            for reference in slot.references() {
                self.exists(reference, location.clone());
            }
        }
    }

    /// Refuses a text `uk` does not have.
    fn text(&mut self, table: TextTable, number: u32, location: Location) {
        let key = TextKey::new(table, number);
        if !self.data.texts.has(key) {
            self.problems.push(Problem::new(location, Reason::MissingText(key)));
        }
    }
}

/// Calls `check` with every definition of a table and a way to name a field of it (file, line, field).
fn each<D: Definition>(table: &ChunkedTable<D>, mut check: impl FnMut(&D, &dyn Fn(&'static str) -> Location))
where
    D::Id: NumberedId,
{
    for chunk in table.chunks() {
        each_in(chunk, &mut check);
    }
}

fn each_in<D: Definition>(chunk: &Arc<Chunk<D>>, check: &mut impl FnMut(&D, &dyn Fn(&'static str) -> Location)) {
    for (def, line) in chunk.located() {
        let at = |field: &'static str| Location::line(&*chunk.path, Some(line)).field(field);
        check(def, &at);
    }
}

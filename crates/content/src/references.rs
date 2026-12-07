//! The whole-candidate checks of the game data (`docs/spec/content/format.md` §3, "References", "Texts" and "Gaps"):
//! every definition a definition names exists in the candidate, and every text it names exists in `uk`. Each file was
//! checked alone when it was read; these run over every table at each prepare, reading the chunks in place (a lookup
//! each, no copy of a definition).
//!
//! The client's own data names texts its language files lack and monsters and cards its data lacks, so two of these
//! are reported, not refused: the names and descriptions of items, cards, skills and monsters and the BCard templates'
//! texts, and the definitions effect slots name ([`Gaps`]). A slot's missing definition is a gap only while the
//! version the candidate is made from already had it, as often: a change that removes a definition a slot still names,
//! or adds a slot naming one that does not exist, is refused (D67). A name a field holds by itself (a card on expiry,
//! a monster's skill, a skill's base, a tattoo design's item and skills, an option's text) is refused.

use crate::chunk::{Chunk, ChunkedTable, NumberedId};
use crate::data::{Data, Gaps};
use crate::kinds::effect::Slot;
use crate::problem::{Location, Problem, Reason};
use crate::reload::ContentKind;
use crate::source::{CELLONS_FILE, SHELLS_FILE, TATTOOS_FILE};
use crate::table::Definition;
use effects::Reference;
use ids::{TextKey, TextTable};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Lists every reference of `data` to a definition or a `uk` text it does not hold: refused, or reported in the
/// returned [`Gaps`]. `base` is the gaps of the version the candidate is made from (none for content read from
/// scratch: a folder, content built in code): a slot's missing definition is refused unless `base` already had it,
/// named by as many slots or more.
pub(crate) fn check(data: &Data, base: Option<&Gaps>, problems: &mut Vec<Problem>) -> Gaps {
    let mut refs = Refs {
        data,
        problems,
        texts: BTreeMap::new(),
        definitions: BTreeMap::new(),
    };
    each(&data.items, |item, at| {
        let attributes = item.attributes();
        refs.name(TextTable::Item, attributes.name);
        if let Some(description) = attributes.description {
            refs.name(TextTable::Item, description);
        }
        refs.slots(item.stats().effects.iter(), at, "effects");
    });
    each(&data.cards, |card, at| {
        refs.name(TextTable::Card, card.name);
        if let Some(description) = card.description {
            refs.name(TextTable::Card, description);
        }
        if let Some((expiry, _)) = card.on_expiry {
            refs.exists(Reference::Card(expiry), at("on_expiry.card"));
        }
        refs.slots(card.effects.iter().map(|slot| &slot.effect), at, "effects");
        refs.slots(card.side_effects.iter().map(|slot| &slot.effect), at, "side_effects");
    });
    each(&data.skills, |skill, at| {
        refs.name(TextTable::Skill, skill.name);
        for &line in &skill.description {
            refs.name(TextTable::Skill, line);
        }
        if let Some(base) = skill.upgrade_of {
            refs.exists(Reference::Skill(base), at("upgrade_of"));
        }
        refs.slots(skill.effects.iter(), at, "effects");
    });
    each(&data.monsters, |monster, at| {
        refs.name(TextTable::Monster, monster.name);
        for skill in &monster.skills {
            refs.exists(Reference::Skill(skill.skill), at("skills"));
        }
        refs.slots(monster.effects.iter().map(|effect| &effect.effect), at, "effects");
    });
    each(&data.drops, |drops, at| {
        refs.exists(Reference::Monster(drops.monster), at("id"));
        for drop in &drops.drops {
            refs.exists(Reference::Item(drop.item), at("drops"));
        }
    });
    for drop in data.map_drops.all() {
        let at = Location::file(crate::source::MAP_DROPS_FILE).field("drop.item");
        refs.exists(Reference::Item(drop.drop.item), at);
    }
    if data.progression.is_present() {
        let item = ids::ItemVnum::new(data.progression.revive().item);
        let at = Location::file(crate::source::PROGRESSION_FILE).field("revive.item");
        refs.exists(Reference::Item(item), at);
    }
    if data.specialists.is_present() {
        let at = Location::file(crate::source::SPECIALISTS_FILE);
        for wings in data.specialists.all_wings() {
            for card in data.specialists.wings(wings.design) {
                refs.exists(Reference::Card(card), at.field("wings.cards"));
            }
        }
        for &card in &data.specialists.points().no_drain_cards {
            refs.exists(
                Reference::Card(ids::CardId::new(card)),
                at.field("points.no_drain_cards"),
            );
        }
    }
    if data.companions.is_present() {
        companions(&mut refs, &data.companions);
    }
    let cardless_skills = specialist_skills(&mut refs, base);
    economy(&mut refs);
    social(&mut refs);
    let missing_dialogs = missing_dialogs(data);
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
        for line in rune.tiers.iter() {
            for reference in line.references() {
                refs.exists(reference, runes.clone());
            }
        }
    }
    for design in data.tattoos.designs() {
        let at = Location::file(TATTOOS_FILE);
        refs.exists(Reference::Item(design.item), at.field("tattoo.item"));
        for &skill in &design.skills {
            refs.exists(Reference::Skill(skill), at.field("tattoo.skills"));
        }
    }
    for template in data.texts.templates().all() {
        refs.name(TextTable::BCard, template.text);
        refs.name(TextTable::BCard, template.negative);
    }
    let Refs {
        texts,
        definitions,
        problems,
        ..
    } = refs;
    if let Some(base) = base {
        for (&(kind, id), (uses, location)) in &definitions {
            if base.definition_uses(kind, id) < *uses {
                problems.push(Problem::new(location.clone(), Reason::Unknown { kind, id }));
            }
        }
    }
    Gaps {
        cardless_skills,
        missing_dialogs,
        texts: texts.into_iter().collect(),
        definitions: definitions
            .into_iter()
            .map(|((kind, id), (uses, _))| (kind, id, uses))
            .collect(),
    }
}

/// The items, cards and monsters `companions.toml` names.
fn companions(refs: &mut Refs<'_>, companions: &crate::kinds::companion::Companions) {
    use crate::source::COMPANIONS_FILE;
    let at = Location::file(COMPANIONS_FILE);
    let revival = companions.revival();
    for (field, items) in [
        ("revival.pet_savers", &revival.pet_savers),
        ("revival.partner_savers", &revival.partner_savers),
        ("partner_gear.weapons", &companions.partner_gear().weapons),
        ("partner_gear.armours", &companions.partner_gear().armours),
    ] {
        for &item in items {
            refs.exists(Reference::Item(ids::ItemVnum::new(item)), at.field(field));
        }
    }
    let saver = ids::ItemVnum::new(revival.delayed_saver);
    refs.exists(Reference::Item(saver), at.field("revival.delayed_saver"));
    for card in &companions.doc().partner_card {
        if let Some(buff) = card.buff {
            refs.exists(Reference::Card(ids::CardId::new(buff)), at.field("partner_card.buff"));
        }
    }
    for row in &companions.doc().pet_buffs {
        let pet = ids::MonsterVnum::new(row.pet);
        refs.exists(Reference::Monster(pet), at.field("pet_buffs.pet"));
        for card in companions.pet_buffs(pet) {
            refs.exists(Reference::Card(card), at.field("pet_buffs.cards"));
        }
    }
}

/// A player specialist skill (a `specialist_level` above 0) whose `upgrade_type` is no player card's item `morph` (the
/// tie of a card's skills: card 900, item morph 1, has skills 800–810 of `upgrade_type` 1; task 6.3), and a partner
/// skill with an `upgrade_type` that is no partner card's (`format.md` §3, D111): the
/// client's own data has some, so, as the effect slots' missing definitions (D67), each is a gap while the version the
/// candidate is made from had it, and refused when a change makes a new one. Returns the gaps, sorted.
fn specialist_skills(refs: &mut Refs<'_>, base: Option<&Gaps>) -> Box<[ids::SkillVnum]> {
    use crate::kinds::skill::SkillKind;
    let mut player = std::collections::BTreeSet::new();
    let mut partner = std::collections::BTreeSet::new();
    for item in refs.data.items.iter() {
        if let Some(card) = item.stats().specialist {
            if card.partner {
                partner.insert(card.morph);
            } else if let Ok(morph) = u16::try_from(item.attributes().morph) {
                player.insert(morph);
            }
        }
    }
    let mut missing = Vec::new();
    let mut gaps = Vec::new();
    each(&refs.data.skills, |skill, at| {
        let named = match skill.kind {
            SkillKind::Player if skill.specialist_level > 0 => Some(&player),
            SkillKind::Partner if skill.upgrade_type != 0 => Some(&partner),
            _ => None,
        };
        if let Some(morphs) = named
            && !morphs.contains(&skill.upgrade_type)
        {
            let known = base.is_none_or(|base| base.cardless_skills.binary_search(&skill.id).is_ok());
            if known {
                gaps.push(skill.id);
                return;
            }
            missing.push(Problem::new(
                at("upgrade_type"),
                Reason::NoCard {
                    morph: skill.upgrade_type,
                },
            ));
        }
    });
    refs.problems.extend(missing);
    gaps.sort_unstable();
    gaps.into()
}

/// The whole-content checks of the economy data (format 5, `docs/spec/content/format.md` §3): every item, skill,
/// card, monster and NPC placement the shops, recipes and cost tables name exists; a shop stands on an NPC placement
/// of its own file's map; a recipe's producer placement is an NPC placement.
fn economy(refs: &mut Refs<'_>) {
    use crate::source::{EQUIPMENT_FILE, RECIPES_FILE, RUNES_FILE, SPECIALISTS_FILE};
    use ids::ItemVnum;
    let data = refs.data;
    // While a placements file is refused, its placements are missing: the shops and recipes on them are not checked
    // (the file's refusal says why).
    let spawns_refused = refs
        .problems
        .iter()
        .any(|problem| problem.location.file.starts_with(crate::source::SPAWNS_FOLDER));
    for (map, shop) in data.shops.iter() {
        let at = Location::file(crate::source::shops_path(map));
        let placed = data.spawns.get(shop.npc).is_some_and(|(on, _)| on == map);
        if !placed && !spawns_refused {
            refs.problems.push(Problem::new(
                at.field("shop.npc"),
                Reason::Unknown {
                    kind: ContentKind::Spawn,
                    id: shop.npc.get(),
                },
            ));
        }
        for row in shop.items.iter() {
            refs.exists(Reference::Item(row.item), at.field("shop.tab.items.item"));
        }
        for row in shop.skills.iter() {
            refs.exists(Reference::Skill(row.skill), at.field("shop.tab.skills"));
        }
    }
    let at = Location::file(RECIPES_FILE);
    for recipe in data.recipes.all() {
        refs.exists(Reference::Item(recipe.item), at.field("recipe.item"));
        for material in recipe.materials.iter() {
            refs.exists(Reference::Item(material.vnum()), at.field("recipe.materials"));
        }
        match recipe.producer {
            crate::kinds::recipe::Producer::Npc(npc) => {
                if data.spawns.get(npc).is_none() && !spawns_refused {
                    refs.problems.push(Problem::new(
                        at.field("recipe.npc"),
                        Reason::Unknown {
                            kind: ContentKind::Spawn,
                            id: npc.get(),
                        },
                    ));
                }
            }
            crate::kinds::recipe::Producer::NpcVnum(vnum) => {
                refs.exists(Reference::Monster(vnum), at.field("recipe.npc_vnum"));
            }
            crate::kinds::recipe::Producer::Item(item) => {
                refs.exists(Reference::Item(item), at.field("recipe.producer_item"));
            }
        }
    }
    let named: [(&str, Vec<(&'static str, u32)>); 6] = [
        (EQUIPMENT_FILE, data.upgrade_rules.items().collect()),
        (SHELLS_FILE, data.shells.items()),
        (RUNES_FILE, data.runes.items()),
        (CELLONS_FILE, data.cellons.items()),
        (TATTOOS_FILE, data.tattoos.items()),
        (SPECIALISTS_FILE, data.specialists.card_items()),
    ];
    for (file, items) in named {
        let at = Location::file(file);
        for (field, item) in items {
            refs.exists(Reference::Item(ItemVnum::new(item)), at.field(field));
        }
    }
    let at = Location::file(SPECIALISTS_FILE);
    for (field, card) in data.specialists.card_buffs() {
        refs.exists(Reference::Card(ids::CardId::new(card)), at.field(field));
    }
}

/// The whole-content checks of the social and economy rules (format 6, `docs/spec/content/format.md` §3): every item
/// `social.toml`, `families.toml` and `bazaar.toml` name exists (when the file does); a family upgrade item's
/// prerequisite is an upgrade item of its kind one level below, and `families.toml` gives every upgrade item's kind and
/// level a value.
fn social(refs: &mut Refs<'_>) {
    use crate::kinds::family::FamilyUpgradeItem;
    use crate::source::{BAZAAR_FILE, FAMILIES_FILE, SOCIAL_FILE};
    use ids::ItemVnum;
    let data = refs.data;
    let social = data.social_rules.is_present().then(|| data.social_rules.items());
    let families = data.family_rules.is_present().then(|| data.family_rules.items());
    let bazaar = data.bazaar_rules.is_present().then(|| data.bazaar_rules.items());
    let named = (social.into_iter().flatten().map(|named| (SOCIAL_FILE, named)))
        .chain(families.into_iter().flatten().map(|named| (FAMILIES_FILE, named)))
        .chain(bazaar.into_iter().flatten().map(|named| (BAZAAR_FILE, named)));
    for (file, (field, item)) in named {
        refs.exists(Reference::Item(ItemVnum::new(item)), Location::file(file).field(field));
    }
    let upgrade = |vnum: ItemVnum| -> Option<FamilyUpgradeItem> {
        data.items.get(vnum).and_then(|item| item.attributes().family_upgrade)
    };
    let mut problems = Vec::new();
    each(&data.items, |item, at| {
        let Some(this) = item.attributes().family_upgrade else {
            return;
        };
        if let Some(before) = this.requires() {
            let chained = upgrade(before)
                .is_some_and(|before| before.kind == this.kind && before.level.checked_add(1) == Some(this.level));
            if !chained {
                let reason = Reason::Unknown {
                    kind: ContentKind::Item,
                    id: before.get(),
                };
                problems.push(Problem::new(at("family_upgrade.requires"), reason));
            }
        }
        if data.family_rules.is_present() && data.family_rules.upgrade_value(this.kind, this.level).is_none() {
            let name = format!("{} level {}", this.kind.name(), this.level);
            problems.push(Problem::new(at("family_upgrade"), Reason::UnknownName(name)));
        }
    });
    refs.problems.append(&mut problems);
}

/// The dialogs NPC placements name that `dialogs.toml` lacks (none when it has no dialog): reported, not refused.
fn missing_dialogs(data: &Data) -> Box<[u32]> {
    if data.dialogs.all().is_empty() {
        return Box::default();
    }
    let mut missing: Vec<u32> = data
        .spawns
        .iter()
        .flat_map(|file| file.npcs().iter())
        .filter_map(|npc| npc.npc.dialog)
        .filter(|&dialog| data.dialogs.get(dialog).is_none())
        .collect();
    missing.sort_unstable();
    missing.dedup();
    missing.into()
}

/// The checks' state: the candidate and where problems go.
struct Refs<'a> {
    data: &'a Data,
    problems: &'a mut Vec<Problem>,
    /// Texts `uk` lacks that definitions name, with their uses.
    texts: BTreeMap<TextKey, u32>,
    /// Definitions effect slots name that the candidate lacks, with their uses and the first slot naming each.
    definitions: BTreeMap<(ContentKind, u32), (u32, Location)>,
}

impl Refs<'_> {
    /// Refuses a reference to a definition the candidate does not hold.
    fn exists(&mut self, reference: Reference, location: Location) {
        if let Some((kind, id)) = self.missing(reference) {
            self.problems.push(Problem::new(location, Reason::Unknown { kind, id }));
        }
    }

    /// The kind and ID of a referenced definition the candidate does not hold.
    fn missing(&self, reference: Reference) -> Option<(ContentKind, u32)> {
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
        (!found).then_some((kind, id))
    }

    /// Lists every definition a slot's decoded values name that the candidate does not hold (value formats 3, 4, 6
    /// and 7 of the catalogue: a card, a monster, a skill; `effects::Decoded::references`), with the first slot's
    /// place (`at` the definition's `field`).
    fn slots<'s>(
        &mut self,
        slots: impl Iterator<Item = &'s Slot>,
        at: &dyn Fn(&'static str) -> Location,
        field: &'static str,
    ) {
        for slot in slots {
            for reference in slot.references() {
                if let Some(missing) = self.missing(reference) {
                    self.definitions.entry(missing).or_insert_with(|| (0, at(field))).0 += 1;
                }
            }
        }
    }

    /// Reports a name or a description `uk` does not have.
    fn name(&mut self, table: TextTable, number: u32) {
        let key = TextKey::new(table, number);
        if !self.data.texts.has(key) {
            *self.texts.entry(key).or_default() += 1;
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

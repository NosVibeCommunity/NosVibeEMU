//! The tables format 5 adds to `specialists.toml` (decisions D138, D139 and D150 of `docs/plan/phase-7.md`): the
//! card upgrade +1 to +20 with its scrolls, free scrolls and sigil; card groups and the souls and stones they spend;
//! perfection; the buffs of +18 to +20; the +20 blessing; the wings items and looks. Converted once from the
//! reference data (D69's rule). The point caps above +15 and the rows above level 100 are rows of the existing
//! `[free_points]`, `[costs]` and `[effects]` tables. Every rate is in parts of 10,000.

use crate::kinds::cost::{
    Material, check_materials, check_never_falling, check_range, check_rates, check_rising, materials_bytes,
};
use crate::problem::{Location, Problem, Reason};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The highest card upgrade (the client's +20; `specialist::MAX_UPGRADE`).
pub const MAX_CARD_UPGRADE: u8 = 20;

/// The most perfections a card takes, and the most a perfection value reaches (D139: none passes 50).
pub const PERFECTION_LIMITS: [u16; 2] = [100, 50];

/// The card tables of format 5, as written and as kept (rows sorted by the check).
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CardUpgrades {
    /// `[[card_group]]`: named sets of cards the souls and stones apply to.
    #[serde(default)]
    pub card_group: Vec<CardGroup>,
    /// `[[upgrade]]`: an attempt on a card at `upgrade`.
    #[serde(default)]
    pub upgrade: Vec<CardUpgradeStep>,
    /// `[[free_scroll]]`: the scrolls that upgrade their own cards for free (`up_gr 35`, `38`, `42`).
    #[serde(default)]
    pub free_scroll: Vec<FreeScroll>,
    /// `[sigil]`: the item that upgrades a card below `below` as a protected free attempt.
    #[serde(default)]
    pub sigil: Sigil,
    /// `revival`: the items that bring a destroyed card back (council P7B U11).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revival: Vec<u32>,
    /// `[[perfection]]`: an attempt on a card with `from` to `to` perfections.
    #[serde(default)]
    pub perfection: Vec<PerfectionStep>,
    /// `[perfection_weights]`: how often each value is drawn.
    #[serde(default)]
    pub perfection_weights: PerfectionWeights,
    /// `[perfection_effects]`: what one perfection point of each value gives on the transformed sheet.
    #[serde(default)]
    pub perfection_effects: PerfectionEffects,
    /// `[[stones]]`: the stone a group's cards spend on perfection.
    #[serde(default)]
    pub stones: Vec<CardStones>,
    /// `[[upgrade_buff]]`: the buff of a card at an upgrade, while transformed.
    #[serde(default)]
    pub upgrade_buff: Vec<UpgradeBuff>,
    /// `[blessing]`: the +20 dragon blessing.
    #[serde(default)]
    pub blessing: Blessing,
    /// `[[wings_item]]`: items that give a card a random wings look.
    #[serde(default)]
    pub wings_item: Vec<WingsItem>,
    /// `[[wings_look]]`: the look of each wings design.
    #[serde(default)]
    pub wings_look: Vec<WingsLook>,
}

/// `[[card_group]]`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CardGroup {
    /// Its name, unique.
    pub name: String,
    /// Its cards (items).
    pub cards: Vec<u32>,
}

/// `[[upgrade]]` of `specialists.toml`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CardUpgradeStep {
    /// The card's upgrade before the attempt.
    pub upgrade: u8,
    /// The card level it needs.
    #[serde(default)]
    pub level: u8,
    /// The rate of success.
    pub success: u16,
    /// The rate of destruction (`specialist.destroyed`).
    #[serde(default)]
    pub destroy: u16,
    /// The gold.
    pub gold: u32,
    /// The materials every card spends (feathers, crystals).
    #[serde(default)]
    pub materials: Vec<Material>,
    /// The souls, by card group (kept when protected).
    #[serde(default)]
    pub souls: Vec<GroupMaterial>,
    /// The scrolls that protect this step, tried in order (the limited copy first).
    #[serde(default)]
    pub scrolls: Vec<u32>,
}

/// A material a group's cards spend: `{ group = "a", item = 2283, amount = 2 }`; every card when `group` is absent.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GroupMaterial {
    /// The card group; every card when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The item.
    pub item: u32,
    /// How many.
    pub amount: u16,
}

/// `[[free_scroll]]`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FreeScroll {
    /// The `up_gr` type it is used with.
    pub kind: u8,
    /// The scroll.
    pub item: u32,
    /// The cards it upgrades (only these: not the reference's any card).
    pub cards: Vec<u32>,
}

/// `[sigil]`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Sigil {
    /// The sigil item (0: none).
    #[serde(default)]
    pub item: u32,
    /// It upgrades cards below this upgrade.
    #[serde(default)]
    pub below: u8,
}

/// `[[perfection]]`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PerfectionStep {
    /// The lowest perfection count of the range.
    pub from: u16,
    /// The highest.
    pub to: u16,
    /// The gold.
    pub gold: u32,
    /// The stones of the card's group.
    pub stones: u16,
    /// The rate of success.
    pub success: u16,
    /// The points a success adds, `[least, most]`.
    pub points: [u8; 2],
}

/// `[perfection_weights]`: the weight of each value (D139: attack, defence, element, HP/MP 4; resistances 1).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PerfectionWeights {
    /// Attack.
    #[serde(default)]
    pub attack: u16,
    /// Defence.
    #[serde(default)]
    pub defence: u16,
    /// Element.
    #[serde(default)]
    pub element: u16,
    /// HP and MP.
    #[serde(default)]
    pub hp_mp: u16,
    /// Fire resistance.
    #[serde(default)]
    pub fire: u16,
    /// Water resistance.
    #[serde(default)]
    pub water: u16,
    /// Light resistance.
    #[serde(default)]
    pub light: u16,
    /// Dark resistance.
    #[serde(default)]
    pub dark: u16,
}

impl PerfectionWeights {
    /// The weights in the order of the card's eight perfection values.
    #[must_use]
    pub const fn in_order(&self) -> [u16; 8] {
        [
            self.attack,
            self.defence,
            self.element,
            self.hp_mp,
            self.fire,
            self.water,
            self.light,
            self.dark,
        ]
    }
}

/// `[perfection_effects]`: what one point of a perfection value gives while transformed (D139: attack × 10 damage,
/// defence × 10 defences, element × 1 rate, HP/MP × 100 HP and MP, a resistance × 1).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PerfectionEffects {
    /// Damage (least and most) per attack point.
    #[serde(default)]
    pub attack: u16,
    /// Defence (melee, ranged and magic) per defence point.
    #[serde(default)]
    pub defence: u16,
    /// Element rate per element point.
    #[serde(default)]
    pub element: u16,
    /// Maximum HP and MP per HP/MP point.
    #[serde(default)]
    pub hp_mp: u16,
    /// The resistance per point of each of the four resistance values.
    #[serde(default)]
    pub resistance: u16,
}

impl PerfectionEffects {
    /// The multiplier of each perfection value, in the card's order (attack, defence, element, HP/MP, fire, water,
    /// light, shadow).
    #[must_use]
    pub const fn in_order(&self) -> [u16; 8] {
        let r = self.resistance;
        [self.attack, self.defence, self.element, self.hp_mp, r, r, r, r]
    }
}

/// `[[stones]]`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CardStones {
    /// The card group.
    pub group: String,
    /// The stone.
    pub item: u32,
}

/// `[[upgrade_buff]]`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct UpgradeBuff {
    /// The card upgrade.
    pub upgrade: u8,
    /// The buff card.
    pub card: u16,
}

/// `[blessing]`: the gem items that set a +20 card's element, and the blessing card of each element.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Blessing {
    /// The card upgrade the blessing needs.
    #[serde(default)]
    pub upgrade: u8,
    /// The gems: `{ item = 9288, element = 1 }`.
    #[serde(default)]
    pub gem: Vec<BlessingGem>,
    /// The blessing card of each element: `{ element = 1, card = 943 }`; element 0, a card without a gem (the reference
    /// blesses every +20 card: 942 without a gem).
    #[serde(default)]
    pub card: Vec<BlessingCard>,
}

/// A row of `[blessing] gem`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BlessingGem {
    /// The gem item.
    pub item: u32,
    /// The element it sets (the item elements, 1 to 4).
    pub element: u8,
}

/// A row of `[blessing] card`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BlessingCard {
    /// The element the gem set, 0 for none.
    pub element: u8,
    /// The buff card.
    pub card: u16,
    /// The buff its dragon's extra hit gives its holder (`breath`, 0 for none: the neutral dragon gives none).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub breath: u16,
}

const fn is_zero(value: &u16) -> bool {
    *value == 0
}

/// `[[wings_item]]`: an item that sets only the look, drawn among its designs.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WingsItem {
    /// The item.
    pub item: u32,
    /// The designs it draws from, `[first, last]` (the reference draws one past its last: not copied).
    pub designs: [u8; 2],
    /// The designs the card must show to use it, `[first, last]` (the retro and mecha colour changers: only on those
    /// wings); every design when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<[u8; 2]>,
}

/// `[[wings_look]]`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WingsLook {
    /// The design.
    pub design: u8,
    /// The look item the client shows.
    pub look: u32,
}

impl CardUpgrades {
    /// The upgrade row of a card at `upgrade`.
    #[must_use]
    pub fn upgrade_step(&self, upgrade: u8) -> Option<&CardUpgradeStep> {
        self.upgrade
            .binary_search_by_key(&upgrade, |row| row.upgrade)
            .ok()
            .and_then(|at| self.upgrade.get(at))
    }

    /// Whether a card group holds a card.
    #[must_use]
    pub fn in_group(&self, group: &str, card: ids::ItemVnum) -> bool {
        self.card_group
            .iter()
            .find(|row| row.name == group)
            .is_some_and(|row| row.cards.contains(&card.get()))
    }

    /// The souls a card spends at a step: the rows of its groups and those for every card.
    pub fn souls<'a>(&'a self, step: &'a CardUpgradeStep, card: ids::ItemVnum) -> impl Iterator<Item = Material> + 'a {
        step.souls
            .iter()
            .filter(move |row| row.group.as_deref().is_none_or(|group| self.in_group(group, card)))
            .map(|row| Material {
                item: row.item,
                amount: row.amount,
            })
    }

    /// The perfection row of a card with `count` perfections.
    #[must_use]
    pub fn perfection_step(&self, count: u16) -> Option<&PerfectionStep> {
        self.perfection.iter().find(|row| (row.from..=row.to).contains(&count))
    }

    /// The stone a card spends on perfection.
    #[must_use]
    pub fn stone(&self, card: ids::ItemVnum) -> Option<ids::ItemVnum> {
        self.stones
            .iter()
            .find(|row| self.in_group(&row.group, card))
            .map(|row| ids::ItemVnum::new(row.item))
    }

    /// The free scroll of an `up_gr` type.
    #[must_use]
    pub fn free_scroll(&self, kind: u8) -> Option<&FreeScroll> {
        self.free_scroll.iter().find(|row| row.kind == kind)
    }

    /// The buff of a card at an upgrade.
    #[must_use]
    pub fn upgrade_buff(&self, upgrade: u8) -> Option<ids::CardId> {
        self.upgrade_buff
            .iter()
            .find(|row| row.upgrade == upgrade)
            .map(|row| ids::CardId::new(row.card))
    }

    /// The blessing card of a card at `upgrade` whose gem set `element` (0: none): the element's row, else the row of
    /// element 0; none below the blessing's upgrade, or without a `[blessing]`.
    #[must_use]
    pub fn blessing_card(&self, upgrade: u8, element: u8) -> Option<ids::CardId> {
        let blessing = &self.blessing;
        if blessing.upgrade == 0 || upgrade < blessing.upgrade {
            return None;
        }
        let row = |element| blessing.card.iter().find(|row| row.element == element);
        row(element).or_else(|| row(0)).map(|row| ids::CardId::new(row.card))
    }

    /// The buff a dragon's extra hit gives its holder when it comes from the blessing card `card` (its row's
    /// `breath`); none for another card, or a row without one.
    #[must_use]
    pub fn blessing_breath(&self, card: ids::CardId) -> Option<ids::CardId> {
        self.blessing
            .card
            .iter()
            .find(|row| row.card == card.get() && row.breath != 0)
            .map(|row| ids::CardId::new(row.breath))
    }

    /// The element a blessing gem sets.
    #[must_use]
    pub fn gem_element(&self, item: ids::ItemVnum) -> Option<u8> {
        self.blessing
            .gem
            .iter()
            .find(|row| row.item == item.get())
            .map(|row| row.element)
    }

    /// The wings item `item`'s row (an item that sets only the look).
    #[must_use]
    pub fn wings_item(&self, item: ids::ItemVnum) -> Option<&WingsItem> {
        self.wings_item.iter().find(|row| row.item == item.get())
    }

    /// The sigil, when the content has one.
    #[must_use]
    pub fn sigil_item(&self) -> Option<ids::ItemVnum> {
        (self.sigil.item != 0).then(|| ids::ItemVnum::new(self.sigil.item))
    }

    /// The look of a wings design.
    #[must_use]
    pub fn wings_look(&self, design: u8) -> Option<ids::ItemVnum> {
        self.wings_look
            .iter()
            .find(|row| row.design == design)
            .map(|row| ids::ItemVnum::new(row.look))
    }

    /// Every item the tables name, with its field (for the whole-content check).
    pub(crate) fn items(&self, out: &mut Vec<(&'static str, u32)>) {
        let mut push = |field, item| {
            if item != 0 {
                out.push((field, item));
            }
        };
        for group in &self.card_group {
            group.cards.iter().for_each(|&card| push("card_group.cards", card));
        }
        for row in &self.upgrade {
            row.materials.iter().for_each(|m| push("upgrade.materials", m.item));
            row.souls.iter().for_each(|m| push("upgrade.souls", m.item));
            row.scrolls.iter().for_each(|&item| push("upgrade.scrolls", item));
        }
        for row in &self.free_scroll {
            push("free_scroll.item", row.item);
            row.cards.iter().for_each(|&card| push("free_scroll.cards", card));
        }
        push("sigil.item", self.sigil.item);
        self.revival.iter().for_each(|&item| push("revival", item));
        self.stones.iter().for_each(|row| push("stones.item", row.item));
        self.blessing.gem.iter().for_each(|row| push("blessing.gem", row.item));
        self.wings_item.iter().for_each(|row| push("wings_item.item", row.item));
        self.wings_look.iter().for_each(|row| push("wings_look.look", row.look));
    }

    /// Every buff card the tables name, with its field.
    pub(crate) fn cards(&self) -> impl Iterator<Item = (&'static str, u16)> + '_ {
        self.upgrade_buff
            .iter()
            .map(|row| ("upgrade_buff.card", row.card))
            .chain(self.blessing.card.iter().map(|row| ("blessing.card", row.card)))
            .chain(
                self.blessing
                    .card
                    .iter()
                    .filter(|row| row.breath != 0)
                    .map(|row| ("blessing.card.breath", row.breath)),
            )
    }

    pub(crate) fn heap_bytes(&self) -> usize {
        size_of_val(&*self.card_group)
            + self
                .card_group
                .iter()
                .map(|group| group.name.len() + size_of_val(&*group.cards))
                .sum::<usize>()
            + size_of_val(&*self.upgrade)
            + self
                .upgrade
                .iter()
                .map(|row| {
                    materials_bytes(&row.materials)
                        + size_of_val(&*row.souls)
                        + row
                            .souls
                            .iter()
                            .map(|soul| soul.group.as_ref().map_or(0, String::len))
                            .sum::<usize>()
                        + size_of_val(&*row.scrolls)
                })
                .sum::<usize>()
            + size_of_val(&*self.free_scroll)
            + self
                .free_scroll
                .iter()
                .map(|row| size_of_val(&*row.cards))
                .sum::<usize>()
            + size_of_val(&*self.perfection)
            + size_of_val(&*self.stones)
            + self.stones.iter().map(|row| row.group.len()).sum::<usize>()
            + size_of_val(&*self.upgrade_buff)
            + size_of_val(&*self.blessing.gem)
            + size_of_val(&*self.blessing.card)
            + size_of_val(&*self.wings_item)
            + size_of_val(&*self.wings_look)
    }

    /// Checked: group names unique; the upgrade rows by rising upgrade below [`MAX_CARD_UPGRADE`], `success +
    /// destroy` at most 10,000, the gold never falling, each soul's group named; free scrolls each `up_gr` type once
    /// with a card; the perfection ranges rising and within [`PERFECTION_LIMITS`], each with stones and its points
    /// `[least, most]` above 0; the weights not all 0; each stone's group named; the buffs' upgrades 1 to +20 once;
    /// the blessing gems' elements 1 to 4, its cards' 0 (no gem) to 4; the wings items' designs in order. Sorts the rows.
    pub(crate) fn check(&mut self, location: &Location, problems: &mut Vec<Problem>) {
        let mut names = BTreeSet::new();
        for group in &self.card_group {
            if !names.insert(group.name.as_str()) {
                problems.push(Problem::new(
                    location.field("card_group.name"),
                    Reason::DuplicateName(group.name.clone()),
                ));
            }
            if group.cards.is_empty() {
                problems.push(Problem::new(location.field("card_group.cards"), Reason::Missing));
            }
        }
        let named = |group: &str| names.contains(group);
        self.upgrade.sort_by_key(|row| row.upgrade);
        let at = location.field("upgrade");
        check_rising(self.upgrade.iter().map(|row| row.upgrade), &at, problems);
        check_never_falling(self.upgrade.iter().map(|row| row.gold), &at, problems);
        for row in &self.upgrade {
            check_range(
                i64::from(row.upgrade),
                0,
                i64::from(MAX_CARD_UPGRADE) - 1,
                &at,
                problems,
            );
            check_rates(&[row.success, row.destroy], &at, problems);
            check_materials(&row.materials, &at, problems);
            for soul in &row.souls {
                if soul.amount == 0 {
                    problems.push(Problem::new(location.field("upgrade.souls"), Reason::Zero));
                }
                if let Some(group) = &soul.group
                    && !named(group)
                {
                    problems.push(Problem::new(
                        location.field("upgrade.souls"),
                        Reason::UnknownName(group.clone()),
                    ));
                }
            }
        }
        let mut kinds = BTreeSet::new();
        for row in &self.free_scroll {
            if !kinds.insert(row.kind) {
                problems.push(Problem::new(
                    location.field("free_scroll.kind"),
                    Reason::DuplicateName(format!("up_gr {}", row.kind)),
                ));
            }
            if row.cards.is_empty() {
                problems.push(Problem::new(location.field("free_scroll.cards"), Reason::Missing));
            }
        }
        self.perfection.sort_by_key(|row| row.from);
        let at = location.field("perfection");
        check_rising(self.perfection.iter().map(|row| row.from), &at, problems);
        let mut below: Option<u16> = None;
        for row in &self.perfection {
            if row.from > row.to {
                problems.push(Problem::new(
                    at.clone(),
                    Reason::Inverted {
                        min: i64::from(row.from),
                        max: i64::from(row.to),
                    },
                ));
            }
            if let Some(below) = below
                && row.from <= below
            {
                problems.push(Problem::new(
                    at.clone(),
                    Reason::OutOfRange {
                        value: i64::from(row.from),
                        least: i64::from(below) + 1,
                        most: i64::from(PERFECTION_LIMITS[0]),
                    },
                ));
            }
            below = Some(row.to);
            check_range(i64::from(row.to), 0, i64::from(PERFECTION_LIMITS[0]) - 1, &at, problems);
            if row.stones == 0 {
                problems.push(Problem::new(location.field("perfection.stones"), Reason::Zero));
            }
            check_rates(&[row.success], &at, problems);
            let [least, most] = row.points;
            if least == 0 || least > most {
                problems.push(Problem::new(
                    location.field("perfection.points"),
                    Reason::Inverted {
                        min: i64::from(least),
                        max: i64::from(most),
                    },
                ));
            }
        }
        if !self.perfection.is_empty() && self.perfection_weights.in_order().iter().all(|&weight| weight == 0) {
            problems.push(Problem::new(location.field("perfection_weights"), Reason::NoDraw));
        }
        if !self.perfection.is_empty() && self.perfection_effects.in_order().iter().all(|&effect| effect == 0) {
            problems.push(Problem::new(location.field("perfection_effects"), Reason::Missing));
        }
        if !self.perfection.is_empty() && self.stones.is_empty() {
            problems.push(Problem::new(location.field("stones"), Reason::Missing));
        }
        for row in &self.stones {
            if !named(&row.group) {
                problems.push(Problem::new(
                    location.field("stones.group"),
                    Reason::UnknownName(row.group.clone()),
                ));
            }
        }
        self.upgrade_buff.sort_by_key(|row| row.upgrade);
        let at = location.field("upgrade_buff");
        check_rising(self.upgrade_buff.iter().map(|row| row.upgrade), &at, problems);
        for row in &self.upgrade_buff {
            check_range(i64::from(row.upgrade), 1, i64::from(MAX_CARD_UPGRADE), &at, problems);
        }
        let at = location.field("blessing");
        for row in &self.blessing.gem {
            check_range(i64::from(row.element), 1, 4, &at, problems);
        }
        for row in &self.blessing.card {
            check_range(i64::from(row.element), 0, 4, &at, problems);
        }
        for row in &self.wings_item {
            for (field, range) in [
                ("wings_item.designs", Some(row.designs)),
                ("wings_item.needs", row.needs),
            ] {
                let Some([first, last]) = range else { continue };
                if first == 0 || first > last {
                    problems.push(Problem::new(
                        location.field(field),
                        Reason::Inverted {
                            min: i64::from(first),
                            max: i64::from(last),
                        },
                    ));
                }
            }
        }
        self.wings_look.sort_by_key(|row| row.design);
        check_rising(
            self.wings_look.iter().map(|row| row.design),
            &location.field("wings_look"),
            problems,
        );
    }
}

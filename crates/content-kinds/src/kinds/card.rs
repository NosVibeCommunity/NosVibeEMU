//! The `card` kind: buff cards (`cards/<nn>.toml`, `[[card]]`; `docs/spec/content/format.md` §2). Read by item and
//! monster validation and the stat sheet now; Phase 5's buffs pin them.

use crate::kinds::effect::{CardEffectDoc, Slot, slot};
use crate::kinds::item::{Element, Unknown, unknown};
use crate::problem::{Location, Problem, Reason};
use crate::table::{Definition, Same};
use effects::{CardBlock, Container, Coverage};
use ids::CardId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The most slots of a card's `effects` (from the start) and `side_effects` (after the delay). Source: catalogue §0;
/// reference server, card definition.
pub const CARD_EFFECTS: [usize; 2] = [3, 2];

/// A card document as written.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CardDoc {
    /// Its number (`CardId`).
    pub id: u16,
    /// Its name: a key of `texts/<lang>/card.txt`.
    pub name: u32,
    /// Its description: a key of the same table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<u32>,
    /// Its level (a card of a higher level of the same group replaces it).
    #[serde(default)]
    pub level: u8,
    /// Its group (-1: none).
    #[serde(default)]
    pub group: i32,
    /// The client's icon.
    #[serde(default)]
    pub icon: u32,
    /// The effect the client shows while it runs.
    #[serde(default)]
    pub visual_effect: i32,
    /// How long it runs, as the client stores it (tenths of a second; -1 in the client's data: open question).
    #[serde(default)]
    pub duration: i32,
    /// Whether it is good, bad or neutral for its holder.
    #[serde(default)]
    pub disposition: Disposition,
    /// Its category (what can remove it).
    #[serde(default)]
    pub category: Category,
    /// Its element.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element: Option<Element>,
    /// A partner skill card's level.
    #[serde(default)]
    pub partner_level: u8,
    /// Runs without a duration.
    #[serde(default)]
    pub constant: bool,
    /// Survives a logout with its time left, and a death (server data: the reference server's one-hour item buffs;
    /// `docs/spec/combat/buffs.md` §5).
    #[serde(default, skip_serializing_if = "is_false")]
    pub saved: bool,
    /// Survives its holder's death (server data: the reference server's buffs kept at death; every `saved` card is).
    #[serde(default, skip_serializing_if = "is_false")]
    pub kept_on_death: bool,
    /// Survives a specialist change, transforming or turning back (server data: the reference server's buffs kept
    /// then; decision D114 of `docs/plan/phase-6.md`); every `saved` and `kept_on_death` card does too.
    #[serde(default, skip_serializing_if = "is_false")]
    pub kept_on_specialist_change: bool,
    /// The delay before its side effects start, as the client stores it.
    #[serde(default)]
    pub side_effects_delay: u32,
    /// The card it applies when it expires, and the chance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_expiry: Option<OnExpiry>,
    /// Its BCards from the start, at most 3.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<CardEffectDoc>,
    /// Its BCards after the delay, at most 2.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub side_effects: Vec<CardEffectDoc>,
    /// The client's values no source explains, by row.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unknown: BTreeMap<String, Vec<i64>>,
}

/// Whether a card is good, bad or neutral for its holder.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Disposition {
    /// Good.
    #[default]
    Good,
    /// Bad.
    Bad,
    /// Neutral.
    Neutral,
}

/// A card's category. Source: reference server, card definition (`category`: none, magic, disease, poison).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// None.
    #[default]
    None,
    /// Magic.
    Magic,
    /// Disease.
    Disease,
    /// Poison.
    Poison,
}

/// A card applied when another expires.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct OnExpiry {
    /// The card.
    pub card: u16,
    /// The chance, in percent.
    #[serde(default)]
    pub chance: u8,
}

/// A card slot: its interval and chance as stored, and the decoded slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CardSlot {
    /// The interval, as stored.
    pub interval: u16,
    /// The chance, as stored.
    pub chance: i32,
    /// The BCard and what it decodes to.
    pub effect: Slot,
}

/// A buff card definition. Not `Clone`: live state holds its [`CardId`].
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CardDef {
    /// Its number.
    pub id: CardId,
    /// Its name: a key of the card text table.
    pub name: u32,
    /// Its description.
    pub description: Option<u32>,
    /// Its level.
    pub level: u8,
    /// Its group.
    pub group: i32,
    /// The client's icon.
    pub icon: u32,
    /// The effect shown.
    pub visual_effect: i32,
    /// Its duration as stored.
    pub duration: i32,
    /// Good, bad or neutral.
    pub disposition: Disposition,
    /// Its category.
    pub category: Category,
    /// Its element.
    pub element: Option<Element>,
    /// A partner skill card's level.
    pub partner_level: u8,
    /// Runs without a duration.
    pub constant: bool,
    /// Survives a logout and a death.
    pub saved: bool,
    /// Survives a death.
    pub kept_on_death: bool,
    /// Survives a specialist change (so does every saved or kept-on-death card).
    pub kept_on_specialist_change: bool,
    /// The delay of its side effects, as stored.
    pub side_effects_delay: u32,
    /// The card it applies when it expires.
    pub on_expiry: Option<(CardId, u8)>,
    /// Its slots from the start.
    pub effects: Box<[CardSlot]>,
    /// Its slots after the delay.
    pub side_effects: Box<[CardSlot]>,
    /// The client's values no source explains.
    pub unknown: Unknown,
}

impl CardDef {
    /// The definition of a document, or its problems (the card it names on expiry and the definitions its slots name
    /// are checked with the whole candidate).
    pub fn check(
        doc: &CardDoc,
        location: &Location,
        coverage: &mut Coverage,
        problems: &mut Vec<Problem>,
    ) -> Option<Self> {
        let before = problems.len();
        let mut blocks = [Vec::new(), Vec::new()];
        let written = [&doc.effects, &doc.side_effects];
        let names = ["effects", "side_effects"];
        for (((block, docs), field), (most, kind)) in blocks.iter_mut().zip(written).zip(names).zip(
            CARD_EFFECTS
                .into_iter()
                .zip([CardBlock::Effects, CardBlock::SideEffects]),
        ) {
            if docs.len() > most {
                problems.push(Problem::new(location.field(field), Reason::TooMany { most }));
                continue;
            }
            for effect in docs {
                let container = Container::Card {
                    block: kind,
                    interval: effect.interval,
                };
                let raw = (
                    effect.bcard.as_str(),
                    effect.first,
                    effect.second,
                    effect.scale,
                    effect.second_scale,
                );
                if let Some(decoded) = slot(raw, 0, container, location, field, coverage, problems) {
                    block.push(CardSlot {
                        interval: effect.interval,
                        chance: effect.chance,
                        effect: decoded,
                    });
                }
            }
        }
        if problems.len() != before {
            return None;
        }
        let [effects, side_effects] = blocks;
        Some(Self {
            id: CardId::new(doc.id),
            name: doc.name,
            description: doc.description,
            level: doc.level,
            group: doc.group,
            icon: doc.icon,
            visual_effect: doc.visual_effect,
            duration: doc.duration,
            disposition: doc.disposition,
            category: doc.category,
            element: doc.element,
            partner_level: doc.partner_level,
            constant: doc.constant,
            saved: doc.saved,
            kept_on_death: doc.kept_on_death || doc.saved,
            kept_on_specialist_change: doc.kept_on_specialist_change || doc.kept_on_death || doc.saved,
            side_effects_delay: doc.side_effects_delay,
            on_expiry: doc.on_expiry.map(|expiry| (CardId::new(expiry.card), expiry.chance)),
            effects: effects.into(),
            side_effects: side_effects.into(),
            unknown: unknown(&doc.unknown),
        })
    }

    /// Every slot, the effects first.
    pub fn slots(&self) -> impl Iterator<Item = &CardSlot> {
        self.effects.iter().chain(self.side_effects.iter())
    }
}

impl crate::chunk::HeapBytes for CardDef {
    fn heap_bytes(&self) -> usize {
        size_of_val(&*self.effects) + size_of_val(&*self.side_effects) + crate::chunk::unknown_bytes(&self.unknown)
    }
}

impl Definition for CardDef {
    type Id = CardId;

    fn id(&self) -> CardId {
        self.id
    }
}

impl Same for CardDef {
    fn same(&self, other: &Self) -> bool {
        self == other
    }
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if takes a reference"
)]
const fn is_false(value: &bool) -> bool {
    !*value
}

/// A file of card documents.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardFile {
    #[serde(default)]
    pub card: Vec<toml::Spanned<CardDoc>>,
}

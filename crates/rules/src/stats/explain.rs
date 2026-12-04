//! [`explain`]: a contribution in the client's own words (`docs/spec/stats/sheet.md` §6; plan D64, "Texts").
//!
//! Rendering allocates and runs only for the stats API and `$stats`, never on the game path.

use core::fmt::Write as _;

use content::parts::{Cards, Skills, Texts};
use content::{Content, Lang, ReadsNow, TemplateText, View};
use effects::{BCardId, RawBCard, Reference, ServerId, Sign, Value};
use ids::TextKey;

use super::sheet::{Contribution, TextRef};

/// The texts a contribution's explanation reads (the `Texts` part, and card and skill names).
pub trait StatsTexts {
    /// A BCard sub-type's text for a sign, with its value format.
    fn template(&self, id: BCardId, sign: Sign, lang: Lang) -> Option<TemplateText<'_>>;
    /// A text.
    fn text(&self, lang: Lang, key: TextKey) -> Option<&str>;
    /// The name of a card, skill or monster, when the texts have it.
    fn name(&self, reference: Reference, lang: Lang) -> Option<&str>;
}

impl<R> StatsTexts for View<'_, R>
where
    R: ReadsNow<Texts> + ReadsNow<Cards> + ReadsNow<Skills>,
{
    fn template(&self, id: BCardId, sign: Sign, lang: Lang) -> Option<TemplateText<'_>> {
        View::template(self, id, sign, lang)
    }

    fn text(&self, lang: Lang, key: TextKey) -> Option<&str> {
        View::text(self, lang, key)
    }

    /// Cards and skills; a monster's name needs the `Monsters` part, which the stats reader does not read.
    fn name(&self, reference: Reference, lang: Lang) -> Option<&str> {
        let key = match reference {
            Reference::Card(card) => TextKey::new(ids::TextTable::Card, self.card(card)?.name),
            Reference::Skill(skill) => TextKey::new(ids::TextTable::Skill, self.skill(skill)?.name),
            Reference::Monster(_) | Reference::Item(_) => return None,
        };
        View::text(self, lang, key)
    }
}

impl StatsTexts for Content {
    fn template(&self, id: BCardId, sign: Sign, lang: Lang) -> Option<TemplateText<'_>> {
        let texts = self.texts();
        let template = texts.templates().get(id)?;
        Some(TemplateText {
            text: texts.get(lang, template.key(sign))?,
            format: template.format,
        })
    }

    fn text(&self, lang: Lang, key: TextKey) -> Option<&str> {
        self.texts().get(lang, key)
    }

    fn name(&self, reference: Reference, lang: Lang) -> Option<&str> {
        use ids::TextTable;
        let key = match reference {
            Reference::Card(card) => TextKey::new(TextTable::Card, self.card(card)?.name),
            Reference::Skill(skill) => TextKey::new(TextTable::Skill, self.skill(skill)?.name),
            Reference::Monster(monster) => TextKey::new(TextTable::Monster, self.monster(monster)?.name),
            Reference::Item(item) => TextKey::new(TextTable::Item, self.item(item)?.attributes().name),
        };
        self.texts().get(lang, key)
    }
}

/// A contribution's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Explained {
    /// The text.
    pub text: String,
    /// Our own text, not the client's: no client text exists for the source (base values, an item's own numbers),
    /// the template is missing or empty, or it is an editor's note.
    pub ours: bool,
}

/// Sub-types whose text is an editor's note, not a player text: they get our text. Source: the owner's BCard
/// catalogue §5 ("Not player texts"); the empty ones are found by their text.
const EDITOR_NOTES: [(u8, u8, Sign); 4] = [
    (20, 5, Sign::X1),
    (55, 1, Sign::X2),
    (55, 3, Sign::X2),
    (55, 4, Sign::X2),
];

/// A contribution in a language: its BCard's template for the sign of its stored value, or its shell or cellon
/// option's text, filled with its values; our own text where the client has none.
///
/// Filling (catalogue §5): each `%s` takes the next value in the order the template's value format gives (a number,
/// or a card, skill or monster name); `%%` becomes `%`; a lone `%` stays. A level-scaled number is written resolved,
/// then `(N × level)` or `(level ÷ N)`. A template with more `%s` than values leaves the rest empty, one with fewer
/// drops the rest (languages differ, catalogue §5).
#[must_use]
pub fn explain(contribution: &Contribution, texts: &dyn StatsTexts, lang: Lang) -> Explained {
    let client = match contribution.text {
        TextRef::BCard { raw, level } => bcard(raw, level, texts, lang),
        TextRef::Line { key, value } => texts
            .text(lang, key)
            .filter(|text| !text.trim().is_empty())
            .map(|text| {
                let magnitude = i32::try_from(value.unsigned_abs()).unwrap_or(i32::MAX);
                fill(text, &[Piece::Number(Value::Flat(magnitude), 0)], texts, lang)
            }),
        TextRef::Ours => None,
    };
    client.map_or_else(
        || Explained {
            text: ours(contribution),
            ours: true,
        },
        |text| Explained { text, ours: false },
    )
}

/// One value of a template.
#[derive(Clone, Copy)]
enum Piece {
    /// A number, resolved at the level.
    Number(Value, u8),
    /// A card's, skill's or monster's name.
    Name(Reference),
    /// A race code (race × 10 + sub-race): the client's race names are not in the content.
    Race(u32),
    /// A raid's index.
    Raid(u32),
}

fn bcard(raw: RawBCard, level: u8, texts: &dyn StatsTexts, lang: Lang) -> Option<String> {
    let sign = Sign::of(raw.first);
    let id = ServerId::new(raw.id, sign);
    if EDITOR_NOTES
        .iter()
        .any(|&(kind, sub, note)| BCardId::new(kind, sub).is_some_and(|bcard| ServerId::new(bcard, note) == id))
    {
        return None;
    }
    let template = texts.template(raw.id, sign, lang)?;
    if template.text.trim().is_empty() {
        return None;
    }
    let magnitude = |stored: i32| i32::try_from(stored.unsigned_abs()).unwrap_or(i32::MAX);
    let first = Value::new(magnitude(raw.first), raw.first_scale);
    let second = Value::new(magnitude(raw.second), raw.second_scale);
    let (f, s) = (first.amount().unsigned_abs(), second.amount().unsigned_abs());
    let number = |value| Piece::Number(value, level);
    let monster = |n| Piece::Name(Reference::Monster(ids::MonsterVnum::new(n)));
    let card = |n: u32| Piece::Name(Reference::Card(ids::CardId::new(u16::try_from(n).unwrap_or(u16::MAX))));
    let pieces: [Option<Piece>; 2] = match template.format {
        0 => [None, None],
        1 => [Some(number(first)), None],
        3 if raw.id.kind() == 46 => [Some(monster(f)), Some(monster(s))],
        3 => [Some(number(first)), Some(monster(s))],
        4 => [Some(number(first)), Some(card(s))],
        5 => [Some(Piece::Race(f)), Some(number(second))],
        6 => [
            Some(number(first)),
            Some(Piece::Name(Reference::Skill(ids::SkillVnum::new(
                u16::try_from(s).unwrap_or(u16::MAX),
            )))),
        ],
        7 => [Some(card(f)), Some(card(s))],
        8 => [Some(Piece::Raid(f)), Some(number(second))],
        _ => [Some(number(first)), Some(number(second))],
    };
    let pieces: &[Piece] = match pieces {
        [Some(a), Some(b)] => &[a, b],
        [Some(a), None] => &[a],
        _ => &[],
    };
    Some(fill(template.text, pieces, texts, lang))
}

/// The template with its `%s` filled and `%%` turned into `%`.
fn fill(template: &str, pieces: &[Piece], texts: &dyn StatsTexts, lang: Lang) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut pieces = pieces.iter();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('%', Some('s')) => {
                chars.next();
                if let Some(piece) = pieces.next() {
                    write_piece(&mut out, *piece, texts, lang);
                }
            }
            ('%', Some('%')) => {
                chars.next();
                out.push('%');
            }
            _ => out.push(c),
        }
    }
    out
}

fn write_piece(out: &mut String, piece: Piece, texts: &dyn StatsTexts, lang: Lang) {
    // Writing into a String cannot fail.
    let _ = match piece {
        Piece::Number(value, level) => {
            let resolved = value.resolve(u16::from(level));
            match value {
                Value::Flat(_) => write!(out, "{resolved}"),
                Value::PerLevel(n) => write!(out, "{resolved} ({n} × level)"),
                Value::LevelDiv(n) => write!(out, "{resolved} (level ÷ {n})"),
            }
        }
        Piece::Name(reference) => match texts.name(reference, lang) {
            Some(name) => write!(out, "{name}"),
            None => write!(out, "{reference}"),
        },
        Piece::Race(code) => write!(out, "race {code}"),
        Piece::Raid(index) => write!(out, "raid {index}"),
    };
}

/// Our own text: the target, the signed value, and the condition if any (`attack.flat.melee +120`).
fn ours(contribution: &Contribution) -> String {
    let mut out = format!("{} {:+}", contribution.target.name(), contribution.value);
    if contribution.condition != effects::Condition::None {
        let _ = write!(out, " ({})", contribution.condition);
    }
    out
}

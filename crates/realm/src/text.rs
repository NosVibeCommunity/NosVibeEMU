//! The realm's messages as text, one line each, for recordings (`docs/spec/toolkit/recorder.md`, format 14): the
//! shard's recording writes the answers it takes ([`answer_text`]), the realm's own recording its inbox
//! ([`inbound_text`]). Each `…_of` reads what its `…_text` writes, exactly.
//!
//! Words are separated by spaces; a field is `key=value`; text (names, packets) is escaped with `%XX` for the bytes
//! that would end a word or a list (space, `%`, `,`, `+`, `:`, `=`, line ends, tabs).

use crate::msg::{
    Deliver, Presence, Profile, RealmAnswer, RealmAnswerKind, RealmAudience, RealmInbound, RealmOp, RealmOpId,
    RealmRequest, RealmWrite, Refusal, RelationChange, RelationType, WriteResult,
};
use core::fmt::Write as _;
use ids::{ChannelId, CharacterId, Class, FamilyId, Gender, MapId};

/// Text escaped for a word.
#[must_use]
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, ' ' | '%' | ',' | '+' | ':' | '=' | '\n' | '\r' | '\t') {
            let _ = write!(out, "%{:02x}", u32::from(c));
        } else {
            out.push(c);
        }
    }
    out
}

/// A word unescaped; `None` when an escape does not read.
#[must_use]
pub fn unescape(word: &str) -> Option<String> {
    let mut out = String::with_capacity(word.len());
    let mut chars = word.chars();
    while let Some(c) = chars.next() {
        if c == '%' {
            let hex: String = chars.by_ref().take(2).collect();
            let code = u32::from_str_radix(&hex, 16).ok()?;
            out.push(char::from_u32(code)?);
        } else {
            out.push(c);
        }
    }
    Some(out)
}

/// The fields of a line after its leading words: `key=value` pairs.
struct Fields<'a> {
    pairs: Vec<(&'a str, &'a str)>,
}

impl<'a> Fields<'a> {
    fn of(words: &[&'a str]) -> Option<Self> {
        let pairs = words
            .iter()
            .map(|word| word.split_once('='))
            .collect::<Option<Vec<_>>>()?;
        Some(Self { pairs })
    }

    fn raw(&self, key: &str) -> Option<&'a str> {
        self.pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
    }

    fn num<T: core::str::FromStr>(&self, key: &str) -> Option<T> {
        self.raw(key)?.parse().ok()
    }

    fn character(&self, key: &str) -> Option<CharacterId> {
        self.num(key).map(CharacterId::new)
    }
}

fn optional<T: core::fmt::Display>(value: Option<T>) -> String {
    value.map_or_else(|| "-".to_owned(), |value| value.to_string())
}

fn optional_of<T: core::str::FromStr>(word: &str) -> Option<Option<T>> {
    match word {
        "-" => Some(None),
        word => word.parse().ok().map(Some),
    }
}

/// A profile: `<name>,<channel>,<map>,<level>,<hero>,<class>,<gender>,<options>,<muted until>,<family>`.
#[must_use]
pub fn profile_text(p: &Profile) -> String {
    format!(
        "{},{},{},{},{},{},{},{},{},{}",
        escape(&p.name),
        p.channel.get(),
        p.map.get(),
        p.level,
        p.hero_level,
        p.class.code(),
        p.gender.code(),
        p.options,
        optional(p.muted_until),
        optional(p.family.map(FamilyId::get)),
    )
}

/// A profile as [`profile_text`] writes it.
#[must_use]
pub fn profile_of(text: &str) -> Option<Profile> {
    let parts: Vec<&str> = text.split(',').collect();
    let &[name, channel, map, level, hero, class, gender, options, muted, family] = parts.as_slice() else {
        return None;
    };
    Some(Profile {
        name: unescape(name)?.into_boxed_str(),
        channel: ChannelId::new(channel.parse().ok()?),
        map: MapId::new(map.parse().ok()?),
        level: level.parse().ok()?,
        hero_level: hero.parse().ok()?,
        class: Class::from_code(class.parse().ok()?)?,
        gender: Gender::from_code(gender.parse().ok()?)?,
        options: options.parse().ok()?,
        muted_until: optional_of(muted)?,
        family: optional_of::<u64>(family)?.map(FamilyId::new),
    })
}

/// A relation change: `<character>:<related>:<code or ->`.
#[must_use]
pub fn relation_text(change: &RelationChange) -> String {
    format!(
        "{}:{}:{}",
        change.character.get(),
        change.related.get(),
        optional(change.relation.map(RelationType::code))
    )
}

/// A relation change as [`relation_text`] writes it.
#[must_use]
pub fn relation_of(text: &str) -> Option<RelationChange> {
    let mut parts = text.split(':');
    let character = CharacterId::new(parts.next()?.parse().ok()?);
    let related = CharacterId::new(parts.next()?.parse().ok()?);
    let relation = match parts.next()? {
        "-" => None,
        code => Some(RelationType::from_code(code.parse().ok()?)?),
    };
    parts.next().is_none().then_some(RelationChange {
        character,
        related,
        relation,
    })
}

/// A realm write: `none`, or `relations:<change>+<change>…`.
#[must_use]
pub fn write_text(write: &RealmWrite) -> String {
    match write {
        RealmWrite::None => "none".to_owned(),
        RealmWrite::Relations(changes) => format!(
            "relations:{}",
            changes.iter().map(relation_text).collect::<Vec<_>>().join("+")
        ),
    }
}

/// A realm write as [`write_text`] writes it.
#[must_use]
pub fn write_of(text: &str) -> Option<RealmWrite> {
    if text == "none" {
        return Some(RealmWrite::None);
    }
    let changes = text.strip_prefix("relations:")?;
    let changes = if changes.is_empty() {
        Vec::new()
    } else {
        changes.split('+').map(relation_of).collect::<Option<Vec<_>>>()?
    };
    Some(RealmWrite::Relations(changes.into_boxed_slice()))
}

/// An operation: `probe key=<key> write=<write>`.
#[must_use]
pub fn op_text(op: &RealmOp) -> String {
    match op {
        RealmOp::Probe { key, write } => format!("probe key={key} write={}", write_text(write)),
    }
}

fn op_of(words: &[&str]) -> Option<RealmOp> {
    let (&name, rest) = words.split_first()?;
    let f = Fields::of(rest)?;
    match name {
        "probe" => Some(RealmOp::Probe {
            key: f.num("key")?,
            write: write_of(f.raw("write")?)?,
        }),
        _ => None,
    }
}

fn deliver_text(to: &Deliver) -> String {
    match to {
        Deliver::All => "all".to_owned(),
        Deliver::AllExcept(c) => format!("except:{}", c.get()),
        Deliver::Channel(channel) => format!("channel:{}", channel.get()),
        Deliver::Characters(list) => format!(
            "characters:{}",
            list.iter().map(|c| c.get().to_string()).collect::<Vec<_>>().join("+")
        ),
    }
}

fn deliver_of(text: &str) -> Option<Deliver> {
    if text == "all" {
        return Some(Deliver::All);
    }
    let (kind, value) = text.split_once(':')?;
    Some(match kind {
        "except" => Deliver::AllExcept(CharacterId::new(value.parse().ok()?)),
        "channel" => Deliver::Channel(ChannelId::new(value.parse().ok()?)),
        "characters" => Deliver::Characters(
            value
                .split('+')
                .filter(|word| !word.is_empty())
                .map(|word| word.parse().ok().map(CharacterId::new))
                .collect::<Option<Vec<_>>>()?
                .into_boxed_slice(),
        ),
        _ => return None,
    })
}

fn audience_text(audience: &RealmAudience) -> String {
    match audience {
        RealmAudience::All => "all".to_owned(),
        RealmAudience::AllExcept(c) => format!("except:{}", c.get()),
        RealmAudience::Channel(channel) => format!("channel:{}", channel.get()),
        RealmAudience::Character(c) => format!("character:{}", c.get()),
        RealmAudience::Family(f) => format!("family:{}", f.get()),
        RealmAudience::Friends(c) => format!("friends:{}", c.get()),
    }
}

fn audience_of(text: &str) -> Option<RealmAudience> {
    if text == "all" {
        return Some(RealmAudience::All);
    }
    let (kind, value) = text.split_once(':')?;
    let n: u64 = value.parse().ok()?;
    Some(match kind {
        "except" => RealmAudience::AllExcept(CharacterId::new(n)),
        "channel" => RealmAudience::Channel(ChannelId::new(u8::try_from(n).ok()?)),
        "character" => RealmAudience::Character(CharacterId::new(n)),
        "family" => RealmAudience::Family(FamilyId::new(n)),
        "friends" => RealmAudience::Friends(CharacterId::new(n)),
        _ => return None,
    })
}

const fn refusal_of(name: &str) -> Option<Refusal> {
    match name.as_bytes() {
        b"busy" => Some(Refusal::Busy),
        b"taken" => Some(Refusal::Taken),
        b"failed" => Some(Refusal::Failed),
        _ => None,
    }
}

/// An answer to a shard, one line.
#[must_use]
pub fn answer_text(answer: &RealmAnswer) -> String {
    match answer {
        RealmAnswer::Deliver { to, text } => format!("deliver to={} text={}", deliver_text(to), escape(text)),
        RealmAnswer::Reserved { character, op_id, op } => {
            format!(
                "reserved character={} op_id={} {}",
                character.get(),
                op_id.0,
                op_text(op)
            )
        }
        RealmAnswer::Refused { character, kind, why } => format!(
            "refused character={} kind={} why={}",
            character.get(),
            kind.name(),
            why.name()
        ),
    }
}

/// An answer as [`answer_text`] writes it.
#[must_use]
pub fn answer_of(line: &str) -> Option<RealmAnswer> {
    let words: Vec<&str> = line.split(' ').collect();
    let (&name, rest) = words.split_first()?;
    match name {
        "deliver" => {
            let f = Fields::of(rest)?;
            Some(RealmAnswer::Deliver {
                to: deliver_of(f.raw("to")?)?,
                text: unescape(f.raw("text")?)?.into_boxed_str(),
            })
        }
        "reserved" => {
            let (fields, op) = rest.split_at(2.min(rest.len()));
            let f = Fields::of(fields)?;
            Some(RealmAnswer::Reserved {
                character: f.character("character")?,
                op_id: RealmOpId(f.num("op_id")?),
                op: op_of(op)?,
            })
        }
        "refused" => {
            let f = Fields::of(rest)?;
            Some(RealmAnswer::Refused {
                character: f.character("character")?,
                kind: RealmAnswerKind::from_name(f.raw("kind")?)?,
                why: refusal_of(f.raw("why")?)?,
            })
        }
        _ => None,
    }
}

fn presence_text(presence: &Presence) -> String {
    match presence {
        Presence::Entered { character, profile } => {
            format!(
                "entered character={} profile={}",
                character.get(),
                profile_text(profile)
            )
        }
        Presence::Updated { character, profile } => {
            format!(
                "updated character={} profile={}",
                character.get(),
                profile_text(profile)
            )
        }
        Presence::MapChanged { character, map } => {
            format!("map_changed character={} map={}", character.get(), map.get())
        }
        Presence::Left { character } => format!("left character={}", character.get()),
    }
}

fn presence_of(words: &[&str]) -> Option<Presence> {
    let (&name, rest) = words.split_first()?;
    let f = Fields::of(rest)?;
    let character = f.character("character")?;
    Some(match name {
        "entered" => Presence::Entered {
            character,
            profile: Box::new(profile_of(f.raw("profile")?)?),
        },
        "updated" => Presence::Updated {
            character,
            profile: Box::new(profile_of(f.raw("profile")?)?),
        },
        "map_changed" => Presence::MapChanged {
            character,
            map: MapId::new(f.num("map")?),
        },
        "left" => Presence::Left { character },
        _ => return None,
    })
}

/// A message to the realm, one line.
#[must_use]
pub fn inbound_text(message: &RealmInbound) -> String {
    match message {
        RealmInbound::Request { shard, request } => {
            let request = match request {
                RealmRequest::Presence(presence) => format!("presence {}", presence_text(presence)),
                RealmRequest::Broadcast { audience, text } => {
                    format!("broadcast audience={} text={}", audience_text(audience), escape(text))
                }
                RealmRequest::Reserve { character, op } => {
                    format!("reserve character={} {}", character.get(), op_text(op))
                }
            };
            format!("request shard={shard} {request}")
        }
        RealmInbound::WriteDone { op, result } => format!("write_done op={} result={}", op.0, result.name()),
    }
}

/// A message as [`inbound_text`] writes it.
#[must_use]
pub fn inbound_of(line: &str) -> Option<RealmInbound> {
    let words: Vec<&str> = line.split(' ').collect();
    match words.as_slice() {
        ["write_done", rest @ ..] => {
            let f = Fields::of(rest)?;
            let result = match f.raw("result")? {
                "stored" => WriteResult::Stored,
                "failed" => WriteResult::Failed,
                "abandoned" => WriteResult::Abandoned,
                _ => return None,
            };
            Some(RealmInbound::WriteDone {
                op: RealmOpId(f.num("op")?),
                result,
            })
        }
        ["request", shard, kind, rest @ ..] => {
            let shard = shard.strip_prefix("shard=")?.parse().ok()?;
            let request = match *kind {
                "presence" => RealmRequest::Presence(presence_of(rest)?),
                "broadcast" => {
                    let f = Fields::of(rest)?;
                    RealmRequest::Broadcast {
                        audience: audience_of(f.raw("audience")?)?,
                        text: unescape(f.raw("text")?)?.into_boxed_str(),
                    }
                }
                "reserve" => {
                    let (character, op) = rest.split_first()?;
                    RealmRequest::Reserve {
                        character: CharacterId::new(character.strip_prefix("character=")?.parse().ok()?),
                        op: op_of(op)?,
                    }
                }
                _ => return None,
            };
            Some(RealmInbound::Request { shard, request })
        }
        _ => None,
    }
}

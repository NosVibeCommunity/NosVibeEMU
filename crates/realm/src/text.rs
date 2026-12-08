//! The realm's messages as text, one line each, for recordings (`docs/spec/toolkit/recorder.md`, format 14): the
//! shard's recording writes the answers it takes ([`answer_text`]), the realm's own recording its inbox
//! ([`inbound_text`]). Each `…_of` reads what its `…_text` writes, exactly.
//!
//! Words are separated by spaces; a field is `key=value`; text (names, packets) is escaped with `%XX` for the bytes
//! that would end a word or a list (space, `%`, `,`, `+`, `:`, `=`, line ends, tabs).

use crate::msg::{
    BazaarAnswer, BazaarOp, BazaarOpKind, BazaarRequest, ChatAnswer, ChatRequest, Deliver, FriendLine, FriendNotice,
    FriendsAnswer, FriendsRequest, Listing, LoadedRelation, Presence, Profile, RealmAnswer, RealmAnswerKind,
    RealmAudience, RealmInbound, RealmOp, RealmOpId, RealmRequest, RealmWrite, Refusal, RelationChange, RelationType,
    SearchKeys, SearchQuery, ShoutKind, ShoutScope, WhisperRefusal, WriteResult,
};
use crate::wire;
use core::fmt::Write as _;
use ids::{ChannelId, CharacterId, Class, FamilyId, Gender, ItemInstanceId, MapId};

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
        RealmWrite::MailParcelCreate(row) => format!("parcel_create:{}", escape(&crate::mail::row_text(row))),
        RealmWrite::MailParcelClaim {
            parcel,
            receiver,
            item,
            at,
        } => format!("parcel_claim:{parcel}:{}:{item}:{at}", receiver.get()),
        RealmWrite::MailParcelDelete {
            parcel,
            receiver,
            item,
            at,
        } => format!("parcel_delete:{parcel}:{}:{item}:{at}", receiver.get()),
        RealmWrite::Family(write) => format!("family.{}", wire::to_word(&**write)),
        RealmWrite::BazaarList(listing) => format!("bazaar_list:{}", listing_text(listing)),
        RealmWrite::BazaarBuy {
            listing,
            version,
            amount,
            gold,
        } => format!("bazaar_buy:{listing},{version},{amount},{gold}"),
        RealmWrite::BazaarClaim {
            listing,
            seller,
            version,
        } => format!("bazaar_claim:{listing},{},{version}", seller.get()),
        RealmWrite::BazaarMod {
            listing,
            seller,
            version,
            price,
        } => format!("bazaar_mod:{listing},{},{version},{price}", seller.get()),
    }
}

/// A realm write as [`write_text`] writes it.
#[must_use]
pub fn write_of(text: &str) -> Option<RealmWrite> {
    if text == "none" {
        return Some(RealmWrite::None);
    }
    if let Some(row) = text.strip_prefix("parcel_create:") {
        return Some(RealmWrite::MailParcelCreate(Box::new(crate::mail::row_of(&unescape(
            row,
        )?)?)));
    }
    for (prefix, claim) in [("parcel_claim:", true), ("parcel_delete:", false)] {
        if let Some(rest) = text.strip_prefix(prefix) {
            let parts: Vec<&str> = rest.split(':').collect();
            let &[parcel, receiver, item, at] = parts.as_slice() else {
                return None;
            };
            let (parcel, receiver, item, at) = (
                parcel.parse().ok()?,
                CharacterId::new(receiver.parse().ok()?),
                item.parse().ok()?,
                at.parse().ok()?,
            );
            return Some(if claim {
                RealmWrite::MailParcelClaim {
                    parcel,
                    receiver,
                    item,
                    at,
                }
            } else {
                RealmWrite::MailParcelDelete {
                    parcel,
                    receiver,
                    item,
                    at,
                }
            });
        }
    }
    if let Some(word) = text.strip_prefix("family.") {
        return wire::of_word(word).map(|w| RealmWrite::Family(Box::new(w)));
    }
    if let Some(write) = bazaar_write_of(text) {
        return Some(write);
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
        RealmOp::MailParcel(op) => format!("parcel op={}", crate::mail::op_text(op)),
        RealmOp::Family(op) => format!("family {}", wire::to_word(&**op)),
        RealmOp::Bazaar(op) => format!("bazaar {}", bazaar_op_text(op)),
    }
}

fn op_of(words: &[&str]) -> Option<RealmOp> {
    let (&name, rest) = words.split_first()?;
    if name == "family" {
        let [word] = rest else {
            return None;
        };
        return wire::of_word(word).map(|op| RealmOp::Family(Box::new(op)));
    }
    let f = Fields::of(rest)?;
    match name {
        "probe" => Some(RealmOp::Probe {
            key: f.num("key")?,
            write: write_of(f.raw("write")?)?,
        }),
        "parcel" => Some(RealmOp::MailParcel(Box::new(crate::mail::op_of(f.raw("op")?)?))),
        "bazaar" => bazaar_op_of(&f).map(|op| RealmOp::Bazaar(Box::new(op))),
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
        b"absent" => Some(Refusal::Absent),
        b"changed" => Some(Refusal::Changed),
        b"limit" => Some(Refusal::Limit),
        b"forbidden" => Some(Refusal::Forbidden),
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
        RealmAnswer::Chat(answer) => format!("chat {}", chat_answer_text(answer)),
        RealmAnswer::Friends(answer) => format!("friends {}", friends_answer_text(answer)),
        RealmAnswer::Mail(answer) => format!("mail {}", crate::mail::answer_text(answer)),
        RealmAnswer::Families(answer) => format!("families {}", wire::to_word(&**answer)),
        RealmAnswer::Bazaar(answer) => format!("bazaar {}", bazaar_answer_text(answer)),
    }
}

fn flag(value: bool) -> u8 {
    u8::from(value)
}

fn flag_of(word: &str) -> Option<bool> {
    match word {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

fn characters_text(list: &[CharacterId]) -> String {
    if list.is_empty() {
        return "-".to_owned();
    }
    list.iter().map(|c| c.get().to_string()).collect::<Vec<_>>().join("+")
}

fn characters_of(text: &str) -> Option<Box<[CharacterId]>> {
    if text == "-" {
        return Some(Box::new([]));
    }
    text.split('+')
        .map(|word| word.parse().ok().map(CharacterId::new))
        .collect::<Option<Vec<_>>>()
        .map(Vec::into_boxed_slice)
}

/// A list of items written with `write` joined by `+`, `-` when empty.
fn list_text<T>(items: &[T], write: impl Fn(&T) -> String) -> String {
    if items.is_empty() {
        return "-".to_owned();
    }
    items.iter().map(write).collect::<Vec<_>>().join("+")
}

fn list_of<T>(text: &str, read: impl Fn(&str) -> Option<T>) -> Option<Box<[T]>> {
    if text == "-" {
        return Some(Box::new([]));
    }
    text.split('+')
        .map(read)
        .collect::<Option<Vec<_>>>()
        .map(Vec::into_boxed_slice)
}

fn channel_text(channel: Option<ChannelId>) -> String {
    optional(channel.map(ChannelId::get))
}

fn channel_of(word: &str) -> Option<Option<ChannelId>> {
    optional_of::<u8>(word).map(|channel| channel.map(ChannelId::new))
}

fn shout_kind_text(kind: &ShoutKind) -> String {
    match kind {
        ShoutKind::Speaker => "speaker".to_owned(),
        ShoutKind::Hero => "hero".to_owned(),
        ShoutKind::ItemSpeaker { vnum, info } => format!("item:{vnum}:{}", escape(info)),
    }
}

fn shout_kind_of(text: &str) -> Option<ShoutKind> {
    Some(match text {
        "speaker" => ShoutKind::Speaker,
        "hero" => ShoutKind::Hero,
        _ => {
            let (vnum, info) = text.strip_prefix("item:")?.split_once(':')?;
            ShoutKind::ItemSpeaker {
                vnum: vnum.parse().ok()?,
                info: unescape(info)?.into_boxed_str(),
            }
        }
    })
}

const fn refusal_name(why: WhisperRefusal) -> &'static str {
    match why {
        WhisperRefusal::Offline => "offline",
        WhisperRefusal::Blocked => "blocked",
        WhisperRefusal::Blacklisted => "blacklisted",
    }
}

fn chat_answer_text(answer: &ChatAnswer) -> String {
    match answer {
        ChatAnswer::WhisperRefused { sender, why } => {
            format!("whisper_refused sender={} why={}", sender.get(), refusal_name(*why))
        }
        ChatAnswer::WhisperSent {
            sender,
            to,
            channel,
            text,
        } => format!(
            "whisper_sent sender={} to={} channel={} text={}",
            sender.get(),
            escape(to),
            channel_text(*channel),
            escape(text)
        ),
        ChatAnswer::Whisper {
            receiver,
            from,
            name,
            gm,
            channel,
            text,
        } => format!(
            "whisper receiver={} from={} name={} gm={} channel={} text={}",
            receiver.get(),
            from.get(),
            escape(name),
            flag(*gm),
            channel_text(*channel),
            escape(text)
        ),
        ChatAnswer::Shout {
            receivers,
            from,
            name,
            kind,
            text,
        } => format!(
            "shout receivers={} from={} name={} kind={} text={}",
            characters_text(receivers),
            from.get(),
            escape(name),
            shout_kind_text(kind),
            escape(text)
        ),
    }
}

fn chat_answer_of(words: &[&str]) -> Option<ChatAnswer> {
    let (&name, rest) = words.split_first()?;
    let f = Fields::of(rest)?;
    let text = |key| unescape(f.raw(key)?).map(String::into_boxed_str);
    Some(match name {
        "whisper_refused" => ChatAnswer::WhisperRefused {
            sender: f.character("sender")?,
            why: match f.raw("why")? {
                "offline" => WhisperRefusal::Offline,
                "blocked" => WhisperRefusal::Blocked,
                "blacklisted" => WhisperRefusal::Blacklisted,
                _ => return None,
            },
        },
        "whisper_sent" => ChatAnswer::WhisperSent {
            sender: f.character("sender")?,
            to: text("to")?,
            channel: channel_of(f.raw("channel")?)?,
            text: text("text")?,
        },
        "whisper" => ChatAnswer::Whisper {
            receiver: f.character("receiver")?,
            from: f.character("from")?,
            name: text("name")?,
            gm: flag_of(f.raw("gm")?)?,
            channel: channel_of(f.raw("channel")?)?,
            text: text("text")?,
        },
        "shout" => ChatAnswer::Shout {
            receivers: characters_of(f.raw("receivers")?)?,
            from: f.character("from")?,
            name: text("name")?,
            kind: shout_kind_of(f.raw("kind")?)?,
            text: text("text")?,
        },
        _ => return None,
    })
}

fn notice_text(notice: &FriendNotice) -> String {
    match notice {
        FriendNotice::ListFull => "list_full".to_owned(),
        FriendNotice::TargetListFull => "target_list_full".to_owned(),
        FriendNotice::Blocking => "blocking".to_owned(),
        FriendNotice::Blocked => "blocked".to_owned(),
        FriendNotice::AlreadyFriend(name) => format!("already_friend:{}", escape(name)),
        FriendNotice::RequestBlocked => "request_blocked".to_owned(),
        FriendNotice::Added => "added".to_owned(),
        FriendNotice::Refused => "refused".to_owned(),
        FriendNotice::Deleted => "deleted".to_owned(),
        FriendNotice::BlacklistAdded(name) => format!("blacklist_added:{}", escape(name)),
        FriendNotice::BlacklistDeleted => "blacklist_deleted".to_owned(),
        FriendNotice::BlacklistFull => "blacklist_full".to_owned(),
        FriendNotice::NotFriend => "not_friend".to_owned(),
        FriendNotice::NotConnected => "not_connected".to_owned(),
    }
}

fn notice_of(text: &str) -> Option<FriendNotice> {
    if let Some((kind, name)) = text.split_once(':') {
        let name = unescape(name)?.into_boxed_str();
        return match kind {
            "already_friend" => Some(FriendNotice::AlreadyFriend(name)),
            "blacklist_added" => Some(FriendNotice::BlacklistAdded(name)),
            _ => None,
        };
    }
    Some(match text {
        "list_full" => FriendNotice::ListFull,
        "target_list_full" => FriendNotice::TargetListFull,
        "blocking" => FriendNotice::Blocking,
        "blocked" => FriendNotice::Blocked,
        "request_blocked" => FriendNotice::RequestBlocked,
        "added" => FriendNotice::Added,
        "refused" => FriendNotice::Refused,
        "deleted" => FriendNotice::Deleted,
        "blacklist_deleted" => FriendNotice::BlacklistDeleted,
        "blacklist_full" => FriendNotice::BlacklistFull,
        "not_friend" => FriendNotice::NotFriend,
        "not_connected" => FriendNotice::NotConnected,
        _ => return None,
    })
}

fn friends_answer_text(answer: &FriendsAnswer) -> String {
    match answer {
        FriendsAnswer::Notice { to, notice } => format!("notice to={} notice={}", to.get(), notice_text(notice)),
        FriendsAnswer::Invited { invitee, inviter, name } => format!(
            "invited invitee={} inviter={} name={}",
            invitee.get(),
            inviter.get(),
            escape(name)
        ),
        FriendsAnswer::Lists {
            character,
            friends,
            blacklist,
        } => format!(
            "lists character={} friends={} blacklist={}",
            character.get(),
            list_text(friends, |line| format!(
                "{}:{}:{}:{}",
                line.character.get(),
                line.relation.code(),
                flag(line.online),
                escape(&line.name)
            )),
            list_text(blacklist, |(character, name)| format!(
                "{}:{}",
                character.get(),
                escape(name)
            ))
        ),
        FriendsAnswer::Status {
            to,
            friend,
            name,
            online,
        } => format!(
            "status to={} friend={} name={} online={}",
            characters_text(to),
            friend.get(),
            escape(name),
            flag(*online)
        ),
        FriendsAnswer::Talk { to, from, text } => {
            format!("talk to={} from={} text={}", to.get(), from.get(), escape(text))
        }
    }
}

fn friends_answer_of(words: &[&str]) -> Option<FriendsAnswer> {
    let (&name, rest) = words.split_first()?;
    let f = Fields::of(rest)?;
    let text = |key| unescape(f.raw(key)?).map(String::into_boxed_str);
    Some(match name {
        "notice" => FriendsAnswer::Notice {
            to: f.character("to")?,
            notice: notice_of(f.raw("notice")?)?,
        },
        "invited" => FriendsAnswer::Invited {
            invitee: f.character("invitee")?,
            inviter: f.character("inviter")?,
            name: text("name")?,
        },
        "lists" => FriendsAnswer::Lists {
            character: f.character("character")?,
            friends: list_of(f.raw("friends")?, |item| {
                let parts: Vec<&str> = item.split(':').collect();
                let &[character, relation, online, name] = parts.as_slice() else {
                    return None;
                };
                Some(FriendLine {
                    character: CharacterId::new(character.parse().ok()?),
                    relation: RelationType::from_code(relation.parse().ok()?)?,
                    online: flag_of(online)?,
                    name: unescape(name)?.into_boxed_str(),
                })
            })?,
            blacklist: list_of(f.raw("blacklist")?, |item| {
                let (character, name) = item.split_once(':')?;
                Some((
                    CharacterId::new(character.parse().ok()?),
                    unescape(name)?.into_boxed_str(),
                ))
            })?,
        },
        "status" => FriendsAnswer::Status {
            to: characters_of(f.raw("to")?)?,
            friend: f.character("friend")?,
            name: text("name")?,
            online: flag_of(f.raw("online")?)?,
        },
        "talk" => FriendsAnswer::Talk {
            to: f.character("to")?,
            from: f.character("from")?,
            text: text("text")?,
        },
        _ => return None,
    })
}

fn chat_request_text(request: &ChatRequest) -> String {
    match request {
        ChatRequest::Whisper { from, gm, to, text } => format!(
            "whisper from={} gm={} to={} text={}",
            from.get(),
            flag(*gm),
            escape(to),
            escape(text)
        ),
        ChatRequest::Shout {
            from,
            kind,
            scope,
            text,
        } => format!(
            "shout from={} kind={} scope={} text={}",
            from.get(),
            shout_kind_text(kind),
            match scope {
                ShoutScope::Realm => "realm".to_owned(),
                ShoutScope::Channel(channel) => channel.get().to_string(),
            },
            escape(text)
        ),
    }
}

fn chat_request_of(words: &[&str]) -> Option<ChatRequest> {
    let (&name, rest) = words.split_first()?;
    let f = Fields::of(rest)?;
    let text = |key| unescape(f.raw(key)?).map(String::into_boxed_str);
    Some(match name {
        "whisper" => ChatRequest::Whisper {
            from: f.character("from")?,
            gm: flag_of(f.raw("gm")?)?,
            to: text("to")?,
            text: text("text")?,
        },
        "shout" => ChatRequest::Shout {
            from: f.character("from")?,
            kind: shout_kind_of(f.raw("kind")?)?,
            scope: match f.raw("scope")? {
                "realm" => ShoutScope::Realm,
                channel => ShoutScope::Channel(ChannelId::new(channel.parse().ok()?)),
            },
            text: text("text")?,
        },
        _ => return None,
    })
}

fn friends_request_text(request: &FriendsRequest) -> String {
    match request {
        FriendsRequest::Invite { from, to, max_friends } => {
            format!("invite from={} to={} max={max_friends}", from.get(), to.get())
        }
        FriendsRequest::Answer {
            inviter,
            invitee,
            accept,
            max_friends,
        } => format!(
            "answer inviter={} invitee={} accept={} max={max_friends}",
            inviter.get(),
            invitee.get(),
            flag(*accept)
        ),
        FriendsRequest::Delete { from, friend } => format!("delete from={} friend={}", from.get(), friend.get()),
        FriendsRequest::Block {
            from,
            target,
            max_blacklist,
        } => format!("block from={} target={} max={max_blacklist}", from.get(), target.get()),
        FriendsRequest::Unblock { from, target } => format!("unblock from={} target={}", from.get(), target.get()),
        FriendsRequest::Talk { from, to, text } => {
            format!("talk from={} to={} text={}", from.get(), to.get(), escape(text))
        }
    }
}

fn friends_request_of(words: &[&str]) -> Option<FriendsRequest> {
    let (&name, rest) = words.split_first()?;
    let f = Fields::of(rest)?;
    Some(match name {
        "invite" => FriendsRequest::Invite {
            from: f.character("from")?,
            to: f.character("to")?,
            max_friends: f.num("max")?,
        },
        "answer" => FriendsRequest::Answer {
            inviter: f.character("inviter")?,
            invitee: f.character("invitee")?,
            accept: flag_of(f.raw("accept")?)?,
            max_friends: f.num("max")?,
        },
        "delete" => FriendsRequest::Delete {
            from: f.character("from")?,
            friend: f.character("friend")?,
        },
        "block" => FriendsRequest::Block {
            from: f.character("from")?,
            target: f.character("target")?,
            max_blacklist: f.num("max")?,
        },
        "unblock" => FriendsRequest::Unblock {
            from: f.character("from")?,
            target: f.character("target")?,
        },
        "talk" => FriendsRequest::Talk {
            from: f.character("from")?,
            to: f.character("to")?,
            text: unescape(f.raw("text")?)?.into_boxed_str(),
        },
        _ => return None,
    })
}

fn loaded_text(relations: &[LoadedRelation]) -> String {
    list_text(relations, |r| {
        format!("{}:{}:{}", r.related.get(), r.relation.code(), escape(&r.name))
    })
}

fn loaded_of(text: &str) -> Option<Box<[LoadedRelation]>> {
    list_of(text, |item| {
        let parts: Vec<&str> = item.split(':').collect();
        let &[related, relation, name] = parts.as_slice() else {
            return None;
        };
        Some(LoadedRelation {
            related: CharacterId::new(related.parse().ok()?),
            relation: RelationType::from_code(relation.parse().ok()?)?,
            name: unescape(name)?.into_boxed_str(),
        })
    })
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
        "chat" => chat_answer_of(rest).map(RealmAnswer::Chat),
        "friends" => friends_answer_of(rest).map(RealmAnswer::Friends),
        "mail" => crate::mail::answer_of(rest).map(RealmAnswer::Mail),
        "families" => match rest {
            [word] => wire::of_word(word).map(|a| RealmAnswer::Families(Box::new(a))),
            _ => None,
        },
        "bazaar" => bazaar_answer_of(rest).map(RealmAnswer::Bazaar),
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
                RealmRequest::Chat(request) => format!("chat {}", chat_request_text(request)),
                RealmRequest::Friends(request) => format!("friends {}", friends_request_text(request)),
                RealmRequest::Mail(request) => format!("mail {}", crate::mail::request_text(request)),
                RealmRequest::Families(request) => format!("families {}", wire::to_word(&**request)),
                RealmRequest::Bazaar(request) => format!("bazaar {}", bazaar_request_text(request)),
            };
            format!("request shard={shard} {request}")
        }
        RealmInbound::WriteDone { op, result } => format!("write_done op={} result={}", op.0, result.name()),
        RealmInbound::Loaded { character, relations } => {
            format!(
                "loaded character={} relations={}",
                character.get(),
                loaded_text(relations)
            )
        }
        RealmInbound::LoadFailed { character } => format!("load_failed character={}", character.get()),
        RealmInbound::CharacterDeleted { character, at } => {
            format!("character_deleted character={} at={at}", character.get())
        }
        RealmInbound::Mail(done) => format!("mailed {}", crate::mail::done_text(done)),
        RealmInbound::FamilyDisbanded { family } => format!("family_disbanded family={}", family.get()),
        RealmInbound::ReindexBazaar { keys } => {
            let keys: Vec<String> = keys
                .iter()
                .map(|(id, k)| {
                    format!(
                        "{id}:{}:{}:{}:{}:{}:{}",
                        k.category, k.subs[0], k.subs[1], k.level, k.rarity, k.upgrade
                    )
                })
                .collect();
            format!(
                "reindex_bazaar keys={}",
                if keys.is_empty() {
                    "-".to_owned()
                } else {
                    keys.join(",")
                }
            )
        }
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
        ["loaded", rest @ ..] => {
            let f = Fields::of(rest)?;
            Some(RealmInbound::Loaded {
                character: f.character("character")?,
                relations: loaded_of(f.raw("relations")?)?,
            })
        }
        ["load_failed", rest @ ..] => {
            let f = Fields::of(rest)?;
            Some(RealmInbound::LoadFailed {
                character: f.character("character")?,
            })
        }
        ["character_deleted", rest @ ..] => {
            let f = Fields::of(rest)?;
            Some(RealmInbound::CharacterDeleted {
                character: f.character("character")?,
                // Format 14's first writers wrote no time.
                at: f.raw("at").map_or(Some(0), |at| at.parse().ok())?,
            })
        }
        ["mailed", rest @ ..] => crate::mail::done_of(rest).map(RealmInbound::Mail),
        ["reindex_bazaar", rest @ ..] => {
            let f = Fields::of(rest)?;
            let keys = match f.raw("keys")? {
                "-" => Vec::new(),
                keys => keys
                    .split(',')
                    .map(|entry| {
                        let mut n = entry.split(':');
                        let mut next = || n.next()?.parse::<u64>().ok();
                        let id = next()?;
                        let mut byte = || u8::try_from(next()?).ok();
                        let keys = SearchKeys {
                            category: byte()?,
                            subs: [byte()?, byte()?],
                            level: byte()?,
                            rarity: byte()?,
                            upgrade: byte()?,
                        };
                        n.next().is_none().then_some((id, keys))
                    })
                    .collect::<Option<Vec<_>>>()?,
            };
            Some(RealmInbound::ReindexBazaar {
                keys: keys.into_boxed_slice(),
            })
        }
        ["family_disbanded", rest @ ..] => {
            let f = Fields::of(rest)?;
            Some(RealmInbound::FamilyDisbanded {
                family: ids::FamilyId::new(f.num("family")?),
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
                "chat" => RealmRequest::Chat(chat_request_of(rest)?),
                "friends" => RealmRequest::Friends(friends_request_of(rest)?),
                "mail" => RealmRequest::Mail(crate::mail::request_of(rest)?),
                "families" => match rest {
                    [word] => RealmRequest::Families(Box::new(wire::of_word(word)?)),
                    _ => return None,
                },
                "bazaar" => RealmRequest::Bazaar(bazaar_request_of(rest)?),
                _ => return None,
            };
            Some(RealmInbound::Request { shard, request })
        }
        _ => None,
    }
}

/// A listing as one word: its fields joined by `,`, the texts escaped.
#[must_use]
pub fn listing_text(l: &Listing) -> String {
    let k = l.keys;
    format!(
        "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
        l.id,
        l.seller.get(),
        escape(&l.seller_name),
        l.item_id.get(),
        l.vnum,
        escape(&l.item),
        l.amount,
        l.sold,
        l.price,
        flag(l.package),
        flag(l.medal),
        l.days,
        l.listed_at,
        l.expires_at,
        l.gold_held,
        l.sale_fee_percent,
        l.version,
        k.category,
        k.subs[0],
        k.subs[1],
        k.level,
        k.rarity,
        k.upgrade,
    )
}

/// A listing as [`listing_text`] writes it.
#[must_use]
pub fn listing_of(text: &str) -> Option<Listing> {
    let mut n = text.split(',');
    let mut next = || n.next();
    let listing = Listing {
        id: next()?.parse().ok()?,
        seller: CharacterId::new(next()?.parse().ok()?),
        seller_name: unescape(next()?)?.into_boxed_str(),
        item_id: ItemInstanceId::new(next()?.parse().ok()?),
        vnum: next()?.parse().ok()?,
        item: unescape(next()?)?.into_boxed_str(),
        amount: next()?.parse().ok()?,
        sold: next()?.parse().ok()?,
        price: next()?.parse().ok()?,
        package: flag_of(next()?)?,
        medal: flag_of(next()?)?,
        days: next()?.parse().ok()?,
        listed_at: next()?.parse().ok()?,
        expires_at: next()?.parse().ok()?,
        gold_held: next()?.parse().ok()?,
        sale_fee_percent: next()?.parse().ok()?,
        version: next()?.parse().ok()?,
        keys: SearchKeys {
            category: next()?.parse().ok()?,
            subs: [next()?.parse().ok()?, next()?.parse().ok()?],
            level: next()?.parse().ok()?,
            rarity: next()?.parse().ok()?,
            upgrade: next()?.parse().ok()?,
        },
    };
    next().is_none().then_some(listing)
}

fn bazaar_write_of(text: &str) -> Option<RealmWrite> {
    let (kind, rest) = text.split_once(':')?;
    let numbers = || {
        rest.split(',')
            .map(|n| n.parse::<u64>().ok())
            .collect::<Option<Vec<_>>>()
    };
    Some(match kind {
        "bazaar_list" => RealmWrite::BazaarList(Box::new(listing_of(rest)?)),
        "bazaar_buy" => match numbers()?.as_slice() {
            &[listing, version, amount, gold] => RealmWrite::BazaarBuy {
                listing,
                version,
                amount: u16::try_from(amount).ok()?,
                gold,
            },
            _ => return None,
        },
        "bazaar_claim" => match numbers()?.as_slice() {
            &[listing, seller, version] => RealmWrite::BazaarClaim {
                listing,
                seller: CharacterId::new(seller),
                version,
            },
            _ => return None,
        },
        "bazaar_mod" => match numbers()?.as_slice() {
            &[listing, seller, version, price] => RealmWrite::BazaarMod {
                listing,
                seller: CharacterId::new(seller),
                version,
                price,
            },
            _ => return None,
        },
        _ => return None,
    })
}

fn bazaar_op_text(op: &BazaarOp) -> String {
    format!(
        "kind={} character={} listing={} amount={} price={} now={} max={} page_size={} item={} source={} write={}",
        op.kind.name(),
        op.character.get(),
        op.listing,
        op.amount,
        op.price,
        op.now,
        op.max_listings,
        op.page_size,
        op.item.as_deref().map_or_else(|| "-".to_owned(), listing_text),
        op.source.map_or_else(
            || "-".to_owned(),
            |source| {
                format!(
                    "{}.{}.{}.{}",
                    source.pocket.code(),
                    source.slot,
                    source.item.get(),
                    source.fee
                )
            },
        ),
        write_text(&op.write),
    )
}

fn bazaar_op_of(f: &Fields<'_>) -> Option<BazaarOp> {
    Some(BazaarOp {
        kind: BazaarOpKind::from_name(f.raw("kind")?)?,
        character: f.character("character")?,
        listing: f.num("listing")?,
        amount: f.num("amount")?,
        price: f.num("price")?,
        now: f.num("now")?,
        max_listings: f.num("max")?,
        page_size: f.num("page_size")?,
        item: match f.raw("item")? {
            "-" => None,
            text => Some(Box::new(listing_of(text)?)),
        },
        // Format 14's first writers wrote none.
        source: match f.raw("source") {
            None | Some("-") => None,
            Some(text) => {
                let mut n = text.split('.');
                let source = crate::msg::ListSource {
                    pocket: ids::Pocket::from_code(n.next()?.parse().ok()?)?,
                    slot: n.next()?.parse().ok()?,
                    item: ItemInstanceId::new(n.next()?.parse().ok()?),
                    fee: match n.next() {
                        Some(fee) => fee.parse().ok()?,
                        None => 0,
                    },
                };
                if n.next().is_some() {
                    return None;
                }
                Some(source)
            }
        },
        write: write_of(f.raw("write")?)?,
    })
}

fn query_text(q: &SearchQuery) -> String {
    format!(
        "{},{},{},{},{},{},{},{},{}",
        q.page,
        q.page_size,
        q.category,
        q.sub,
        q.level,
        q.rarity,
        q.upgrade,
        q.order,
        list_text(&q.vnums, u32::to_string),
    )
}

fn query_of(text: &str) -> Option<SearchQuery> {
    let mut n = text.split(',');
    let mut next = || n.next();
    let query = SearchQuery {
        page: next()?.parse().ok()?,
        page_size: next()?.parse().ok()?,
        category: next()?.parse().ok()?,
        sub: next()?.parse().ok()?,
        level: next()?.parse().ok()?,
        rarity: next()?.parse().ok()?,
        upgrade: next()?.parse().ok()?,
        order: next()?.parse().ok()?,
        vnums: list_of(next()?, |word| word.parse().ok())?,
    };
    next().is_none().then_some(query)
}

fn bazaar_request_text(request: &BazaarRequest) -> String {
    match request {
        BazaarRequest::Search { character, now, query } => {
            format!(
                "search character={} now={now} query={}",
                character.get(),
                query_text(query)
            )
        }
        BazaarRequest::Mine {
            character,
            now,
            page,
            filter,
            page_size,
        } => format!(
            "mine character={} now={now} page={page} filter={filter} page_size={page_size}",
            character.get()
        ),
        BazaarRequest::Quote {
            character,
            listing,
            price,
        } => format!("quote character={} listing={listing} price={price}", character.get()),
    }
}

fn bazaar_request_of(words: &[&str]) -> Option<BazaarRequest> {
    let (&name, rest) = words.split_first()?;
    let f = Fields::of(rest)?;
    let character = f.character("character")?;
    Some(match name {
        "search" => BazaarRequest::Search {
            character,
            now: f.num("now")?,
            query: Box::new(query_of(f.raw("query")?)?),
        },
        "mine" => BazaarRequest::Mine {
            character,
            now: f.num("now")?,
            page: f.num("page")?,
            filter: f.num("filter")?,
            page_size: f.num("page_size")?,
        },
        "quote" => BazaarRequest::Quote {
            character,
            listing: f.num("listing")?,
            price: f.num("price")?,
        },
        _ => return None,
    })
}

fn bazaar_answer_text(answer: &BazaarAnswer) -> String {
    match answer {
        BazaarAnswer::Search {
            character,
            page,
            now,
            listings,
        } => format!(
            "search character={} page={page} now={now} listings={}",
            character.get(),
            list_text(listings, listing_text)
        ),
        BazaarAnswer::Mine {
            character,
            page,
            now,
            listings,
        } => format!(
            "mine character={} page={page} now={now} listings={}",
            character.get(),
            list_text(listings, listing_text)
        ),
        BazaarAnswer::Quote {
            character,
            price,
            listing,
        } => format!(
            "quote character={} price={price} listing={}",
            character.get(),
            listing.as_deref().map_or_else(|| "-".to_owned(), listing_text)
        ),
        BazaarAnswer::Sold {
            seller,
            listing,
            vnum,
            amount,
        } => format!(
            "sold character={} listing={listing} vnum={vnum} amount={amount}",
            seller.get()
        ),
    }
}

fn bazaar_answer_of(words: &[&str]) -> Option<BazaarAnswer> {
    let (&name, rest) = words.split_first()?;
    let f = Fields::of(rest)?;
    let character = f.character("character")?;
    Some(match name {
        "search" => BazaarAnswer::Search {
            character,
            page: f.num("page")?,
            now: f.num("now")?,
            listings: list_of(f.raw("listings")?, listing_of)?,
        },
        "mine" => BazaarAnswer::Mine {
            character,
            page: f.num("page")?,
            now: f.num("now")?,
            listings: list_of(f.raw("listings")?, listing_of)?,
        },
        "quote" => BazaarAnswer::Quote {
            character,
            price: f.num("price")?,
            listing: match f.raw("listing")? {
                "-" => None,
                text => Some(Box::new(listing_of(text)?)),
            },
        },
        "sold" => BazaarAnswer::Sold {
            seller: character,
            listing: f.num("listing")?,
            vnum: f.num("vnum")?,
            amount: f.num("amount")?,
        },
        _ => return None,
    })
}

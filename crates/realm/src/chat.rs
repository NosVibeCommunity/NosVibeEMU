//! Chat across channels (D160, `docs/spec/chat/chat.md`): whispers found by name and checked on the receiver's side
//! before anything is echoed, and shouts (speakers, item speakers, hero chat) to everyone who takes them.

use crate::directory::Directory;
use crate::friends::Relations;
use crate::msg::{ChatAnswer, ChatRequest, RealmAnswer, ShardIndex, ShoutKind, ShoutScope, WhisperRefusal};
use ids::CharacterId;
use std::collections::BTreeMap;

/// The option bit of a character that blocks whispers (`gop 4`, stored inverted).
///
/// Source: reference servers, the character option enum (whisper blocked is option 4).
pub const WHISPER_BLOCKED: u32 = 1 << 3;

/// The option bit of a character that blocks speakers and hero chat (`gop 10`).
///
/// Source: reference servers, the character option enum (hero chat blocked is option 10) and the speaker broadcast
/// (receivers with it are skipped).
pub const HERO_CHAT_BLOCKED: u32 = 1 << 9;

/// What a chat request comes to: answers, each for a shard.
#[must_use]
pub fn route(directory: &Directory, relations: &Relations, request: &ChatRequest) -> Vec<(ShardIndex, RealmAnswer)> {
    match request {
        ChatRequest::Whisper { from, gm, to, text } => whisper(directory, relations, *from, *gm, to, text),
        ChatRequest::Shout {
            from,
            kind,
            scope,
            text,
        } => shout(directory, relations, *from, kind, *scope, text),
    }
}

/// A whisper: the receiver found by name without case; refused (and told to the sender alone) when it is offline,
/// blocks whispers, or blacklists the sender (a game master passes both), or as offline while its blacklist is not
/// read yet (a game master passes); else the receiver's line and the sender's
/// echo, each with the other's channel when they differ. A whisper to oneself is dropped.
///
/// Source: reference servers, the whisper handler and its cross-channel receive handler (the checks on the receiver's
/// side: whisper blocked, then the blacklist, both skipped for a game master); D160 (the checks before the echo).
fn whisper(
    directory: &Directory,
    relations: &Relations,
    from: CharacterId,
    gm: bool,
    to: &str,
    text: &str,
) -> Vec<(ShardIndex, RealmAnswer)> {
    let Some(sender) = directory.get(from) else {
        return Vec::new();
    };
    let refused = |why| {
        vec![(
            sender.shard,
            RealmAnswer::Chat(ChatAnswer::WhisperRefused { sender: from, why }),
        )]
    };
    let Some((receiver, entry)) = directory.by_name(to) else {
        return refused(WhisperRefusal::Offline);
    };
    if receiver == from {
        return Vec::new();
    }
    if !gm && entry.profile.options & WHISPER_BLOCKED != 0 {
        return refused(WhisperRefusal::Blocked);
    }
    if !gm && relations.blacklists(receiver, from) {
        return refused(WhisperRefusal::Blacklisted);
    }
    // Its blacklist is not read yet (its load is in flight): refused as offline until it is (fails closed).
    if !gm && !relations.is_loaded(receiver) {
        return refused(WhisperRefusal::Offline);
    }
    let crossed = sender.profile.channel != entry.profile.channel;
    vec![
        (
            sender.shard,
            RealmAnswer::Chat(ChatAnswer::WhisperSent {
                sender: from,
                to: entry.profile.name.clone(),
                channel: crossed.then_some(entry.profile.channel),
                text: text.into(),
            }),
        ),
        (
            entry.shard,
            RealmAnswer::Chat(ChatAnswer::Whisper {
                receiver,
                from,
                name: sender.profile.name.clone(),
                gm,
                channel: crossed.then_some(sender.profile.channel),
                text: text.into(),
            }),
        ),
    ]
}

/// A shout: everyone online in its scope, but who blocks speakers and (a speaker's) who blacklists the sender or whose
/// blacklist is not read yet; one answer per shard, its receivers in character order.
///
/// Source: reference servers, the speaker event (its broadcast skips who blocks speakers and who blacklists the
/// sender) and the hero packet handler (who blocks speakers only).
fn shout(
    directory: &Directory,
    relations: &Relations,
    from: CharacterId,
    kind: &ShoutKind,
    scope: ShoutScope,
    text: &str,
) -> Vec<(ShardIndex, RealmAnswer)> {
    let Some(sender) = directory.get(from) else {
        return Vec::new();
    };
    let blacklist_checked = !matches!(kind, ShoutKind::Hero);
    let mut by_shard: BTreeMap<ShardIndex, Vec<CharacterId>> = BTreeMap::new();
    for (character, entry) in directory.iter() {
        if let ShoutScope::Channel(channel) = scope
            && entry.profile.channel != channel
        {
            continue;
        }
        if entry.profile.options & HERO_CHAT_BLOCKED != 0 {
            continue;
        }
        // A receiver whose blacklist is not read yet (its load is in flight) is skipped: it fails closed.
        if blacklist_checked && (relations.blacklists(character, from) || !relations.is_loaded(character)) {
            continue;
        }
        by_shard.entry(entry.shard).or_default().push(character);
    }
    by_shard
        .into_iter()
        .map(|(shard, receivers)| {
            (
                shard,
                RealmAnswer::Chat(ChatAnswer::Shout {
                    receivers: receivers.into_boxed_slice(),
                    from,
                    name: sender.profile.name.clone(),
                    kind: kind.clone(),
                    text: text.into(),
                }),
            )
        })
        .collect()
}

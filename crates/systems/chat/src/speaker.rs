//! Shouts: the speaker item and its text box, the item speaker, and hero chat. The sender is checked here; the realm
//! sends the line to everyone in scope who takes it (not who blocks speakers, nor, for a speaker, who blacklists the
//! sender).

use crate::messages::{self, chat, line, refused_when_muted};
use crate::{Reads, SPEAKER_GURI};
use content::ChatScope;
use game_api::items::{ItemEvent, ItemEventKind, ItemPlace};
use game_api::realm::{ChatAnswer, ChatRequest, RealmRequest, ShoutKind, ShoutScope};
use game_api::{Ctx, Event, GameTime, ItemUseCall, ItemUsed, PacketError, PlayerKey, Role};
use ids::{ItemVnum, Pocket};
use packets::chat::{ChatColor, ChatText, Guri, HeroChat, MessageKind, Rest, SayItem, ScreenMessage, Speech};
use packets::entity::EntityRef;

/// `guri 4`'s data that marks an item speaker.
///
/// Source: reference servers, the interaction guri handler (`999`: the item speaker).
pub const ITEM_SPEAKER: i64 = 999;

/// `guri 4 3 …`: the plain speaker's argument.
pub const PLAIN_SPEAKER: i32 = 3;

/// The source of a speaker's item event.
const SOURCE: &str = "speaker";

/// A speaker's `u_i` (magical, effect 15): the client's text box opens (`guri 10 3 1 <id>`); nothing is spent until
/// the text comes back ([`speak`]).
///
/// Source: reference servers, the speaker item handler (`guri 10 3 1`; refused on a mount: no mounts yet).
///
/// # Errors
/// [`PacketError::NotNow`] without a player.
pub fn use_speaker(ctx: &mut Ctx<'_>, player: PlayerKey, _call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    let character = ctx.player(player).ok_or(PacketError::NotNow)?.character();
    ctx.send(
        player,
        &Guri {
            kind: 10,
            argument: Some(PLAIN_SPEAKER),
            user: Some(1),
            data: Some(i64::try_from(character.get()).unwrap_or(i64::MAX)),
            value: None,
        },
    );
    Ok(ItemUsed::Kept)
}

/// The first speaker the player holds, in the order `social.toml` spends them (the limited one first), and its slot.
fn held_speaker(ctx: &Ctx<'_>, player: PlayerKey) -> Option<ItemPlace> {
    let view = ctx.view::<Reads>();
    let p = ctx.player(player)?;
    view.social_rules().chat().speaker_items.iter().find_map(|&vnum| {
        p.items()
            .items()
            .find(|(place, item)| matches!(place, ItemPlace::Pocket(..)) && item.vnum == ItemVnum::new(vnum))
            .map(|(place, _)| place)
    })
}

/// Spends one item at `place` (it is there): a `changed` event with the amount left, or `destroyed` for the last one,
/// and the slot drawn again ([`Event::PocketSlotChanged`]).
fn spend(ctx: &mut Ctx<'_>, player: PlayerKey, place: ItemPlace) {
    let now = ctx.now();
    let Some(items) = ctx.player_mut(player).map(game_api::Player::items_mut) else {
        return;
    };
    let Some(item) = items.get_mut(place) else {
        return;
    };
    let (id, vnum) = (item.id, item.vnum);
    item.amount = item.amount.saturating_sub(1);
    let left = item.amount;
    if left == 0 {
        items.remove(place);
    }
    items.log(ItemEvent {
        at: now,
        kind: if left == 0 {
            ItemEventKind::Destroyed
        } else {
            ItemEventKind::Changed
        },
        item: Some(id),
        vnum,
        amount: if left == 0 { 1 } else { left },
        source: SOURCE.into(),
        detail: Some(r#"{"spent":1}"#.into()),
    });
    if let ItemPlace::Pocket(pocket, slot) = place {
        ctx.emit(Event::PocketSlotChanged { player, pocket, slot });
    }
}

/// Whether `player`'s last speaker is within the cooldown at `now`.
fn cooling(ctx: &Ctx<'_>, player: PlayerKey, now: GameTime, cooldown_ms: u32) -> bool {
    ctx.world()
        .social()
        .cache(player)
        .and_then(|cache| cache.last_speaker)
        .is_some_and(|at| now.millis_since(at) < u64::from(cooldown_ms))
}

/// An item speaker's text: its spaces written `|`, the part between the first `{` and the last `}` (the item's name the
/// client wrote) replaced by `%s` (the client writes the item's name there), trimmed. Safe on any text (D160: the
/// reference servers' fixed-width cut and missing braces crash).
#[must_use]
pub fn item_text(text: &str) -> String {
    let text = text.trim().replace([' ', '^'], "|");
    match (text.find('{'), text.rfind('}')) {
        (Some(open), Some(close)) if open < close => format!("{}{{%s}}{}", &text[..open], &text[close + 1..]),
        _ => text,
    }
}

/// An item speaker's line ([`item_text`]) cut to `max` characters, never inside the item's placeholder (`{%s}`, or a
/// `%s` the player typed: a cut one would leave the client a broken format); `None` when nothing is left (an empty or
/// blank text is no line: it would shift the item's `IconInfo` into the text's place in the packet).
#[must_use]
pub fn item_line(raw: &str, max: u16) -> Option<String> {
    let text = item_text(raw);
    let mut end = text
        .char_indices()
        .nth(usize::from(max))
        .map_or(text.len(), |(at, _)| at);
    for placeholder in ["{%s}", "%s"] {
        for (start, _) in text.match_indices(placeholder) {
            if start < end && start + placeholder.len() > end {
                end = start;
            }
        }
    }
    let cut = text.get(..end).unwrap_or_default().trim_matches('|');
    (!cut.is_empty()).then(|| cut.to_owned())
}

/// The shout's scope: every channel, or the player's own.
fn scope(rule: ChatScope, ctx: &Ctx<'_>, player: PlayerKey) -> Option<ShoutScope> {
    Some(match rule {
        ChatScope::Realm => ShoutScope::Realm,
        ChatScope::Channel => ShoutScope::Channel(ctx.player(player)?.channel()),
    })
}

/// `guri 4 3 <user> <data> <text>` (a speaker) or `guri 4 <argument> <user> 999 <pocket> <slot> <text>` (an item
/// speaker): the player holds a speaker; not muted (the mute's line); not within `[chat] speaker_cooldown_ms` (20 s)
/// of its last one (dropped, the speaker kept); for an item speaker, an item at that pocket and slot and a text
/// ([`item_line`]: an empty one dropped, the speaker kept; cut never inside the item's placeholder). Then the speaker
/// is spent (the limited one first), and the line shouted through the realm (`[chat] speaker_scope`).
///
/// Source: reference servers, the interaction guri handler (cases 3 and 999: the speaker held, the mute, the item at
/// its slot; the item speaker's text with `|` for spaces and `%s` for the item's name) and the speaker event (the
/// 20 s cooldown, one reference; the limited speaker spent first, after the broadcast); D160 (spent after every check,
/// the text read safely).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `guri`.
pub fn speak(ctx: &mut Ctx<'_>, player: PlayerKey, raw: &str) -> Result<(), PacketError> {
    let packet: Guri<'_> = game_api::decode(raw)?;
    if packet.kind != SPEAKER_GURI {
        return Ok(());
    }
    let item_speaker = packet.data == Some(ITEM_SPEAKER);
    if !item_speaker && packet.argument != Some(PLAIN_SPEAKER) {
        return Ok(());
    }
    let Some(value) = packet.value.map(|Rest(value)| value) else {
        return Ok(());
    };
    let Some(speaker) = held_speaker(ctx, player) else {
        return Ok(());
    };
    let view = ctx.view::<Reads>();
    let rules = view.social_rules().chat();
    let (kind, text) = if item_speaker {
        let mut words = value.splitn(3, [' ', '^']);
        let (Some(pocket), Some(slot)) = (words.next(), words.next()) else {
            return Ok(());
        };
        let (Some(pocket), Ok(slot)) = (pocket.parse().ok().and_then(Pocket::from_code), slot.parse::<u8>()) else {
            return Ok(());
        };
        let Some(vnum) = ctx
            .player(player)
            .and_then(|p| p.items().get(ItemPlace::Pocket(pocket, slot)))
            .map(|item| item.vnum.get())
        else {
            return Ok(());
        };
        // An empty or blank text is dropped before anything is spent, as a plain speaker's is.
        let Some(text) = item_line(words.next().unwrap_or(""), rules.speaker_max_chars) else {
            return Ok(());
        };
        let info = format!("IconInfo {vnum}");
        (
            ShoutKind::ItemSpeaker {
                vnum,
                info: info.into_boxed_str(),
            },
            text,
        )
    } else {
        let Some(text) = line(value, rules.speaker_max_chars) else {
            return Ok(());
        };
        (ShoutKind::Speaker, text)
    };
    if refused_when_muted(ctx, player) {
        return Ok(());
    }
    let now = ctx.now();
    if cooling(ctx, player, now, rules.speaker_cooldown_ms) {
        return Ok(());
    }
    let (Some(scope), Some(from)) = (
        scope(rules.speaker_scope, ctx, player),
        ctx.player(player).map(game_api::Player::character),
    ) else {
        return Ok(());
    };
    spend(ctx, player, speaker);
    ctx.social_mut().cache_mut(player).last_speaker = Some(now);
    ctx.realm(RealmRequest::Chat(ChatRequest::Shout {
        from,
        kind,
        scope,
        text: text.into_boxed_str(),
    }));
    Ok(())
}

/// `hero <text>`: a game master's (the hero reputations come with the reputation ranks of a later phase), cut to
/// `[chat] hero_max_chars` (60) and trimmed, the mute checked; shouted through the realm (`[chat] hero_scope`). Anyone
/// else is told in red.
///
/// Source: reference servers, the hero packet handler (a game master or a hero reputation icon; trimmed and cut to
/// 60; everyone who does not block speakers); D160 (the mute checked).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `hero`.
pub fn hero(ctx: &mut Ctx<'_>, player: PlayerKey, raw: &str) -> Result<(), PacketError> {
    let packet: HeroChat<'_> = game_api::decode(raw)?;
    let Some(p) = ctx.player(player) else {
        return Ok(());
    };
    if p.role() < Role::GameMaster {
        chat(ctx, player, ChatColor::RED, messages::NOT_HERO);
        return Ok(());
    }
    let from = p.character();
    let view = ctx.view::<Reads>();
    let rules = view.social_rules().chat();
    let Some(text) = line(packet.message.raw(), rules.hero_max_chars) else {
        return Ok(());
    };
    if refused_when_muted(ctx, player) {
        return Ok(());
    }
    let Some(scope) = scope(rules.hero_scope, ctx, player) else {
        return Ok(());
    };
    ctx.realm(RealmRequest::Chat(ChatRequest::Shout {
        from,
        kind: ShoutKind::Hero,
        scope,
        text: text.into_boxed_str(),
    }));
    Ok(())
}

/// A shout the realm routed, to its receivers on this shard: a speaker's `say <receiver> 13 <Speaker> [<name>]:
/// <text>` (the whole line cut to `[chat] speaker_max_chars`, 120), an item speaker's `sayitemt`, hero chat's `msg 5
/// [<name>]: <text>`.
///
/// Source: reference servers, the speaker event (the receiver's own ID as the speaker, colour 13, the header
/// `<Speaker> [<name>]: `, cut to 120; the item speaker line) and the hero packet handler (`msg 5`).
pub fn shouted(ctx: &mut Ctx<'_>, answer: &ChatAnswer) {
    let ChatAnswer::Shout {
        receivers,
        from,
        name,
        kind,
        text,
    } = answer
    else {
        return;
    };
    let view = ctx.view::<Reads>();
    let max = usize::from(view.social_rules().chat().speaker_max_chars);
    let speaker_line: String = format!("<{}> [{name}]: {text}", messages::SPEAKER)
        .chars()
        .take(max)
        .collect();
    let hero_line = format!("[{name}]: {text}");
    for &receiver in receivers {
        let Some(player) = ctx.world().player_by_character(receiver) else {
            continue;
        };
        match kind {
            ShoutKind::Speaker => ctx.send(
                player,
                &Speech {
                    speaker: EntityRef::player(receiver).into(),
                    color: ChatColor::LIGHT_PURPLE,
                    message: ChatText::new(&speaker_line),
                },
            ),
            ShoutKind::ItemSpeaker { vnum, info } => ctx.send(
                player,
                &SayItem {
                    sender: EntityRef::player(*from),
                    color: ChatColor::BLACK_PURPLE,
                    unknown_4: 1,
                    vnum: *vnum,
                    name,
                    message: text,
                    info: Rest(info),
                },
            ),
            ShoutKind::Hero => ctx.send(
                player,
                &ScreenMessage {
                    kind: MessageKind::BottomRed,
                    message: ChatText::new(&hero_line),
                },
            ),
        }
    }
}

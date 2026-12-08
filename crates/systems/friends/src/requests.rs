//! The friend and blacklist packets, and the realm's answers.

use crate::{Reads, messages};
use game_api::realm::{FriendsAnswer, FriendsRequest, RealmAnswer, RealmRequest, RelationType};
use game_api::social::InviteKind;
use game_api::{Ctx, PacketError, PlayerKey};
use ids::CharacterId;
use packets::chat::{ChatColor, ChatText, MessageKind, ScreenMessage, Speech};
use packets::entity::EntityRef;
use packets::friends::{
    Blacklist, BlacklistDelete, BlacklistEntry, BlacklistInsert, Entries, FriendDelete, FriendEntry, FriendInsert,
    FriendKind, FriendList, FriendMessage, FriendRequestKind, FriendState, FriendStatus, FriendTalk,
};
use packets::ui::{Dialog, DialogAnswer, Info};
use std::borrow::Cow;

/// The player's character.
fn character(ctx: &Ctx<'_>, player: PlayerKey) -> Result<CharacterId, PacketError> {
    ctx.player(player)
        .map(game_api::Player::character)
        .ok_or(PacketError::NotNow)
}

/// `fins <1|2|0> <character>`: an invitation goes to the realm, which checks both sides; an answer needs the pending
/// invitation (taken here, on the invited player's shard), then goes to the realm too. Oneself is dropped.
///
/// Source: reference servers, the friend request packet handler and the relation friend event (an invitation; an
/// answer only to a pending invitation, which it removes).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `fins`; [`PacketError::NotNow`] without a player.
pub fn invite_or_answer(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: FriendInsert = game_api::decode(line)?;
    let me = character(ctx, player)?;
    if packet.character == me {
        return Ok(());
    }
    let max_friends = ctx.view::<Reads>().social_rules().friends().max_friends;
    let request = match packet.kind {
        FriendRequestKind::Invite => {
            invite(ctx, player, packet.character)?;
            return Ok(());
        }
        FriendRequestKind::Accept | FriendRequestKind::Refuse => {
            let now = ctx.now();
            if !ctx
                .social_mut()
                .invitations
                .take(packet.character, me, InviteKind::Friend, now)
            {
                return Ok(());
            }
            FriendsRequest::Answer {
                inviter: packet.character,
                invitee: me,
                accept: packet.kind == FriendRequestKind::Accept,
                max_friends,
            }
        }
    };
    ctx.realm(RealmRequest::Friends(request));
    Ok(())
}

/// A friend invitation from `player` to `to` (`fins 1`, `$fl`): to the realm, which checks both sides; oneself is
/// dropped.
///
/// # Errors
/// [`PacketError::NotNow`] without a player.
pub fn invite(ctx: &mut Ctx<'_>, player: PlayerKey, to: CharacterId) -> Result<(), PacketError> {
    let from = character(ctx, player)?;
    if to == from {
        return Ok(());
    }
    let max_friends = ctx.view::<Reads>().social_rules().friends().max_friends;
    ctx.realm(RealmRequest::Friends(FriendsRequest::Invite { from, to, max_friends }));
    Ok(())
}

/// `fdel <character>`: the realm deletes the friendship's two rows (a spouse is not deleted), the friend offline too.
///
/// # Errors
/// As [`invite_or_answer`].
pub fn delete(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: FriendDelete = game_api::decode(line)?;
    let from = character(ctx, player)?;
    ctx.realm(RealmRequest::Friends(FriendsRequest::Delete {
        from,
        friend: packet.character,
    }));
    Ok(())
}

/// `blins <character>`: the realm blacklists it (online, on another channel or offline), within `[friends]
/// max_blacklist`.
///
/// # Errors
/// As [`invite_or_answer`].
pub fn block(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: BlacklistInsert = game_api::decode(line)?;
    block_character(ctx, player, packet.character)
}

/// `player` blacklists `target` (`blins`, `$bl`): to the realm, within `[friends] max_blacklist`.
///
/// # Errors
/// [`PacketError::NotNow`] without a player.
pub fn block_character(ctx: &mut Ctx<'_>, player: PlayerKey, target: CharacterId) -> Result<(), PacketError> {
    let from = character(ctx, player)?;
    let max_blacklist = ctx.view::<Reads>().social_rules().friends().max_blacklist;
    ctx.realm(RealmRequest::Friends(FriendsRequest::Block {
        from,
        target,
        max_blacklist,
    }));
    Ok(())
}

/// `bldel <character>`: the realm takes it off the blacklist.
///
/// # Errors
/// As [`invite_or_answer`].
pub fn unblock(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: BlacklistDelete = game_api::decode(line)?;
    let from = character(ctx, player)?;
    ctx.realm(RealmRequest::Friends(FriendsRequest::Unblock {
        from,
        target: packet.character,
    }));
    Ok(())
}

/// `btk <character> <text>`: cut to `[chat] friend_max_chars` (60) and trimmed, an empty one or one to oneself
/// dropped, a muted player told how long it has left; else to the realm, which delivers it to the friend wherever it
/// is (`talk`), or says it is offline (never kept for later).
///
/// Source: reference servers, the friend message handler (empty or oneself dropped; cut to 60 and trimmed; a friend or
/// spouse only; `talk <sender> <text>` on any channel; offline: `msg 0`, nothing kept); D160 (the mute checked).
///
/// # Errors
/// As [`invite_or_answer`].
pub fn talk(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: FriendMessage<'_> = game_api::decode(line)?;
    let from = character(ctx, player)?;
    if packet.character == from {
        return Ok(());
    }
    let max = ctx.view::<Reads>().social_rules().chat().friend_max_chars;
    let cut: String = packet.message.chars().take(usize::from(max)).collect();
    let text = cut.trim();
    if text.is_empty() {
        return Ok(());
    }
    if ctx.is_muted(player) {
        let now = ctx.wall_now();
        let left = ctx
            .player(player)
            .and_then(|p| p.progress().social().muted_until)
            .map_or(0, |until| until.0.saturating_sub(now.0).max(0) / 1_000_000);
        let line = format!(
            "Remaining punishment duration: {:02}:{:02}:{:02}",
            left / 3600,
            left / 60 % 60,
            left % 60
        );
        chat_line(ctx, player, ChatColor::RED, &line);
        return Ok(());
    }
    ctx.realm(RealmRequest::Friends(FriendsRequest::Talk {
        from,
        to: packet.character,
        text: text.into(),
    }));
    Ok(())
}

/// A chat line to a player, the player itself as the speaker.
fn chat_line(ctx: &mut Ctx<'_>, player: PlayerKey, color: ChatColor, text: &str) {
    let Ok(character) = character(ctx, player) else {
        return;
    };
    ctx.send(
        player,
        &Speech {
            speaker: EntityRef::player(character).into(),
            color,
            message: ChatText::new(text),
        },
    );
}

/// The client's code of a friend list relation.
///
/// Source: reference servers, the character relation type enum (friend `0`, hidden spouse `2`, spouse `5`; stored
/// friends are `1` in `character_relations`, migration 0007).
const fn kind_of(relation: RelationType) -> FriendKind {
    match relation {
        RelationType::Spouse => FriendKind::Spouse,
        RelationType::HiddenSpouse => FriendKind::HiddenSpouse,
        RelationType::Friend | RelationType::Blacklisted => FriendKind::Friend,
    }
}

/// The realm's friends answers for this shard's players.
///
/// Source: reference servers, the relation handlers and consumers: the `info` of each outcome (`msg 0` for friend
/// chat), the invitation's `dlg` (`#fins^2^<id>` and `#fins^0^<id>`), `finit` and `blinit` after each change and at
/// entry, a friend's `finfo` with the information chat line at its login and logout, friend chat's `talk`.
pub fn answered(ctx: &mut Ctx<'_>, answer: &RealmAnswer) {
    let RealmAnswer::Friends(answer) = answer else {
        return;
    };
    match answer {
        FriendsAnswer::Notice { to, notice } => {
            let Some(player) = ctx.world().player_by_character(*to) else {
                return;
            };
            let (text, middle) = messages::notice(notice);
            if middle {
                ctx.send(
                    player,
                    &ScreenMessage {
                        kind: MessageKind::Middle,
                        message: ChatText::new(&text),
                    },
                );
            } else {
                ctx.send(
                    player,
                    &Info {
                        message: packets::chat::Rest(&text),
                    },
                );
            }
        }
        FriendsAnswer::Invited { invitee, inviter, name } => invited(ctx, *invitee, *inviter, name),
        FriendsAnswer::Lists {
            character,
            friends,
            blacklist,
        } => {
            let Some(player) = ctx.world().player_by_character(*character) else {
                return;
            };
            let entries: Vec<FriendEntry<'_>> = friends
                .iter()
                .map(|line| FriendEntry {
                    character: line.character,
                    kind: kind_of(line.relation),
                    online: line.online,
                    name: &line.name,
                })
                .collect();
            let blocked: Vec<BlacklistEntry<'_>> = blacklist
                .iter()
                .map(|(character, name)| BlacklistEntry {
                    character: *character,
                    name,
                })
                .collect();
            ctx.send(
                player,
                &FriendList {
                    entries: (!entries.is_empty()).then_some(Entries(Cow::Borrowed(entries.as_slice()))),
                },
            );
            ctx.send(
                player,
                &Blacklist {
                    entries: (!blocked.is_empty()).then_some(Entries(Cow::Borrowed(blocked.as_slice()))),
                },
            );
            let cache = ctx.social_mut().cache_mut(player);
            cache.blacklist = blacklist.iter().map(|(character, _)| *character).collect();
            cache.blacklist_ready = true;
        }
        FriendsAnswer::Status {
            to,
            friend,
            name,
            online,
        } => {
            let line = messages::status(name, *online);
            for &character in to {
                let Some(player) = ctx.world().player_by_character(character) else {
                    continue;
                };
                chat_line(ctx, player, ChatColor::YELLOW, &line);
                ctx.send(
                    player,
                    &FriendStatus {
                        status: FriendState {
                            character: *friend,
                            online: *online,
                            name,
                        },
                    },
                );
            }
        }
        FriendsAnswer::Talk { to, from, text } => {
            let Some(player) = ctx.world().player_by_character(*to) else {
                return;
            };
            ctx.send(
                player,
                &FriendTalk {
                    character: *from,
                    message: ChatText::new(text),
                },
            );
        }
    }
}

/// The realm let `inviter` invite `invitee`: the invitation kept on this shard until `[group] invite_timeout_ms` (60
/// s) and the question asked; an invitation already pending is not asked again.
///
/// Source: reference servers, the invitation event (a pending invitation of the same pair ignored; the friend `dlg`);
/// D161 (an invitation expires).
fn invited(ctx: &mut Ctx<'_>, invitee: CharacterId, inviter: CharacterId, name: &str) {
    let Some(player) = ctx.world().player_by_character(invitee) else {
        return;
    };
    let now = ctx.now();
    let timeout = ctx.view::<Reads>().social_rules().group().invite_timeout_ms;
    let invitations = &mut ctx.social_mut().invitations;
    if invitations.is_pending(inviter, invitee, InviteKind::Friend, now) {
        return;
    }
    invitations.expire(now);
    invitations.invite(
        inviter,
        invitee,
        InviteKind::Friend,
        now.plus_millis(u64::from(timeout)),
    );
    let id = i64::try_from(inviter.get()).unwrap_or(i64::MAX);
    let accept = [i64::from(FriendRequestKind::Accept as u8), id];
    let refuse = [i64::from(FriendRequestKind::Refuse as u8), id];
    let question = messages::invitation(name);
    ctx.send(
        player,
        &Dialog {
            yes: DialogAnswer {
                header: "fins",
                arguments: Cow::Borrowed(&accept),
            },
            no: DialogAnswer {
                header: "fins",
                arguments: Cow::Borrowed(&refuse),
            },
            message: ChatText::new(&question),
        },
    );
}

//! Members, ranks, rights and the family's talk (`docs/spec/families/families.md` §4–§7): `gjoin`, `gleave`,
//! `glist`, `fauth`, `fmg`, `fhis_cts`, `today_cts`, family chat (`:`), the `%` commands, and the seams (`frank_cts`,
//! the faction egg's `guri 750`).

use crate::Reads;
use crate::founding::{ask_disband, character, wall};
use crate::messages::{self, info, middle};
use crate::summary::{self, family};
use game_api::realm::RealmRequest;
use game_api::realm::families::{Authority, FamiliesRequest, FamilyRefusal, FamilyWindow};
use game_api::social::InviteKind;
use game_api::{Ctx, PacketError, PlayerKey};
use ids::CharacterId;
use packets::chat::ChatText;
use packets::families::requests::{
    FamilyJoin, FamilyJoinKind, FamilyLeave, FamilyListRequest, FamilyManage, FamilyRankingRequest,
    FamilyRightsRequest, TodayRequest,
};
use packets::ui::{Dialog, DialogAnswer, Question};
use std::borrow::Cow;

/// Microseconds in a day: the quote of the day's UTC day.
const DAY_MICROS: i64 = 86_400_000_000;

/// The UTC day (days since the epoch) of the step's wall-clock time.
pub(crate) fn utc_day(ctx: &Ctx<'_>) -> u32 {
    u32::try_from(wall(ctx).div_euclid(DAY_MICROS)).unwrap_or(0)
}

/// Sends a family request.
pub(crate) fn ask(ctx: &mut Ctx<'_>, request: FamiliesRequest) {
    ctx.realm(RealmRequest::Families(Box::new(request)));
}

/// The text of a family line as it is kept: spaces and `^` trimmed at both ends, a `^` as the space it is, cut to
/// `max` characters; `None` when nothing is left.
#[must_use]
pub fn cut(raw: &str, max: u16) -> Option<String> {
    let text: String = raw
        .trim_matches([' ', '^'])
        .chars()
        .map(|c| if c == '^' { ' ' } else { c })
        .take(usize::from(max))
        .collect();
    let text = text.trim_end().to_owned();
    (!text.is_empty()).then_some(text)
}

/// The realm asked `player` (invited by `inviter`) to join `family`: the invitation kept on this shard until `[group]
/// invite_timeout_ms` (60 s) and the first question asked (`dlg #gjoin^0^<inviter> #gjoin^1^<inviter>`).
///
/// Source: reference servers, the family invitation (two questions: `gjoin 0` then `gjoin 2`, `gjoin 1` no); D161
/// (an invitation expires).
pub fn invited(ctx: &mut Ctx<'_>, player: PlayerKey, inviter: CharacterId, inviter_name: &str, family_name: &str) {
    let Ok(me) = character(ctx, player) else {
        return;
    };
    let now = ctx.now();
    let timeout = ctx.view::<Reads>().social_rules().group().invite_timeout_ms;
    let invitations = &mut ctx.social_mut().invitations;
    invitations.expire(now);
    invitations.invite(inviter, me, InviteKind::Family, now.plus_millis(u64::from(timeout)));
    let text = messages::invited(inviter_name, family_name);
    question(ctx, player, inviter, FamilyJoinKind::PreAccepted, &text);
}

/// `dlg #gjoin^<yes>^<inviter> #gjoin^1^<inviter> <text>`.
fn question(ctx: &mut Ctx<'_>, player: PlayerKey, inviter: CharacterId, yes: FamilyJoinKind, text: &str) {
    let id = i64::try_from(inviter.get()).unwrap_or(i64::MAX);
    let accept = [yes as i64, id];
    let refuse = [FamilyJoinKind::Rejected as i64, id];
    ctx.send(
        player,
        &Dialog {
            yes: DialogAnswer {
                header: "gjoin",
                arguments: Cow::Borrowed(&accept),
            },
            no: DialogAnswer {
                header: "gjoin",
                arguments: Cow::Borrowed(&refuse),
            },
            message: ChatText::new(text),
        },
    );
}

/// `gjoin <0|1|2> <inviter>`: the answer to a pending family invitation (kept on this shard): `0` asks the second
/// question, `2` joins (the realm checks the family's room, the player's family and its rejoin cooldown), `1`
/// refuses (the inviter told). An answer without an invitation does nothing.
///
/// Source: reference servers, the `gjoin` handler (`FamilyJoinType` PreAccepted 0, Rejected 1, Accepted 2).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `gjoin`; [`PacketError::NotNow`] without a player.
pub fn join(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: FamilyJoin = game_api::decode(line)?;
    let me = character(ctx, player)?;
    let now = ctx.now();
    if packet.kind == FamilyJoinKind::PreAccepted {
        if ctx
            .world()
            .social()
            .invitations
            .is_pending(packet.inviter, me, InviteKind::Family, now)
        {
            question(
                ctx,
                player,
                packet.inviter,
                FamilyJoinKind::Accepted,
                messages::ASK_JOIN,
            );
        }
        return Ok(());
    }
    if !ctx
        .social_mut()
        .invitations
        .take(packet.inviter, me, InviteKind::Family, now)
    {
        return Ok(());
    }
    let view = ctx.view::<Reads>();
    let left = ctx
        .player(player)
        .and_then(|p| p.progress().social().family_left_at)
        .map(|at| at.0);
    let limits = summary::limits(view, None);
    let wall = wall(ctx);
    ask(
        ctx,
        FamiliesRequest::Answer {
            character: me,
            inviter: packet.inviter,
            accept: packet.kind == FamilyJoinKind::Accepted,
            left,
            limits,
            wall,
        },
    );
    Ok(())
}

/// `gleave` (the answer to `%Familyleave`'s `qna #gleave`): the member leaves (the head may not); its rejoin
/// cooldown starts.
///
/// Source: reference servers, the leave handler (the head refused); the client's texts (24 hours before another).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `gleave`; [`PacketError::NotNow`] without a player.
pub fn leave(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let _: FamilyLeave = game_api::decode(line)?;
    let character = character(ctx, player)?;
    let view = ctx.view::<Reads>();
    let limits = summary::limits(view, family(ctx, player));
    let wall = wall(ctx);
    ask(
        ctx,
        FamiliesRequest::Leave {
            character,
            limits,
            wall,
        },
    );
    Ok(())
}

/// `glist <unused> <0|2>`: the members' lines (`gmbr`, `gexp`, `gmsg`) or the information line (`ginfo`).
///
/// Source: reference servers, the `glist` handler (0 the members, 2 the information).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `glist`; [`PacketError::NotNow`] for another kind.
pub fn window(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: FamilyListRequest = game_api::decode(line)?;
    let window = match packet.kind {
        0 => FamilyWindow::Members,
        2 => FamilyWindow::Info,
        _ => return Err(PacketError::NotNow),
    };
    open(ctx, player, window)
}

/// Asks the realm for a window's lines.
pub(crate) fn open(ctx: &mut Ctx<'_>, player: PlayerKey, window: FamilyWindow) -> Result<(), PacketError> {
    let character = character(ctx, player)?;
    let wall = wall(ctx);
    ask(
        ctx,
        FamiliesRequest::Window {
            character,
            window,
            wall,
        },
    );
    Ok(())
}

/// `fauth <rank> <action> <value>`: the head or a deputy changes a right of the keepers (rank 2: 0 invite, 1 notice, 2
/// shout, 3 warehouse history, 4 warehouse) or of the members (rank 3: 0 warehouse history, 1 warehouse); a flag is
/// 0 or 1, a warehouse right 0 none, 1 put, 2 put and withdraw.
///
/// Source: reference servers, the settings change (the action's meaning by rank; research 2 §1.5).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not an `fauth`; [`PacketError::NotNow`] without a player.
pub fn rights(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: FamilyRightsRequest = game_api::decode(line)?;
    let character = character(ctx, player)?;
    let view = ctx.view::<Reads>();
    let limits = summary::limits(view, family(ctx, player));
    let wall = wall(ctx);
    ask(
        ctx,
        FamiliesRequest::Rights {
            character,
            rank: packet.rank,
            action: packet.action,
            value: packet.value,
            limits,
            wall,
        },
    );
    Ok(())
}

/// `fmg <authority> <member> [1]`: a member's rank from the family window. Handing the family over (authority 0) asks
/// the head first (`qna #fmg^0^<member>^1`); `1` is its answer.
///
/// Source: reference servers, the `fmg` handler (the head's question first; a head hands over to a deputy only).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not an `fmg`; [`PacketError::NotNow`] for an unknown rank.
pub fn manage(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: FamilyManage = game_api::decode(line)?;
    let authority = Authority::from_code(packet.authority).ok_or(PacketError::NotNow)?;
    let character = character(ctx, player)?;
    let view = ctx.view::<Reads>();
    let limits = summary::limits(view, family(ctx, player));
    let wall = wall(ctx);
    ask(
        ctx,
        FamiliesRequest::Rank {
            character,
            target: packet.target,
            authority,
            confirmed: packet.confirmed == Some(1),
            limits,
            wall,
        },
    );
    Ok(())
}

/// The head's question before it hands the family over to `target`.
pub(crate) fn confirm_head(ctx: &mut Ctx<'_>, player: PlayerKey, target: CharacterId, name: &str) {
    let id = i64::try_from(target.get()).unwrap_or(i64::MAX);
    let arguments = [i64::from(Authority::Head.code()), id, 1];
    ctx.send(
        player,
        &Question {
            answer: DialogAnswer {
                header: "fmg",
                arguments: Cow::Borrowed(&arguments),
            },
            message: ChatText::new(&messages::ask_head(name)),
        },
    );
}

/// `fhis_cts`: the family history (`ghis`, newest first).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not an `fhis_cts`; [`PacketError::NotNow`] without a player.
pub fn history(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let _: packets::families::requests::FamilyHistoryRequest = game_api::decode(line)?;
    open(ctx, player, FamilyWindow::History)
}

/// `today_cts`: the quote of the day's input (`today_stc`) for a member of at least `[texts] today_min_level` (30)
/// who has not written one this UTC day.
///
/// Source: reference servers, the `today_cts` handler (level 30, once per UTC day).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `today_cts`; [`PacketError::NotNow`] without a player.
pub fn today_request(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let _: TodayRequest = game_api::decode(line)?;
    let character = character(ctx, player)?;
    if !level_for_today(ctx, player) {
        info(ctx, player, messages::TODAY_LEVEL);
        return Ok(());
    }
    let day = utc_day(ctx);
    ask(ctx, FamiliesRequest::TodayAsk { character, day });
    Ok(())
}

/// Whether `player` reaches `[texts] today_min_level`.
fn level_for_today(ctx: &Ctx<'_>, player: PlayerKey) -> bool {
    let min = ctx.view::<Reads>().family_rules().texts().today_min_level;
    ctx.player(player).is_some_and(|p| p.levels.level >= min)
}

/// `frank_cts <kind>`: the family ranking. Ignored (every reference ignores it; open question of the spec).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `frank_cts`.
pub fn ranking(_ctx: &mut Ctx<'_>, _player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let _: FamilyRankingRequest = game_api::decode(line)?;
    Ok(())
}

/// `guri 750 … <3|4>`: the family faction egg. A seam until the factions (Act 4): the player is told, nothing changes.
///
/// # Errors
/// None: the line is answered.
pub fn faction_egg(ctx: &mut Ctx<'_>, player: PlayerKey, _line: &str) -> Result<(), PacketError> {
    info(ctx, player, messages::NO_FACTION_CHANGE);
    Ok(())
}

/// `:<text>`: a line to every member online, on every channel (`spk 1 <id> 1 <name> <text>` on the sender's channel,
/// `say 1 -1 6 <channel>[name]:text` on the others). Cut to `[chat] family_max_chars` (60); nothing outside a family
/// or for an empty line; a muted player is told and nothing is sent (D160).
///
/// Source: reference servers, the family chat (the client's `:` header; the two forms by channel; research 2 §1.4).
///
/// # Errors
/// [`PacketError::NotNow`] when the line does not start with `:`.
pub fn chat(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let body = game_api::glued_body(line, b':').ok_or(PacketError::NotNow)?;
    if family(ctx, player).is_none() {
        return Ok(());
    }
    let max = ctx.view::<Reads>().social_rules().chat().family_max_chars;
    let Some(text) = cut(body, max) else {
        return Ok(());
    };
    if ctx.is_muted(player) {
        middle(ctx, player, messages::MUTED);
        return Ok(());
    }
    let character = character(ctx, player)?;
    ask(
        ctx,
        FamiliesRequest::Chat {
            character,
            text: text.into(),
        },
    );
    Ok(())
}

/// `%<command> [arguments]`: the family commands the window's buttons and the chat send, matched without case:
/// `Familyinvite <name>`, `Familyleave`, `Familydismiss <name>`, `Familydisband`, `Familydeputy <old> <new>` (the two
/// swap ranks) or `Familydeputy <name>`, `Familyhead <name>`, `Familykeeper [Dismiss|Appointment] <name>`,
/// `Familyshout <text>`, `Notice [text]`, `Today <text>`, `Gender <0|1>`, `Title <name> <title>`, `Familymembers`.
/// Anything else does nothing.
///
/// Source: reference servers, the family commands module (the names, matched without case, and what each does;
/// research 2 §1.3); the client's texts (Mimi Mentor's command page).
///
/// # Errors
/// [`PacketError::NotNow`] when the line does not start with `%`, or without a player.
pub fn command(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let body = game_api::glued_body(line, b'%').ok_or(PacketError::NotNow)?;
    let body = body.trim_start_matches([' ', '^']);
    let (name, rest) = body
        .split_once([' ', '^'])
        .map_or((body, ""), |(name, rest)| (name, rest.trim_matches([' ', '^'])));
    let words: Vec<&str> = rest.split([' ', '^']).filter(|w| !w.is_empty()).collect();
    let character = character(ctx, player)?;
    let view = ctx.view::<Reads>();
    let limits = summary::limits(view, family(ctx, player));
    let texts = view.family_rules().texts();
    let wall = wall(ctx);
    let first = words.first().map(|w| Box::<str>::from(*w));
    let request = match name.to_ascii_lowercase().as_str() {
        "familyinvite" => first.map(|name| FamiliesRequest::Invite {
            character,
            name,
            limits,
            wall,
        }),
        "familyleave" => {
            if family(ctx, player).is_none() {
                info(ctx, player, messages::refusal(&FamilyRefusal::NoFamily));
            } else {
                ctx.send(
                    player,
                    &Question {
                        answer: DialogAnswer {
                            header: "gleave",
                            arguments: Cow::Borrowed(&[]),
                        },
                        message: ChatText::new(messages::ASK_LEAVE),
                    },
                );
            }
            None
        }
        "familydismiss" => first.map(|name| FamiliesRequest::Dismiss {
            character,
            name,
            limits,
            wall,
        }),
        "familydisband" => {
            ask_disband(ctx, player);
            None
        }
        "familydeputy" => match words.as_slice() {
            [old, new] => Some(FamiliesRequest::Swap {
                character,
                old: (*old).into(),
                new: (*new).into(),
                limits,
                wall,
            }),
            [name] => Some(FamiliesRequest::RankByName {
                character,
                name: (*name).into(),
                authority: Authority::Deputy,
                limits,
                wall,
            }),
            _ => None,
        },
        "familyhead" => first.map(|name| FamiliesRequest::RankByName {
            character,
            name,
            authority: Authority::Head,
            limits,
            wall,
        }),
        "familykeeper" => {
            let (authority, name) = match words.as_slice() {
                [mode, name] if mode.eq_ignore_ascii_case("dismiss") => (Authority::Member, Some(*name)),
                [mode, name] if mode.eq_ignore_ascii_case("appointment") => (Authority::Keeper, Some(*name)),
                [name] => (Authority::Keeper, Some(*name)),
                _ => (Authority::Keeper, None),
            };
            name.map(|name| FamiliesRequest::RankByName {
                character,
                name: name.into(),
                authority,
                limits,
                wall,
            })
        }
        "familyshout" => match cut(rest, texts.shout_max_chars) {
            Some(_) if ctx.is_muted(player) => {
                middle(ctx, player, messages::MUTED);
                None
            }
            Some(text) => Some(FamiliesRequest::Shout {
                character,
                text: text.into(),
            }),
            None => None,
        },
        "notice" => Some(FamiliesRequest::Notice {
            character,
            text: cut(rest, texts.notice_max_chars).unwrap_or_default().into(),
        }),
        "today" => {
            if level_for_today(ctx, player) {
                cut(rest, texts.today_max_chars).map(|text| FamiliesRequest::Today {
                    character,
                    text: text.into(),
                    day: utc_day(ctx),
                    limits,
                    wall,
                })
            } else {
                info(ctx, player, messages::TODAY_LEVEL);
                None
            }
        }
        "gender" => match words.as_slice() {
            [gender] => gender
                .parse()
                .ok()
                .map(|gender| FamiliesRequest::Gender { character, gender }),
            _ => None,
        },
        "title" => match words.as_slice() {
            [name, title] => title.parse().ok().map(|title| FamiliesRequest::Title {
                character,
                name: (*name).into(),
                title,
            }),
            _ => None,
        },
        "familymembers" => Some(FamiliesRequest::Window {
            character,
            window: FamilyWindow::MemberList,
            wall,
        }),
        _ => None,
    };
    if let Some(request) = request {
        ask(ctx, request);
    }
    Ok(())
}

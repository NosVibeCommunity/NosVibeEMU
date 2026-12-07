//! The realm's family answers for this shard's players: each drawn as the window and the chat show it
//! (`docs/spec/families/families.md` §8), and the durable operations reserved ([`crate::reserved`]).

use crate::Reads;
use crate::members::{confirm_head, invited};
use crate::messages::{self, info, middle, say};
use crate::stash::{entry, send_all};
use crate::summary::{self, family};
use content::View;
use game_api::realm::families::{
    Authority, FamiliesAnswer, FamilyCard, FamilyInfo, FamilyLog, Member, StashLog, log_kind,
};
use game_api::realm::{RealmAnswer, RealmOp};
use game_api::{Audience, Ctx, PlayerKey};
use ids::CharacterId;
use packets::chat::{ChatColor, ChatText, Rest, Speech, SpeechSpeaker};
use packets::entity::EntityRef;
use packets::families::stash::{StashHistory, StashLogEntry, StashSlotChanged};
use packets::families::window::{
    ConnectionState, ExperienceEntry, FamilyClear, FamilyConnection, FamilyExperience, FamilyHistory,
    FamilyHistoryChanged, FamilyHistoryMore, FamilyIndex, FamilyInfoLine, FamilyMembers, FamilyMessages,
    FamilyMissions, FamilyTag, FamilyUpgrades, HISTORY_CHUNK, JoinStamp, MemberEntry, MessageEntry, TodayOpen,
    UpgradeEntry,
};
use packets::families::{FAMILY_SPEAK, List, Word};
use packets::groups::GroupSpeak;

/// Microseconds in an hour.
const HOUR_MICROS: i64 = 3_600_000_000;

/// The shard's player of `character`, if it is here.
fn here(ctx: &Ctx<'_>, character: CharacterId) -> Option<PlayerKey> {
    ctx.world().player_by_character(character)
}

/// The realm's families answers and reserved operations for this shard's players.
///
/// Source: reference servers, the family packet generators and message consumers (research 2 §1.4); D163, D164.
pub fn answered(ctx: &mut Ctx<'_>, answer: &RealmAnswer) {
    match answer {
        RealmAnswer::Families(answer) => families(ctx, answer),
        RealmAnswer::Reserved {
            character,
            op_id,
            op: RealmOp::Family(op),
        } => crate::reserved::apply(ctx, *character, *op_id, op),
        RealmAnswer::Refused { character, .. } => {
            if let Some(player) = here(ctx, *character) {
                info(
                    ctx,
                    player,
                    messages::refusal(&game_api::realm::families::FamilyRefusal::Busy),
                );
            }
        }
        _ => {}
    }
}

#[expect(clippy::too_many_lines, reason = "one arm per answer, each short")]
fn families(ctx: &mut Ctx<'_>, answer: &FamiliesAnswer) {
    match answer {
        FamiliesAnswer::Refused { to, why } => {
            if let Some(player) = here(ctx, *to) {
                info(ctx, player, messages::refusal(why));
            }
        }
        FamiliesAnswer::State {
            character,
            card,
            left,
            cleared,
            notice,
        } => state(ctx, *character, card.as_ref(), *left, *cleared, notice.as_deref()),
        FamiliesAnswer::Info { to, info: line } => {
            for &(character, authority) in to {
                if let Some(player) = here(ctx, character) {
                    send_info(ctx, player, line, authority);
                }
            }
        }
        FamiliesAnswer::Members { to, members, wall } => {
            for &character in to {
                if let Some(player) = here(ctx, character) {
                    send_members(ctx, player, members, *wall);
                }
            }
        }
        FamiliesAnswer::MemberList { to, members } => {
            if let Some(player) = here(ctx, *to) {
                for (name, authority, online) in members {
                    say(
                        ctx,
                        player,
                        ChatColor::YELLOW,
                        &messages::member_line(name, *authority, *online),
                    );
                }
            }
        }
        FamiliesAnswer::Online {
            to,
            character,
            name,
            authority,
            online,
        } => {
            let line = messages::connection(name, *authority, *online);
            for &member in to {
                let Some(player) = here(ctx, member) else {
                    continue;
                };
                ctx.send(
                    player,
                    &FamilyConnection {
                        state: ConnectionState {
                            character: *character,
                            online: *online,
                        },
                    },
                );
                if *online {
                    say(ctx, player, ChatColor::YELLOW, &line);
                }
            }
        }
        FamiliesAnswer::History { to, logs, wall } => {
            if let Some(player) = here(ctx, *to) {
                send_history(ctx, player, logs, *wall);
            }
        }
        FamiliesAnswer::HistoryChanged { to } => {
            for &member in to {
                if let Some(player) = here(ctx, member) {
                    ctx.send(player, &FamilyHistoryChanged);
                }
            }
        }
        FamiliesAnswer::Invited {
            to,
            inviter,
            inviter_name,
            family,
        } => {
            if let Some(player) = here(ctx, *to) {
                invited(ctx, player, *inviter, inviter_name, family);
            }
        }
        FamiliesAnswer::Notice { to, notice } => {
            let text = messages::notice(notice);
            for &member in to {
                if let Some(player) = here(ctx, member) {
                    info(ctx, player, &text);
                }
            }
        }
        FamiliesAnswer::Shout { to, name, text } => {
            let line = messages::shout(name, text);
            for &member in to {
                if let Some(player) = here(ctx, member) {
                    middle(ctx, player, &line);
                }
            }
        }
        FamiliesAnswer::Chat {
            to,
            from,
            name,
            channel,
            text,
        } => chat(ctx, to, *from, name, *channel, text),
        FamiliesAnswer::TodayOpen { to } => {
            if let Some(player) = here(ctx, *to) {
                ctx.send(player, &TodayOpen);
            }
        }
        FamiliesAnswer::ConfirmHead { to, target, name } => {
            if let Some(player) = here(ctx, *to) {
                confirm_head(ctx, player, *target, name);
            }
        }
        FamiliesAnswer::Stash { to, capacity, items } => {
            if let Some(player) = here(ctx, *to) {
                send_all(ctx, player, *capacity, items);
            }
        }
        FamiliesAnswer::StashHistory { to, logs, wall } => {
            if let Some(player) = here(ctx, *to) {
                send_stash_history(ctx, player, logs, *wall);
            }
        }
        FamiliesAnswer::StashChanged { to, slots } => {
            if let Some(player) = here(ctx, *to) {
                let view = ctx.view::<Reads>();
                for slot in slots {
                    ctx.send(
                        player,
                        &StashSlotChanged {
                            entry: entry(view, slot),
                        },
                    );
                }
            }
        }
    }
}

/// Family chat for this shard's members of `to`: on the sender's channel `spk 1 <id> 1 <name> <text>` and
/// `say 1 -1 6 [<name>]:<text>`, on another `say 1 -1 6 <Channel: N>[<name>]:<text>`; each packet written once for all
/// its receivers (plan §11).
///
/// Source: reference servers, the family chat (the speech and the blue line on the sender's channel, the blue line
/// with the channel on the others); plan §Chat.
fn chat(ctx: &mut Ctx<'_>, to: &[CharacterId], from: CharacterId, name: &str, channel: ids::ChannelId, text: &str) {
    let mut here_players = Vec::with_capacity(to.len());
    let mut across = Vec::new();
    for &member in to {
        let Some(player) = here(ctx, member) else {
            continue;
        };
        if ctx.player(player).is_some_and(|p| p.channel() == channel) {
            here_players.push(player);
        } else {
            across.push(player);
        }
    }
    if !here_players.is_empty() {
        ctx.send_each(
            &here_players,
            &GroupSpeak {
                speaker: EntityRef::player(from),
                kind: FAMILY_SPEAK,
                name,
                message: ChatText::new(text),
            },
        );
        let line = messages::chat_here(name, text);
        ctx.send_each(
            &here_players,
            &Speech {
                speaker: SpeechSpeaker::Nobody,
                color: ChatColor::BLUE,
                message: ChatText::new(&line),
            },
        );
    }
    if !across.is_empty() {
        let line = messages::chat_across(channel.get(), name, text);
        ctx.send_each(
            &across,
            &Speech {
                speaker: SpeechSpeaker::Nobody,
                color: ChatColor::BLUE,
                message: ChatText::new(&line),
            },
        );
    }
}

/// A character's family now: its summary cached (its bonuses with it: `Event::FamilyChanged`), the map's tag
/// (`gidx`) when it changed, the window cleared (`fclear`) when it left, its rejoin cooldown's start kept with it, the
/// notice shown at entry, and the upgrades (`fmp`) and missions (`fmi`, none until the activities phase).
fn state(
    ctx: &mut Ctx<'_>,
    character: CharacterId,
    card: Option<&FamilyCard>,
    left: Option<i64>,
    cleared: bool,
    notice: Option<&str>,
) {
    let Some(player) = here(ctx, character) else {
        return;
    };
    let view = ctx.view::<Reads>();
    let summary = card.map(|card| summary::of(view, card));
    let before = family(ctx, player).cloned();
    let changed = before != summary;
    summary::set(ctx, player, summary);
    if let Some(at) = left
        && let Some(p) = ctx.player_mut(player)
    {
        let mut social = p.progress().social();
        if social.family_left_at.map(|t| t.0) != Some(at) {
            social.family_left_at = Some(game_api::items::WallTime(at));
            p.progress_mut().set_social(social);
        }
    }
    if cleared {
        ctx.send(player, &FamilyClear);
        if let Some(p) = ctx.player_mut(player)
            && p.window().is_some_and(|w| {
                w.window
                    == game_api::WindowKind::Npc {
                        code: crate::stash::STASH_WINDOW,
                    }
            })
        {
            p.close_window();
        }
    }
    if changed || cleared {
        broadcast_index(ctx, player);
    }
    if let Some(card) = card {
        send_upgrades(ctx, player, view, &card.upgrades);
        ctx.send(player, &FamilyMissions);
    }
    if let Some(notice) = notice {
        info(ctx, player, &messages::notice_at_entry(notice));
    }
}

/// `fmp`: the highest level bought of each upgrade kind, each passive.
fn send_upgrades(ctx: &mut Ctx<'_>, player: PlayerKey, view: View<'_, Reads>, upgrades: &[u32]) {
    let levels = summary::levels(view, upgrades);
    let entries: Vec<UpgradeEntry> = upgrades
        .iter()
        .filter(|&&vnum| {
            view.item_attributes(ids::ItemVnum::new(vnum))
                .and_then(|a| a.family_upgrade)
                .is_some_and(|u| levels.get(&u.kind) == Some(&u.level))
        })
        .map(|&vnum| UpgradeEntry { vnum, state: 0 })
        .collect();
    ctx.send(
        player,
        &FamilyUpgrades {
            entries: (!entries.is_empty()).then_some(List(entries)),
        },
    );
}

/// `gidx` of `player` to its map: its family and rank, or none. An invisible game master's goes to itself only: the
/// map does not see it (R1-12; `docs/spec/world/visibility.md` §4).
///
/// Source: reference servers, the `gidx` generator (`<family>.-1 <name>(<rank>) <level> 0|0|0`, `-1 - 0` without one;
/// to the map).
pub fn broadcast_index(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(instance) = ctx.player(player).and_then(game_api::Player::instance) else {
        return;
    };
    let audience = if ctx.player(player).is_some_and(|p| p.flags.invisible) {
        Audience::Player(player)
    } else {
        Audience::Map(instance)
    };
    let Some(character) = ctx.player(player).map(game_api::Player::character) else {
        return;
    };
    let tag = family(ctx, player).map(|f| {
        let rank = Authority::from_code(f.rank).map_or("Member", Authority::name);
        (f.id.get(), format!("{}({rank})", f.name), f.level)
    });
    let packet = match &tag {
        Some((id, name, level)) => FamilyIndex {
            kind: 1,
            character,
            family: FamilyTag(Some(*id)),
            name,
            level: *level,
            unknown: Some("0|0|0"),
        },
        None => FamilyIndex {
            kind: 1,
            character,
            family: FamilyTag(None),
            name: "-",
            level: 0,
            unknown: None,
        },
    };
    ctx.broadcast(audience, &packet);
}

/// `ginfo`: the family's line with the receiver's rank; the experience within the level over the level's span; the
/// notice with `^` for its spaces.
fn send_info(ctx: &mut Ctx<'_>, player: PlayerKey, line: &FamilyInfo, authority: Authority) {
    let view = ctx.view::<Reads>();
    let rules = view.family_rules();
    let (least, next) = rules.level_span(line.level).unwrap_or((0, None));
    let experience = line.experience.saturating_sub(least);
    let span = next.map_or(least, |next| next.saturating_sub(least));
    let capacity = family(ctx, player).map_or(rules.members().base_capacity, |f| f.capacity);
    let notice: String = line.notice.chars().map(|c| if c == ' ' { '^' } else { c }).collect();
    let r = line.rights;
    ctx.send(
        player,
        &FamilyInfoLine {
            name: &line.name,
            head: &line.head,
            head_gender: line.head_gender,
            level: line.level,
            experience,
            span,
            members: line.members,
            capacity,
            authority: authority.code(),
            keeper_invite: r.keeper_invite,
            keeper_notice: r.keeper_notice,
            keeper_shout: r.keeper_shout,
            keeper_history: r.keeper_history,
            keeper_warehouse: r.keeper_warehouse,
            member_history: r.member_history,
            member_warehouse: r.member_warehouse,
            notice: (!notice.is_empty()).then_some(Rest(&notice)),
        },
    );
}

/// The UTC civil date of `wall` (microseconds since the epoch): year, month, day, hour.
#[must_use]
pub fn civil(wall: i64) -> (i64, u32, u32, u32) {
    let seconds = wall.div_euclid(1_000_000);
    let days = seconds.div_euclid(86_400);
    let hour = u32::try_from(seconds.rem_euclid(86_400) / 3_600).unwrap_or(0);
    // Days to a civil date (the proleptic Gregorian calendar).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let month = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day, hour)
}

/// The join date as `gmbr` writes it: `yyMMddHH`.
#[must_use]
pub fn join_stamp(wall: i64) -> JoinStamp {
    let (year, month, day, hour) = civil(wall);
    let yy = u32::try_from(year.rem_euclid(100)).unwrap_or(0);
    JoinStamp(yy * 1_000_000 + month * 10_000 + day * 100 + hour)
}

/// Whole hours from `at` to `now` (0 when `at` is later).
fn hours(now: i64, at: i64) -> i64 {
    now.saturating_sub(at).max(0) / HOUR_MICROS
}

/// `gmbr 0`, `gexp`, `gmsg`: the members by join time; the hours since each was online (`-1` online); the quotes
/// written.
fn send_members(ctx: &mut Ctx<'_>, player: PlayerKey, members: &[(Member, bool)], now: i64) {
    // An answer the realm made without a time (a notice, a title, a founding stored: it has no clock) is drawn at this
    // step's wall-clock time (R1-18).
    let now = if now == 0 { crate::founding::wall(ctx) } else { now };
    let entries: Vec<MemberEntry<'_>> = members
        .iter()
        .map(|(m, online)| MemberEntry {
            character: m.character,
            joined: join_stamp(m.joined_at),
            name: &m.name,
            level: m.level,
            class: m.class,
            authority: m.authority.code(),
            title: m.title,
            online: *online,
            hero_level: m.hero_level,
            hours_offline: if *online { -1 } else { hours(now, m.last_online_at) },
        })
        .collect();
    ctx.send(
        player,
        &FamilyMembers {
            kind: 0,
            members: (!entries.is_empty()).then_some(List(entries)),
        },
    );
    let experience: Vec<ExperienceEntry> = members
        .iter()
        .map(|(m, _)| ExperienceEntry {
            character: m.character,
            experience: m.experience,
        })
        .collect();
    ctx.send(
        player,
        &FamilyExperience {
            entries: (!experience.is_empty()).then_some(List(experience)),
        },
    );
    let quotes: Vec<MessageEntry> = members
        .iter()
        .filter(|(m, _)| !m.daily_message.is_empty())
        .map(|(m, _)| MessageEntry {
            character: m.character,
            message: Word::of(&m.daily_message),
        })
        .collect();
    ctx.send(
        player,
        &FamilyMessages {
            entries: (!quotes.is_empty()).then_some(List(quotes)),
        },
    );
}

/// One history entry as `ghis` writes it: `<kind>|<fields>|<hours ago>`, the fields by kind.
///
/// Source: reference servers, the family history generator (research 2 §1.6: the fields of each kind).
#[must_use]
pub fn history_entry(log: &FamilyLog, now: i64) -> Word {
    let word = |text: &str| Word::of(text).0;
    let [a, b, c] = &log.args;
    let fields: Vec<String> = match log.kind {
        log_kind::FAMILY_LEVEL_UP => vec![word(a)],
        log_kind::MEMBER_LEAVE => vec![word(&log.actor)],
        log_kind::ITEM_UPGRADED | log_kind::AUTHORITY_CHANGED => vec![word(&log.actor), word(a), word(b)],
        log_kind::RIGHT_CHANGED => vec![word(&log.actor), word(a), word(b), word(c)],
        _ => vec![word(&log.actor), word(a)],
    };
    let mut text = log.kind.to_string();
    for field in fields {
        text.push('|');
        text.push_str(&field);
    }
    text.push('|');
    text.push_str(&hours(now, log.at).to_string());
    Word(text)
}

/// `ghis 0 <entries>` then `ghis <entries>`: at most [`HISTORY_CHUNK`] entries per line, newest first.
fn send_history(ctx: &mut Ctx<'_>, player: PlayerKey, logs: &[FamilyLog], now: i64) {
    let entries: Vec<Word> = logs.iter().map(|log| history_entry(log, now)).collect();
    let mut chunks = entries.chunks(HISTORY_CHUNK);
    ctx.send(
        player,
        &FamilyHistory {
            kind: 0,
            entries: chunks.next().map(|chunk| List(chunk.to_vec())),
        },
    );
    for chunk in chunks {
        ctx.send(
            player,
            &FamilyHistoryMore {
                entries: List(chunk.to_vec()),
            },
        );
    }
}

/// `fslog_stc -1 <entries>`: the warehouse history, newest first.
fn send_stash_history(ctx: &mut Ctx<'_>, player: PlayerKey, logs: &[StashLog], now: i64) {
    let entries: Vec<StashLogEntry> = logs
        .iter()
        .map(|log| StashLogEntry {
            withdraw: log.withdraw,
            name: Word::of(&log.actor),
            vnum: log.vnum,
            amount: log.amount,
            hours: u64::try_from(hours(now, log.at)).unwrap_or(0),
        })
        .collect();
    ctx.send(
        player,
        &StashHistory {
            kind: -1,
            entries: (!entries.is_empty()).then_some(List(entries)),
        },
    );
}

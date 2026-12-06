//! What a kill gives a player's companions (task 6.6, D121; `docs/spec/companions/combat.md` §3,
//! `docs/spec/rewards/experience.md` §6): the owner's experience multiplied by its team's state ([`team_xp`]), each
//! living team member's share of the monster's experience ([`share`]) into its own table, never past its owner's
//! level ([`gain`]); a partner card's agility ([`agility`]). The numbers are `companions.toml`'s, read at use; the
//! companions system shows what changed (`Event::CompanionProgressed`).

use crate::Reads;
use content::{Companions, Decimal, Member, Progression};
use game_api::items::ItemPlace;
use game_api::{CompanionKind, CompanionRef, Ctx, Event, Player, PlayerKey};
use ids::PartnerPart;
use packets::chat::{ChatColor, ChatText, MessageKind, ScreenMessage, Speech};
use packets::entity::EntityRef;

/// `PARTNER_MESSAGE_100_AGILITY` (reference server, English), in the chat in yellow and in the middle of the screen.
pub const FULL_AGILITY: &str = "Your Partner has reached 100% agility.";

/// The state of a player's team member of `kind` for its owner's multiplier.
#[must_use]
pub fn member(player: &Player, kind: CompanionKind) -> Member {
    match player.companions().and_then(|c| c.team(kind)) {
        None => Member::None,
        Some(record) if record.is_alive() => Member::Alive,
        Some(_) => Member::Dead,
    }
}

/// The monster's experience a player's own experience starts from: `⌈xp × the team's multiplier⌉` (1 without a
/// team).
///
/// Source: reference server, the experience generation (`Math.Ceiling(monsterXp × mates)` for the level and hero
/// experience; the multiplier by the pet's and the partner's state: alive, dead or absent).
#[must_use]
pub fn team_xp(rules: &Companions, player: &Player, xp: i32) -> i32 {
    let multiplier = rules.owner_multiplier(member(player, CompanionKind::Pet), member(player, CompanionKind::Partner));
    ceil_times(multiplier, xp)
}

/// `⌈value × factor⌉`.
fn ceil_times(factor: Decimal, value: i32) -> i32 {
    let product = i64::from(value) * factor.ten_thousandths();
    i32::try_from(product.div_euclid(Decimal::ONE) + i64::from(product.rem_euclid(Decimal::ONE) > 0)).unwrap_or(i32::MAX)
}

/// A living team member's share of a monster's experience `xp`: `⌊⌊xp × share × rate⌋ × penalty⌋`, its share by its
/// kind and whether the other kind's member lives, the penalty the owner's (by the owner's level above the monster's).
///
/// Source: reference server, the experience generation's mate part (partner 0.1875, 0.2025 with a living pet; pet
/// 0.055, 0.0675 with a living partner; × the mate experience rate, then × the owner's level penalty, each floored).
#[must_use]
pub fn share(rules: &Companions, partner: bool, other_alive: bool, xp: i32, rate: u16, penalty_percent: u8) -> u64 {
    let base = i64::from(xp.max(0)) * i64::from(rate);
    let shared = u64::try_from(rules.share(partner, other_alive).times(base)).unwrap_or(0);
    shared * u64::from(penalty_percent) / 100
}

/// What [`gain`] did to a companion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gained {
    /// Its level now.
    pub level: u8,
    /// Its experience now.
    pub xp: u64,
    /// Whether it levelled up.
    pub levelled: bool,
}

/// `gained` experience to a companion of `level` and `xp` (`partner` or pet table) whose owner is of `owner_level`: at
/// the highest level nothing (0 experience); above its owner's level nothing; at its owner's level with a full bar
/// nothing; else added, and a full bar levels it up once (the need taken off) unless the next level would pass its
/// owner's, where the bar stays full.
///
/// Source: reference server, the mate's experience event (its checks in this order; one level per gain).
#[must_use]
pub fn gain(rules: &Companions, partner: bool, owner_level: u8, level: u8, xp: u64, gained: u64) -> Gained {
    let max = rules.limits().max_level;
    let unchanged = Gained {
        level,
        xp,
        levelled: false,
    };
    if level >= max {
        return Gained {
            level: max,
            xp: 0,
            levelled: false,
        };
    }
    if level > owner_level {
        return unchanged;
    }
    let Some(need) = rules.level_xp(level, partner) else {
        return unchanged;
    };
    if level == owner_level && xp >= need {
        return Gained {
            xp: need,
            ..unchanged
        };
    }
    let xp = xp.saturating_add(gained);
    if xp < need {
        return Gained { xp, ..unchanged };
    }
    if level >= owner_level {
        return Gained {
            xp: need,
            ..unchanged
        };
    }
    let level = level + 1;
    Gained {
        level,
        xp: if level >= max { 0 } else { xp - need },
        levelled: true,
    }
}

/// Gives `player`'s living team members their share of a monster of `monster_level` worth `xp` (none when it stands
/// on no map): each gain ([`gain`]), a level up raising its loyalty by the level-up loyalty (to the most), then
/// [`Event::CompanionProgressed`] for each (the companions system shows it).
///
/// Source: reference server, the experience generation's mate part and the mate level-up event (loyalty + 100 to the
/// most, level + 1).
pub fn give(ctx: &mut Ctx<'_>, progression: &Progression, player: PlayerKey, monster_level: u8, xp: i32) {
    let view = ctx.view::<Reads>();
    let rules = view.companions();
    let limits = *rules.limits();
    let Some(p) = ctx.player(player) else {
        return;
    };
    let owner_level = p.levels.level;
    let table = progression.experience();
    let above = i32::from(owner_level.min(table.max_level)) - i32::from(monster_level);
    let penalty = progression.penalty_percent(above);
    let rate = progression.rates().xp;
    let alive = |kind| member(p, kind) == Member::Alive;
    let mut gains = [None::<(CompanionRef, u64)>; 2];
    for (slot, kind) in gains.iter_mut().zip([CompanionKind::Partner, CompanionKind::Pet]) {
        if !alive(kind) {
            continue;
        }
        let partner = kind == CompanionKind::Partner;
        let other = if partner {
            CompanionKind::Pet
        } else {
            CompanionKind::Partner
        };
        let Some(at) = p.companions().and_then(|c| c.team(kind)).map(game_api::Companion::at) else {
            continue;
        };
        *slot = Some((at, share(rules, partner, alive(other), xp, rate, penalty)));
    }
    for (at, gained) in gains.into_iter().flatten() {
        let Some(record) = ctx.player_mut(player).and_then(|p| p.companions_mut().get_mut(at)) else {
            continue;
        };
        let after = gain(rules, record.is_partner(), owner_level, record.level, record.xp, gained);
        record.level = after.level;
        record.xp = after.xp;
        if after.levelled {
            record.loyalty = record
                .loyalty
                .saturating_add(limits.level_up_loyalty)
                .min(limits.max_loyalty)
                .max(record.loyalty);
        }
        ctx.emit(Event::CompanionProgressed {
            player,
            companion: at,
            levels: u8::from(after.levelled),
        });
    }
}

/// A kill of a monster of `monster_level` by `player` (or its companion): its partner in the team, wearing its card
/// below the most agility, gains agility by the owner's level against the monster's (`[partner_cards] agility`,
/// capped at `max_agility`); at the most the owner is told in the chat and the middle of the screen. Then
/// [`Event::CompanionProgressed`] (its window).
///
/// Source: reference server, the partner kill bonus (+2 below the monster's level + 15, +1 below + 30, at most 100;
/// the "100 % agility" message in yellow and in the middle).
pub fn agility(ctx: &mut Ctx<'_>, player: PlayerKey, monster_level: u8) {
    let rules = ctx.view::<Reads>().companions();
    let cards = rules.partner_cards();
    let most = cards.max_agility;
    let Some(p) = ctx.player(player) else {
        return;
    };
    let gain = rules.agility_gain(p.levels.level, monster_level);
    let Some(at) = p
        .companions()
        .and_then(|c| c.team(CompanionKind::Partner))
        .map(game_api::Companion::at)
    else {
        return;
    };
    if gain == 0 {
        return;
    }
    let place = ItemPlace::Partner {
        mate: at.slot,
        part: PartnerPart::Specialist,
    };
    let Some(card) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(place)) else {
        return;
    };
    let mut progress = card.partner();
    if progress.agility >= most {
        return;
    }
    progress.agility = progress.agility.saturating_add(gain).min(most);
    let full = progress.agility >= most;
    card.lines.get_or_insert_with(Box::default).partner = Some(progress);
    let id = card.id;
    ctx.emit(Event::ItemChanged { player, instance: id });
    ctx.emit(Event::CompanionProgressed {
        player,
        companion: at,
        levels: 0,
    });
    if full && let Some(character) = ctx.player(player).map(Player::character) {
        ctx.send(
            player,
            &Speech {
                speaker: EntityRef::player(character),
                color: ChatColor::YELLOW,
                message: ChatText::new(FULL_AGILITY),
            },
        );
        ctx.send(
            player,
            &ScreenMessage {
                kind: MessageKind::Middle,
                message: ChatText::new(FULL_AGILITY),
            },
        );
    }
}

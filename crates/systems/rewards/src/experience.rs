//! Experience and levels (`docs/spec/rewards/experience.md`): what a kill gives ([`kill_experience`]), how it adds
//! up to levels ([`add`]), and what the player is shown ([`give`], [`send_levels`]).

use crate::Reads;
pub use crate::shared::ExperienceSplit;
use content::{Progression, Specialists, View, XpTable};
use game_api::items::{ItemPlace, SpecialistProgress};
use game_api::{Audience, Ctx, Earned, Entity, Event, Levels, Player, PlayerKey};
use ids::{Class, EquipSlot, ItemInstanceId};
use packets::chat::{ChatColor, ChatText, MessageKind, ScreenMessage, Speech};
use packets::entity::EntityRef;
use packets::monsters::EntityEffect;
use packets::rewards::LevelUp;
use packets::world::Levels as LevelsPacket;

/// Above this level, `lev` gives the experience in thousands.
///
/// Source: reference server, the `lev` generator (`Level > 92`).
pub const THOUSANDS_ABOVE_LEVEL: u8 = 92;

/// The effect of a level up (yellow) and the one sent with it.
///
/// Source: reference server, effect types `NormalLevelUp` (6) and `NormalLevelUpSubEffect` (198).
pub const LEVEL_UP_EFFECTS: [u32; 2] = [6, 198];

/// The effect of a job level up (white).
///
/// Source: reference server, effect type `JobLevelUp` (8).
pub const JOB_LEVEL_UP_EFFECT: u32 = 8;

/// The effect of the refill every tenth of the bar.
///
/// Source: reference server, effect type `ShinyStars` (5).
pub const REFILL_EFFECT: u32 = 5;

/// `INFORMATION_SHOUTMESSAGE_LEVELUP` (reference server, English).
pub const LEVEL_UP: &str = "Your level has been increased!";

/// `INFORMATION_SHOUTMESSAGE_JOB_LEVELUP` (reference server, English).
pub const JOB_LEVEL_UP: &str = "Your job level has been increased!";

/// `INFORMATION_HERO_LEVELUP` (reference server, English, its spelling kept).
pub const HERO_LEVEL_UP: &str = "You hero level has been increased!";

/// `SPECIALIST_SHOUTMESSAGE_LEVELUP` (reference server, English): the card a player is transformed with levelled up.
pub const CARD_LEVEL_UP: &str = "Specialist level increased!";

/// `INTERACTION_CHATMESSAGE_XP_NOT_FIRST_HIT` (reference server, English), to a killer that is not the owner.
pub const NOT_FIRST_HIT: &str = "You didn't deal the first blow, so you receive only a part of the experience.";

/// The experience of each kind a kill gives one character.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Experience {
    /// Experience.
    pub level: u64,
    /// Job experience.
    pub job: u64,
    /// Hero experience.
    pub hero: u64,
    /// The experience of the card the character is transformed with (D112).
    pub card: u64,
}

/// A monster's experience and job experience before rates and penalties: its definition's `xp` and `job_xp` (the
/// client's monster file) are added to a base of its level, `60 × level` below level 20 and `70 × level` from it, and
/// `120` up to level 60 and `105` above it; each at least 0.
///
/// Source: reference server, a monster's experience (`Level < 20 ? 60 × Level : 70 × Level` plus its additional
/// experience, `Level > 60 ? 105 : 120` plus its additional job experience, each at least 0); the full content's
/// monsters hold offsets (negative ones too: monster 154, level 55, -3000).
#[must_use]
pub fn monster_experience(level: u8, xp: i32, job_xp: i32) -> (i32, i32) {
    let level = i32::from(level);
    let base = if level < 20 { 60 * level } else { 70 * level };
    let job_base: i32 = if level > 60 { 105 } else { 120 };
    (base.saturating_add(xp).max(0), job_base.saturating_add(job_xp).max(0))
}

/// What a kill gives a character of `level` and `hero_level`, transformed with a card of `card_level` or not, for a
/// monster of `monster_level` worth `xp` and `job_xp` ([`monster_experience`]); divided when the character is not the
/// monster's owner (`not_owner`).
///
/// Each kind: the monster's value × its rate, × the penalty percent of the level difference (floored), × the
/// low-level multiplier; then divided (integer division) for a non-owner. Job experience has no penalty from
/// `job_free_from_monster_level` on; hero experience is given only to a hero (hero level above 0). The character's
/// level counts up to the highest level of the table.
///
/// Transformed (D112), the card gets the job experience × the job rate × the job penalty × the card's low-level
/// multiplier (`specialists.toml` `[experience] low_level`), and the character keeps `character_job_percent` of its own
/// job experience from card level `character_job_from_level` on, none below.
///
/// Source: reference server, the experience generation (its order of floors and multipliers, the penalty by level
/// difference, the low-level multipliers, the division by 3 for a non-owner; transformed: the card's job experience
/// with its own low-level multiplier, the character's job rate halved from card level 20 and 0 below); the values are
/// `progression.toml`'s and `specialists.toml`'s.
#[must_use]
#[expect(clippy::too_many_arguments, reason = "the kill's numbers, each its own")]
pub fn kill_experience(
    progression: &Progression,
    specialists: &Specialists,
    level: u8,
    hero_level: u8,
    card_level: Option<u8>,
    monster_level: u8,
    xp: i32,
    job_xp: i32,
    not_owner: bool,
) -> Experience {
    kill_experience_split(
        progression,
        specialists,
        level,
        hero_level,
        card_level,
        monster_level,
        xp,
        job_xp,
        not_owner,
        false,
        None,
    )
}

/// [`kill_experience`] for a member of a group sharing the kill (`split`, D161; `experience.md` §6): each kind's
/// value × rate × penalty is also × the member's share (level experience, hero experience: the level share; job
/// experience and the card's: the job share) in one product, floored once, before the low-level multiplier; a
/// member of a group (`grouped`) whose kill's owner is outside it (`not_owner`) is divided by
/// `[groups] outside_owner_divisor`, even when the group size has no share row (`split` is `None`).
/// Without `grouped` and `split` it is [`kill_experience`].
///
/// Source: reference server, the experience generation's group penalty (the one reference that keeps it: research
/// 1 §2.6): `⌊⌊xp × rate⌋ × levelPenalty × (memberLevel × N / ΣLevels) × monsterPenalty⌋ × lowLevel`, the job
/// experience with the job penalty, all ÷ 3 when the monster's owner is outside the group.
#[must_use]
#[expect(clippy::too_many_arguments, reason = "the kill's numbers, each its own")]
pub fn kill_experience_split(
    progression: &Progression,
    specialists: &Specialists,
    level: u8,
    hero_level: u8,
    card_level: Option<u8>,
    monster_level: u8,
    xp: i32,
    job_xp: i32,
    not_owner: bool,
    grouped: bool,
    split: Option<ExperienceSplit>,
) -> Experience {
    let table = progression.experience();
    let rates = progression.rates();
    let above = i32::from(level.min(table.max_level)) - i32::from(monster_level);
    let penalty = u64::from(progression.penalty_percent(above));
    let job_penalty = if monster_level >= table.penalty.job_free_from_monster_level {
        100
    } else {
        penalty
    };
    let xp = u64::try_from(xp).unwrap_or(0);
    let job_xp = u64::try_from(job_xp).unwrap_or(0);
    let low = u64::from(progression.low_level_times(level));
    let low_job = u64::from(progression.low_job_times(level));
    let scaled = |value: u64, rate: u16, percent: u64, times: u64, job: bool| {
        let product = value * u64::from(rate) * percent;
        split.map_or(product / 100, |split| split.apply(product, job) / 100) * times
    };
    let job = scaled(job_xp, rates.job_xp, job_penalty, low_job, true);
    let mut gained = Experience {
        level: scaled(xp, rates.xp, penalty, low, false),
        job: card_level.map_or(job, |card| {
            job * u64::from(specialists.character_job_percent(card)) / 100
        }),
        hero: if hero_level > 0 {
            scaled(xp, rates.hero_xp, penalty, low, false)
        } else {
            0
        },
        card: card_level.map_or(0, |card| {
            scaled(
                job_xp,
                rates.job_xp,
                job_penalty,
                u64::from(specialists.low_level_times(card)),
                true,
            )
        }),
    };
    if not_owner {
        let divisor = if grouped || split.is_some() {
            u64::from(progression.groups().outside_owner_divisor.max(1))
        } else {
            u64::from(table.penalty.not_owner_divisor.max(1))
        };
        gained.level /= divisor;
        gained.job /= divisor;
        gained.hero /= divisor;
        gained.card /= divisor;
    }
    gained
}

/// What [`add`] changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gains {
    /// Levels gained.
    pub levels: u8,
    /// Job levels gained.
    pub jobs: u8,
    /// Hero levels gained.
    pub heroes: u8,
    /// Whether the experience passed a tenth of the bar of a low level (HP and MP refill).
    pub refilled: bool,
}

impl Gains {
    /// Whether any level changed.
    #[must_use]
    pub const fn any_level(&self) -> bool {
        self.levels > 0 || self.jobs > 0 || self.heroes > 0
    }
}

/// Adds `gained` to a character's experience: each kind towards its next level, a level up each time it reaches what
/// the level needs (the rest carried over), none past the highest level (the experience is then 0). An adventurer's
/// job levels follow its own table. Up to `refill_tenths_up_to_level`, passing a tenth of the level's bar refills.
///
/// Source: reference server, the final experience and the level-up handler (the need taken off, the level raised,
/// 0 at the highest; the refill every tenth up to level 20). Ours: several levels at once when the experience covers
/// them (the reference server raises one per gain and keeps the rest for the next).
pub fn add(
    progression: &Progression,
    adventurer: bool,
    levels: &mut Levels,
    earned: &mut Earned,
    gained: Experience,
) -> Gains {
    let table = progression.experience();
    let mut gains = Gains::default();
    if gained.level > 0 && levels.level < table.max_level {
        if levels.level <= table.refill_tenths_up_to_level
            && let Some(tenth) = progression.level_xp(levels.level).map(|need| need / 10)
            && tenth > 0
        {
            gains.refilled = earned.level_xp / tenth < earned.level_xp.saturating_add(gained.level) / tenth;
        }
        earned.level_xp = earned.level_xp.saturating_add(gained.level);
        gains.levels = climb(&mut levels.level, &mut earned.level_xp, table.max_level, |level| {
            progression.level_xp(level)
        });
    }
    let max_job = if adventurer {
        table.max_adventurer_job_level
    } else {
        table.max_job_level
    };
    if gained.job > 0 && levels.job < max_job {
        earned.job_xp = earned.job_xp.saturating_add(gained.job);
        gains.jobs = climb(&mut levels.job, &mut earned.job_xp, max_job, |job| {
            progression.job_xp(job, adventurer)
        });
    }
    if gained.hero > 0 && levels.hero > 0 && levels.hero < table.max_hero_level {
        earned.hero_xp = earned.hero_xp.saturating_add(gained.hero);
        gains.heroes = climb(&mut levels.hero, &mut earned.hero_xp, table.max_hero_level, |hero| {
            progression.hero_xp(hero)
        });
    }
    gains
}

/// Raises `level` while `xp` covers what it needs; 0 experience at `max`. The levels gained.
fn climb(level: &mut u8, xp: &mut u64, max: u8, need: impl Fn(u8) -> Option<u64>) -> u8 {
    let mut gained = 0u8;
    while *level < max
        && let Some(need) = need(*level)
        && *xp >= need
    {
        *xp -= need;
        *level += 1;
        gained = gained.saturating_add(1);
    }
    if *level >= max {
        *xp = 0;
    }
    gained
}

/// Gives a player experience: added to its own ([`add`]) and to the card it is transformed with ([`give_card`]),
/// then what changed shown and told (a card level up: [`announce_card`]; then [`announce`]). Nothing for a dead player
/// or one not in the world.
pub fn give(ctx: &mut Ctx<'_>, player: PlayerKey, gained: Experience) {
    let view = ctx.view::<Reads>();
    let progression = view.progression();
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    if p.fight.is_dead() {
        return;
    }
    let adventurer = p.appearance.class == Class::Adventurer;
    let mut levels = p.levels;
    let mut earned = p.progress().earned;
    let gains = add(progression, adventurer, &mut levels, &mut earned, gained);
    p.levels = levels;
    p.progress_mut().earned = earned;
    let card_up = give_card(view, p, gained.card).filter(|&(_, levels)| levels > 0);
    if let Some((instance, _)) = card_up {
        announce_card(ctx, player, instance);
        // `lev` follows from the card's `ItemChanged` ([`on_card_changed`]), after its skills.
        announce_gains(ctx, player, gains);
    } else {
        // `lev` follows (it shows the card's experience while transformed).
        announce(ctx, player, gains);
    }
}

/// On [`Event::ItemChanged`] of the card a player is transformed with (a level up, `sp.set`, points spent): `lev`,
/// whose job fields show the card.
///
/// Source: reference server, the specialist level-up handler (`lev` after the card's skills).
pub fn on_card_changed(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::ItemChanged { player, instance } = *event else {
        return;
    };
    let ours = ctx
        .player(player)
        .and_then(|p| p.specialist.as_deref())
        .is_some_and(|t| t.card == instance);
    if ours {
        send_levels(ctx, player);
    }
}

/// The level of the card `player` is transformed with, if it still wears it (a kill feeds it: D112).
#[must_use]
pub fn card_level(view: View<'_, Reads>, player: &Player) -> Option<u8> {
    transformed_card(view, player).map(|(_, _, progress)| progress.level)
}

/// The card `player` is transformed with, if it still wears it: its instance, definition's experience table and
/// progress.
fn transformed_card(view: View<'_, Reads>, player: &Player) -> Option<(ItemInstanceId, XpTable, SpecialistProgress)> {
    let t = player.specialist.as_deref()?;
    let card = player
        .items()
        .worn_in(EquipSlot::Specialist)
        .filter(|card| card.id == t.card)?;
    let table = view.item(card.vnum)?.specialist?.xp_table;
    Some((card.id, table, card.specialist()))
}

/// Adds `xp` to the card `player` is transformed with: towards its next level by its table, a level up each time it
/// reaches what the level needs (the rest carried over), nothing at the highest level. Its instance and the levels
/// gained, when it has a card.
///
/// Source: reference server, the specialist's experience (none past the highest card level; the need of its level
/// taken off and the level raised; 0 experience at the highest).
fn give_card(view: View<'_, Reads>, player: &mut Player, xp: u64) -> Option<(ItemInstanceId, u8)> {
    if xp == 0 {
        return None;
    }
    let (instance, table, mut progress) = transformed_card(view, player)?;
    let rules = view.specialists();
    let max = rules.experience().max_level;
    if progress.level >= max {
        return Some((instance, 0));
    }
    progress.xp = progress.xp.saturating_add(xp);
    let levels = climb(&mut progress.level, &mut progress.xp, max, |level| {
        rules.level_xp(table, level)
    });
    if let Some(card) = player.items_mut().get_mut(ItemPlace::Worn(EquipSlot::Specialist)) {
        card.set_specialist(progress);
    }
    Some((instance, levels))
}

/// A card level up: [`Event::ItemChanged`] (the sheet's free points, `slinfo`, the card's skills: `ski` when one
/// opens), the message in the middle of the screen and the job level-up effect to the map.
///
/// Source: reference server, the specialist level-up handler (the message, the job level-up effect in range, the
/// card's skills learned again; `lev` after).
fn announce_card(ctx: &mut Ctx<'_>, player: PlayerKey, instance: ItemInstanceId) {
    ctx.emit(Event::ItemChanged { player, instance });
    let Some((character, instance)) = ctx.player(player).map(|p| (p.character(), p.instance())) else {
        return;
    };
    ctx.send(
        player,
        &ScreenMessage {
            kind: MessageKind::Middle,
            message: ChatText::new(CARD_LEVEL_UP),
        },
    );
    if let Some(instance) = instance {
        let effect = EntityEffect {
            entity: EntityRef::player(character),
            effect: JOB_LEVEL_UP_EFFECT,
        };
        ctx.broadcast(Audience::Map(instance), &effect);
    }
}

/// What a gain shows: a refill heals fully (combat's heal path) with its effect to the player; a level up sends
/// `LevelChanged` (the sheet rebuilds), then a full heal for a level or hero level, `levelup` and the level's message
/// to the player, its effects to the map; then `lev`.
///
/// Source: reference server, the final experience (refill: `stat`, effect 5) and the level-up handler (full HP and
/// MP after the new maxima, `levelup`, the message in the middle, the effects to the map; `lev` after).
pub fn announce(ctx: &mut Ctx<'_>, player: PlayerKey, gains: Gains) {
    announce_gains(ctx, player, gains);
    send_levels(ctx, player);
}

/// [`announce`] without `lev`.
fn announce_gains(ctx: &mut Ctx<'_>, player: PlayerKey, gains: Gains) {
    let Some((character, instance)) = ctx.player(player).map(|p| (p.character(), p.instance())) else {
        return;
    };
    let me = EntityRef::player(character);
    if gains.any_level() {
        ctx.emit(Event::LevelChanged { player });
    }
    if gains.refilled || gains.levels > 0 || gains.heroes > 0 {
        ctx.emit(Event::HealRequested {
            target: Entity::Player(player),
            hp: u32::MAX,
            mp: u32::MAX,
            healer: None,
        });
    }
    if gains.refilled && gains.levels == 0 {
        ctx.send(
            player,
            &EntityEffect {
                entity: me,
                effect: REFILL_EFFECT,
            },
        );
    }
    for (gained, text, effects) in [
        (gains.levels, LEVEL_UP, &LEVEL_UP_EFFECTS[..]),
        (gains.jobs, JOB_LEVEL_UP, &[JOB_LEVEL_UP_EFFECT][..]),
        (gains.heroes, HERO_LEVEL_UP, &LEVEL_UP_EFFECTS[..]),
    ] {
        if gained == 0 {
            continue;
        }
        ctx.send(
            player,
            &LevelUp {
                character: character.get(),
            },
        );
        ctx.send(
            player,
            &ScreenMessage {
                kind: MessageKind::Middle,
                message: ChatText::new(text),
            },
        );
        if let Some(instance) = instance {
            for &effect in effects {
                ctx.broadcast(Audience::Map(instance), &EntityEffect { entity: me, effect });
            }
        }
    }
}

/// Tells a killer that is not the owner it got a part of the experience: a chat line in yellow.
///
/// Source: reference server, the experience generation (to the killer, on base maps).
pub fn tell_not_first(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(character) = ctx.player(player).map(game_api::Player::character) else {
        return;
    };
    ctx.send(
        player,
        &Speech {
            speaker: EntityRef::player(character).into(),
            color: ChatColor::YELLOW,
            message: ChatText::new(NOT_FIRST_HIT),
        },
    );
}

/// `lev`: the levels, the experience within each and what each needs (`progression.toml`; 0 at the highest level).
/// Above level 92 the level's experience is in thousands; an adventurer's job level reads its own table (at its
/// highest too: `experience.md` question 8); a character
/// that is not a hero yet is shown what hero level 1 needs. The class points are the character's
/// (`game_api::skills::class_points`, as the skill shop checks them); reputation is not kept yet: 0.
/// Transformed (D112), the job fields are the card's: its level, its experience and what its level needs.
///
/// Source: reference server, the `lev` generator ("refresh level"; the card's level and experience in the job fields
/// while transformed).
pub fn send_levels(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let view = ctx.view::<Reads>();
    let progression = view.progression();
    let Some(p) = ctx.player(player) else {
        return;
    };
    let card = transformed_card(view, p);
    let levels = p.levels;
    let earned = p.progress().earned;
    // The table by the class: at its highest job level an adventurer's need is 0, not another class's.
    let adventurer = p.appearance.class == Class::Adventurer;
    let thousands = |value: u64| {
        if levels.level > THOUSANDS_ABOVE_LEVEL {
            value / 1000
        } else {
            value
        }
    };
    let (job_level, job_level_xp, job_need) = match card {
        Some((_, table, progress)) => (
            progress.level,
            progress.xp,
            view.specialists().level_xp(table, progress.level).unwrap_or(0),
        ),
        None => (
            levels.job,
            earned.job_xp,
            progression.job_xp(levels.job, adventurer).unwrap_or(0),
        ),
    };
    let packet = LevelsPacket {
        level: levels.level,
        level_xp: thousands(earned.level_xp),
        job_level,
        job_level_xp,
        level_xp_max: thousands(progression.level_xp(levels.level).unwrap_or(0)),
        job_level_xp_max: narrow(job_need),
        reputation: 0,
        cp: i32::try_from(game_api::skills::class_points(p, |skill| view.skill(skill))).unwrap_or(0),
        hero_level_xp: earned.hero_xp,
        hero_level: levels.hero,
        hero_level_xp_max: narrow(progression.hero_xp(levels.hero.max(1)).unwrap_or(0)),
        unknown_11: 0,
    };
    ctx.send(player, &packet);
}

fn narrow(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// On [`Event::Transformed`] and [`Event::TurnedBack`]: `lev` (its job fields are the card's while transformed); on
/// [`Event::ClassChanged`] too (the job level and its experience may have changed), and on [`Event::SkillsTaught`]
/// (a skill bought or sold at a shop: the class points changed; council P7A N7).
///
/// Source: reference server, the transform and untransform handlers (`lev` sent with the form); the class change
/// ("refresh level").
pub fn on_form_changed(ctx: &mut Ctx<'_>, event: &Event) {
    if let Event::Transformed { player }
    | Event::TurnedBack { player }
    | Event::ClassChanged { player }
    | Event::SkillsTaught { player } = *event
    {
        send_levels(ctx, player);
    }
}

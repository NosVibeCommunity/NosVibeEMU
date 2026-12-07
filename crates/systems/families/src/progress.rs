//! What the family hears of its members (`docs/spec/families/families.md` §5, §8): their entry and exit (`gcon`,
//! the window's lines), their level-ups (family experience), their upgrades worth a history line.

use crate::Reads;
use crate::founding::wall;
use crate::members::ask;
use crate::summary::{self, family};
use game_api::realm::families::FamiliesRequest;
use game_api::{Ctx, Event};

/// The upgrade above which an equipment upgrade is written in the history.
///
/// Source: reference servers, the upgrade's family log (equipment results above +4, specialist cards above +7).
pub const EQUIPMENT_LOGGED_ABOVE: u8 = 4;
/// The upgrade above which a specialist card's upgrade is written in the history.
pub const SPECIALIST_LOGGED_ABOVE: u8 = 7;

/// `Event::EnteredWorld`: the realm sends the player's family (its card, the notice, the window's lines) and tells the
/// members online (`gcon`, a chat line); outside a family, its rejoin cooldown's start.
pub fn entered(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::EnteredWorld { player } = *event else {
        return;
    };
    let Some(character) = ctx.player(player).map(game_api::Player::character) else {
        return;
    };
    let wall = wall(ctx);
    ask(
        ctx,
        FamiliesRequest::Online {
            character,
            online: true,
            wall,
        },
    );
}

/// `Event::LeavingWorld`: the members online are told (`gcon`), its last time online kept.
pub fn leaving(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::LeavingWorld { player } = *event else {
        return;
    };
    if family(ctx, player).is_none() {
        return;
    }
    let Some(character) = ctx.player(player).map(game_api::Player::character) else {
        return;
    };
    let wall = wall(ctx);
    ask(
        ctx,
        FamiliesRequest::Online {
            character,
            online: false,
            wall,
        },
    );
}

/// `Event::LevelChanged` of a member: the realm keeps its levels and gives the family the experience the level-up
/// gives (`[experience]`: level × 20 at every tenth level above 20; hero level × 20), written in the history.
///
/// Source: reference servers, the level-up's family experience (research 2 §1.6, §1.7).
pub fn level_changed(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::LevelChanged { player } = *event else {
        return;
    };
    if family(ctx, player).is_none() {
        return;
    }
    let Some((character, level, hero_level)) = ctx
        .player(player)
        .map(|p| (p.character(), p.levels.level, p.levels.hero))
    else {
        return;
    };
    let view = ctx.view::<Reads>();
    let rules = view.family_rules();
    let limits = summary::limits(view, family(ctx, player));
    let wall = wall(ctx);
    let (level_awards, hero_awards) = awards(rules, level, hero_level);
    ask(
        ctx,
        FamiliesRequest::Progressed {
            character,
            level,
            hero_level,
            level_awards,
            hero_awards,
            levels: rules.experience().levels.clone().into_boxed_slice(),
            limits,
            wall,
        },
    );
}

/// Levels and what reaching each gives, by level.
pub type Awards = Box<[(u8, u32)]>;

/// What every level up to `level` and every hero level up to `hero_level` gives, those that give something: the realm
/// counts each one passed since the level it knew (a jump of several levels at once misses none: R1-11).
#[must_use]
pub fn awards(rules: &content::FamilyRules, level: u8, hero_level: u8) -> (Awards, Awards) {
    let levels = (1..=level)
        .filter_map(|l| rules.level_up_award(l).filter(|&a| a > 0).map(|a| (l, a)))
        .collect();
    let heroes = (1..=hero_level)
        .map(|l| (l, rules.hero_level_up_award(l)))
        .filter(|&(_, a)| a > 0)
        .collect();
    (levels, heroes)
}

/// `Event::Upgraded` of a member: equipment above +4 and specialist cards above +7 are written in the history.
pub fn upgraded(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::Upgraded {
        player,
        vnum,
        upgrade,
        specialist,
    } = *event
    else {
        return;
    };
    let above = if specialist {
        SPECIALIST_LOGGED_ABOVE
    } else {
        EQUIPMENT_LOGGED_ABOVE
    };
    if upgrade <= above || family(ctx, player).is_none() {
        return;
    }
    let Some(character) = ctx.player(player).map(game_api::Player::character) else {
        return;
    };
    let view = ctx.view::<Reads>();
    let limits = summary::limits(view, family(ctx, player));
    let wall = wall(ctx);
    ask(
        ctx,
        FamiliesRequest::Upgraded {
            character,
            vnum: vnum.get(),
            upgrade,
            limits,
            wall,
        },
    );
}

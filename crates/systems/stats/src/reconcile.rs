//! The stats system's reconcilers (`docs/spec/content/reload.md` §5, the reload table of `docs/plan/phase-4.md`).
//!
//! A commit that changes a part the sheet derives from runs one reconciler item per open instance (every map may hold
//! a wearer: `Diff::maps` answers every instance for these parts). The item rebuilds the sheet of each player on the
//! instance whose sheet the change reaches, checked against the changed IDs by binary search (no allocation), and
//! sends it what changed of its window ([`crate::window::refresh`]). A player between two maps is skipped: its next
//! join rebuilds its sheet from the new version.
//!
//! The checker compares every placed player's sheet, speed and shown window with a sheet rebuilt from the version the
//! shard runs on (`content.check`, the probe).

use crate::Reads;
use content::reload::ContentPart;
use content::{Changes, Diff, View};
use game_api::{Ctx, MapInstanceId, Player, Reconciler};
use ids::{EquipSlot, SkillVnum};
use rules::stats::{Gear, StatSheet, window};

/// Every part the sheet derives from, with its reconciler (the registry asks one per part declared `Reconcile`).
pub const RECONCILERS: [(ContentPart, Reconciler); 9] = [
    (ContentPart::ItemStats, |ctx, diff, instance| {
        run(ctx, diff, instance, ContentPart::ItemStats);
    }),
    (ContentPart::Shells, |ctx, diff, instance| {
        run(ctx, diff, instance, ContentPart::Shells);
    }),
    (ContentPart::Runes, |ctx, diff, instance| {
        run(ctx, diff, instance, ContentPart::Runes);
    }),
    (ContentPart::Cellons, |ctx, diff, instance| {
        run(ctx, diff, instance, ContentPart::Cellons);
    }),
    (ContentPart::Skills, |ctx, diff, instance| {
        run(ctx, diff, instance, ContentPart::Skills);
    }),
    (ContentPart::Tattoos, |ctx, diff, instance| {
        run(ctx, diff, instance, ContentPart::Tattoos);
    }),
    (ContentPart::BaseStats, |ctx, diff, instance| {
        run(ctx, diff, instance, ContentPart::BaseStats);
    }),
    (ContentPart::BaseSpeed, |ctx, diff, instance| {
        run(ctx, diff, instance, ContentPart::BaseSpeed);
    }),
    (ContentPart::SpecialistRules, |ctx, diff, instance| {
        run(ctx, diff, instance, ContentPart::SpecialistRules);
    }),
];

/// The reconciler of `part` on one open instance: every player standing there whose sheet the change reaches gets it
/// rebuilt from the new version, and its client what changed.
///
/// Source: plan, the reload table ("every player wearing a changed or removed item gets its sheet recomputed", ...);
/// D70 for the base speed.
fn run(ctx: &mut Ctx<'_>, diff: &Diff, instance: MapInstanceId, part: ContentPart) {
    let view = ctx.view::<Reads>();
    let previous = ctx.previous_view::<Reads>();
    // By index, not by a copy of the list: a rebuild moves nobody.
    let count = ctx.world().instance(instance).map_or(0, |open| open.players().len());
    for index in 0..count {
        let Some(&player) = ctx
            .world()
            .instance(instance)
            .and_then(|open| open.players().get(index))
        else {
            break;
        };
        let reached = ctx
            .player(player)
            .is_some_and(|p| reaches(part, diff, p, view, previous));
        if reached {
            crate::window::refresh(ctx, player);
        }
    }
}

/// Whether a change of `part` reaches a player's sheet.
///
/// - `ItemStats`: an item it wears was added (an inert item comes back), removed or changed;
/// - `Shells`, `Runes`, `Cellons`: a shell option, rune or cellon option on a line of an item it wears;
/// - `Skills`: a skill of one of its tattoos, or one it learned (a passive one's effects are on its sheet); `Tattoos`: the design of one of its tattoo skills, before or after;
/// - `BaseStats`, `BaseSpeed`: its class;
/// - `SpecialistRules` (the free points, the cost and effect tables, the bonuses: D126): it is transformed.
#[must_use]
pub fn reaches(
    part: ContentPart,
    diff: &Diff,
    player: &Player,
    now: View<'_, Reads>,
    before: Option<View<'_, Reads>>,
) -> bool {
    let items = player.items();
    let class = player.appearance.class;
    let worn = || {
        EquipSlot::ALL
            .iter()
            .filter_map(|&slot| Some((slot, items.worn_in(slot)?)))
    };
    let tattoos = || (0..game_api::items::TATTOO_SLOTS).filter_map(|index| Gear::tattoo(items, index));
    match part {
        ContentPart::ItemStats => worn().any(|(_, item)| touches(diff.item_stats(), item.stats_vnum())),
        ContentPart::Shells => worn().any(|(slot, _)| {
            (0..)
                .map_while(|line| Gear::shell_line(items, slot, line))
                .any(|(option, _, _)| touches(diff.shells(), option))
        }),
        ContentPart::Runes => worn().any(|(slot, _)| {
            (0..)
                .map_while(|line| Gear::rune_line(items, slot, line))
                .any(|(rune, _)| touches(diff.runes(), rune))
        }),
        ContentPart::Cellons => worn().any(|(slot, _)| {
            (0..)
                .map_while(|line| Gear::cellon_line(items, slot, line))
                .any(|(option, _)| touches(diff.cellons(), option))
        }),
        ContentPart::Skills => {
            tattoos().any(|(skill, _)| touches(diff.skills(), skill))
                || player
                    .progress()
                    .skills()
                    .iter()
                    .any(|&skill| touches(diff.skills(), skill))
        }
        ContentPart::Tattoos => tattoos().any(|(skill, _)| {
            let design = |view: View<'_, Reads>, skill: SkillVnum| view.tattoo_of_skill(skill).map(|d| d.item);
            [Some(now), before]
                .into_iter()
                .flatten()
                .filter_map(|view| design(view, skill))
                .any(|item| touches(diff.tattoos(), item))
        }),
        ContentPart::BaseStats => diff.base_stats().contains(&class),
        ContentPart::BaseSpeed => diff.base_speed().contains(&class),
        ContentPart::SpecialistRules => diff.specialists() && player.specialist.is_some(),
        _ => false,
    }
}

/// Whether `id` was added, removed or changed.
fn touches<I: Ord + Copy>(changes: &Changes<I>, id: I) -> bool {
    [changes.added(), changes.removed(), changes.changed()]
        .into_iter()
        .any(|ids| ids.binary_search(&id).is_ok())
}

/// The checker of the sheets: every player standing on a map has the sheet a rebuild from the version the shard runs
/// on gives, its speed is that sheet's (or its game master override, D175), and its client was last shown that sheet's window. A player between two maps
/// is not checked (its next join rebuilds it).
pub fn check(ctx: &Ctx<'_>, violations: &mut Vec<String>) {
    let view = ctx.view::<Reads>();
    let mut fresh = StatSheet::new();
    for (key, player) in ctx.world().players() {
        if player.location().is_none() {
            continue;
        }
        let family = ctx
            .world()
            .social()
            .cache(key)
            .map_or(0, game_api::social::SocialCache::family_percent);
        player.rebuild_into(&mut fresh, &view, family);
        let expected = window(&fresh);
        let character = player.character();
        if player.stats.sheet != fresh {
            violations.push(format!(
                "character {character}'s stat sheet is not the one the version gives"
            ));
        }
        // A game master's speed (`player.speed`, D175) stands for the sheet's while set.
        let speed = ctx.world().gm_overrides().speed(key).unwrap_or(expected.speed);
        if player.speed != speed {
            violations.push(format!(
                "character {character} has speed {}, its sheet (or its game master override) gives {speed}",
                player.speed
            ));
        }
        if player.stats.shown != Some(expected) {
            violations.push(format!(
                "character {character}'s client was last shown {:?}, its sheet gives {expected:?}",
                player.stats.shown
            ));
        }
    }
}

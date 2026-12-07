//! The companions system's reconciler (`docs/spec/content/reload.md` §5; the reload table of `docs/plan/phase-6.md`,
//! `Monsters`, D126): a mate shows its companion's monster.
//!
//! - its definition removed: the companion goes to the kennel (D67's rule: the record is kept, inert; its window
//!   names it `@`, and it cannot be summoned while its monster is missing); the map gets its `out 2`;
//! - its definition changed: the mate is drawn again (`out 2`, `in 2`: the share of HP and MP it shows), its owner
//!   gets its control and window again, and [`game_api::Event::CompanionChanged`] tells the stats system (task 6.5).
//!
//! The checker finds a mate whose record does not name it back, stands away from its owner's instance, is not in the
//! team, or shows a monster the version does not define.

use crate::{Reads, look, team};
use content::Diff;
use game_api::{Ctx, Event, MapInstanceId};
use packets::entity::EntityRef;
use packets::world::EntityOut;

/// After a commit that changed monster definitions, every mate of `instance` whose monster is gone or changed.
pub fn reconcile(ctx: &mut Ctx<'_>, diff: &Diff, instance: MapInstanceId) {
    let changes = diff.monsters();
    if changes.removed().is_empty() && changes.changed().is_empty() {
        return;
    }
    let mut after = None;
    while let Some((key, mate)) = ctx.world().next_mate(instance, after) {
        after = Some(key);
        let (owner, companion, id) = (mate.owner(), mate.companion(), mate.client_id().get());
        let Some(vnum) = ctx.world().mate_record(key).map(|(_, record)| record.vnum) else {
            continue;
        };
        if changes.removed().binary_search(&vnum).is_ok() {
            team::leave_team(ctx, owner, companion);
            continue;
        }
        if changes.changed().binary_search(&vnum).is_err() {
            continue;
        }
        crate::sheet::rebuild(ctx, key);
        if let Some(audience) = ctx.player(owner).and_then(|p| team::owner_audience(p, owner)) {
            ctx.broadcast(
                audience,
                &EntityOut {
                    entity: EntityRef::npc(id),
                },
            );
            look::send_in(ctx, audience, key);
        }
        team::send_control(ctx, owner, key);
        look::send_window(ctx, owner, companion);
        ctx.emit(Event::CompanionChanged {
            player: owner,
            companion,
        });
    }
}

/// After a commit that changed a part a companion's sheet derives from (its tables, a partner's items and their
/// lines): a transformed partner whose card is no longer a partner card turns back
/// ([`crate::cards::turn_back_without_card`]); every other mate of `instance` gets its sheet rebuilt from the new
/// version (its HP and MP within the new maxima), and its owner its window, gauges and `cond 2` again when what they
/// show changed ([`crate::sheet::refresh`]). Rebuilding every mate of the instance is cheap (at most two per player) and
/// needs no lookup of what each wears.
///
/// Source: plan, the reload table (`CompanionRules`: companions' sheets dirty, `pst`, `sc_n`, `sc_p`); D126; the
/// mate's `cond` after its statistics change (its speed, its states: PR #17).
pub fn sheets(ctx: &mut Ctx<'_>, _: &Diff, instance: MapInstanceId) {
    let mut after = None;
    while let Some((key, mate)) = ctx.world().next_mate(instance, after) {
        after = Some(key);
        let (owner, companion) = (mate.owner(), mate.companion());
        // A partner whose card is no longer one turns back (its sheet rebuilt and shown there).
        if crate::cards::turn_back_without_card(ctx, owner, companion) {
            continue;
        }
        crate::sheet::refresh(ctx, key);
    }
}

/// After a commit that changed the companion tables: the sheets ([`sheets`]), then the buffs each player of `instance`
/// with a team holds from it, in step with what its team grants under the new tables (the pets' owner buffs, the
/// partner cards' buffs: [`crate::skills::sync_owner_buffs`]).
///
/// Source: plan, the reload table (`CompanionRules`: companions' sheets dirty; owner buffs: council P6B).
pub fn companion_rules(ctx: &mut Ctx<'_>, diff: &Diff, instance: MapInstanceId) {
    sheets(ctx, diff, instance);
    let mut index = 0;
    while let Some(player) = ctx
        .world()
        .instance(instance)
        .and_then(|map| map.players().get(index).copied())
    {
        index += 1;
        if ctx.player(player).and_then(game_api::Player::companions).is_some() {
            crate::skills::sync_owner_buffs(ctx, player);
        }
    }
}

/// The checker of the companion tables: the sheets ([`check_sheets`]), and every player's buffs that a companion
/// grants are those its team grants under the version the shard runs on.
pub fn check_rules(ctx: &Ctx<'_>, violations: &mut Vec<String>) {
    check_sheets(ctx, violations);
    for (key, player) in ctx.world().players() {
        let mut running: Vec<ids::CardId> = ctx
            .effects(game_api::Entity::Player(key))
            .map(|effects| {
                effects
                    .buffs()
                    .iter()
                    .filter(|buff| buff.while_companion)
                    .map(|buff| buff.card)
                    .collect()
            })
            .unwrap_or_default();
        let mut wanted: Vec<ids::CardId> = crate::skills::granted_cards(ctx, key).collect();
        running.sort_unstable();
        wanted.sort_unstable();
        wanted.dedup();
        if running != wanted {
            violations.push(format!(
                "{}'s buffs from its companions are {running:?}, its team grants {wanted:?}",
                player.name
            ));
        }
    }
}

/// The checker of the sheets: every mate's sheet is the one a rebuild from the version the shard runs on gives, and a
/// transformed partner wears a partner card.
pub fn check_sheets(ctx: &Ctx<'_>, violations: &mut Vec<String>) {
    let view = ctx.view::<Reads>();
    let mut fresh = rules::stats::StatSheet::new();
    for (key, player) in ctx.world().players() {
        let Some(companions) = player.companions() else {
            continue;
        };
        for record in companions.all() {
            let Some(mate) = record.mate().and_then(|mate| ctx.world().mate(mate)) else {
                continue;
            };
            if record.live.transformed && !crate::cards::wears_card(ctx, key, record.at()) {
                violations.push(format!(
                    "{}'s {} stays transformed without a partner card",
                    player.name,
                    record.at()
                ));
            }
            let Some(def) = view.monster(record.vnum) else {
                continue;
            };
            let partner = record.is_partner();
            let holder = rules::stats::CompanionHolder {
                vnum: record.vnum,
                def,
                rules: view.companions(),
                partner,
                level: record.level,
                transformed: record.live.transformed,
                family: ctx
                    .world()
                    .social()
                    .cache(key)
                    .map_or(0, game_api::social::SocialCache::family_percent),
            };
            let gear = game_api::items::MateGear {
                partner: partner.then(|| (player.items(), record.at().slot)),
                buffs: mate.effects.as_deref(),
            };
            fresh.rebuild_companion(&holder, &gear, &game_api::MateContent(view));
            if mate.sheet.as_deref() != Some(&fresh) {
                violations.push(format!(
                    "{}'s {}'s stat sheet is not the one the version gives",
                    player.name,
                    record.at()
                ));
            }
        }
    }
}

/// Checks every mate of the shard against its record and the version.
pub fn check(ctx: &Ctx<'_>, violations: &mut Vec<String>) {
    let view = ctx.view::<Reads>();
    for (key, player) in ctx.world().players() {
        let Some(companions) = player.companions() else {
            continue;
        };
        for record in companions.all() {
            let Some(mate) = record.mate().and_then(|mate| ctx.world().mate(mate).map(|m| (mate, m))) else {
                continue;
            };
            let (mate_key, mate) = mate;
            let at = record.at();
            if mate.owner() != key || mate.companion() != at {
                violations.push(format!("{}'s {at} names a mate of another record", player.name));
            }
            if !record.in_team {
                violations.push(format!("{}'s {at} stands on a map out of the team", player.name));
            }
            if player.instance() != Some(mate_key.instance()) {
                violations.push(format!("{}'s {at} stands away from its owner's instance", player.name));
            }
            if view.monster(record.vnum).is_none() {
                violations.push(format!(
                    "{}'s {at} stands as monster {} that the version does not define",
                    player.name, record.vnum
                ));
            }
        }
    }
}

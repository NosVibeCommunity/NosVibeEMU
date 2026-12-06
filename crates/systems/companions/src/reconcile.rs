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

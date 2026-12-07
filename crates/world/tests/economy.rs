//! The gold path and its log (D140), the held answer of a durable action (D141) and forced outcomes (D143)
//! (`docs/spec/economy/durability.md`, `audit.md`).

use crate::support::{lines, player};
use proto::Codepage;
use world::{ForcedOutcome, GameTime, GoldRefused, MAX_FORCED, PlayerKey, Progress, World};

const LIMIT: u64 = 1_000;

fn gold_world() -> (World, PlayerKey) {
    let mut world = World::new();
    let key = world.insert_player(player(1, Codepage::Windows1252)).unwrap();
    (world, key)
}

fn flushed(world: &mut World) -> Vec<String> {
    let mut got = Vec::new();
    world.flush(&mut |flushed| got.extend(lines(flushed.bytes, Codepage::Windows1252)));
    got
}

#[test]
fn gold_changes_within_the_limit_and_logs_each_change() {
    let mut progress = Progress::default();
    let at = GameTime::from_millis(5);
    assert_eq!(progress.change_gold(600, LIMIT, at, "pickup", None), Ok(600));
    assert_eq!(
        progress.change_gold(400, LIMIT, at, "pickup", None),
        Ok(1000),
        "the limit itself is allowed"
    );
    assert_eq!(
        progress.change_gold(1, LIMIT, at, "pickup", None),
        Err(GoldRefused::AboveLimit)
    );
    assert_eq!(
        progress.change_gold(-1001, LIMIT, at, "npc shop 1 buy", Some("{\"vnum\":1}")),
        Err(GoldRefused::BelowZero)
    );
    assert_eq!(
        progress.change_gold(-1000, LIMIT, at, "npc shop 1 buy", Some("{\"vnum\":1}")),
        Ok(0)
    );
    assert_eq!(
        progress.change_gold(0, LIMIT, at, "nothing", None),
        Ok(0),
        "0 changes nothing"
    );
    let log: Vec<(i64, u64, &str, Option<&str>)> = progress
        .gold_events()
        .iter()
        .map(|p| {
            (
                p.event.delta,
                p.event.balance,
                &*p.event.source,
                p.event.detail.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        log,
        [
            (600, 600, "pickup", None),
            (400, 1000, "pickup", None),
            (-1000, 0, "npc shop 1 buy", Some("{\"vnum\":1}")),
        ],
        "refusals and a delta of 0 log nothing"
    );
    assert_eq!(progress.gold(), 0);
}

#[test]
fn gold_near_the_top_of_its_type_is_refused_not_wrapped() {
    let mut progress = Progress::default();
    progress
        .change_gold(i64::MAX, u64::MAX, GameTime::ZERO, "test", None)
        .unwrap();
    progress
        .change_gold(i64::MAX, u64::MAX, GameTime::ZERO, "test", None)
        .unwrap();
    assert_eq!(
        progress.change_gold(2, u64::MAX, GameTime::ZERO, "test", None),
        Err(GoldRefused::AboveLimit)
    );
    assert_eq!(
        progress.change_gold(i64::MIN, u64::MAX, GameTime::ZERO, "test", None),
        Ok((1 << 63) - 2),
        "i64::MIN's size is taken whole"
    );
}

#[test]
fn a_gold_change_marks_the_progress_for_the_next_save_and_a_refusal_does_not() {
    let (mut world, key) = gold_world();
    let p = world.player_mut(key).unwrap();
    assert_eq!(
        p.change_gold(-1, LIMIT, GameTime::ZERO, "test", None),
        Err(GoldRefused::BelowZero)
    );
    assert!(!p.progress_changed());
    p.change_gold(5, LIMIT, GameTime::ZERO, "test", None).unwrap();
    assert!(p.progress_changed());
}

#[test]
fn gold_events_are_keyed_by_the_first_snapshot_and_dropped_once_stored() {
    let (mut world, key) = gold_world();
    let at = GameTime::ZERO;
    let change = |world: &mut World, delta| {
        world
            .player_mut(key)
            .unwrap()
            .change_gold(delta, LIMIT, at, "test", None)
            .unwrap();
    };
    let keys = |world: &World| -> Vec<Option<(u64, u32)>> {
        world
            .player(key)
            .unwrap()
            .progress()
            .gold_events()
            .iter()
            .map(|p| p.key)
            .collect()
    };
    change(&mut world, 1);
    change(&mut world, 2);
    let record = world.take_progress_snapshot(key, 7, at).unwrap();
    assert_eq!(keys(&world), [Some((7, 0)), Some((7, 1))]);
    assert_eq!(record.gold, 3);
    assert_eq!(record.gold_events.len(), 2, "the snapshot carries them with their keys");
    change(&mut world, 3);
    let record = world.take_progress_snapshot(key, 8, at).unwrap();
    assert_eq!(
        record.gold_events.iter().map(|p| p.key).collect::<Vec<_>>(),
        [Some((7, 0)), Some((7, 1)), Some((8, 0))],
        "a later snapshot carries them again under the same keys"
    );
    change(&mut world, 4);
    world.events_stored(key);
    assert_eq!(keys(&world), [None], "the ones logged since stay");
}

#[test]
fn a_restored_progress_keeps_its_gold_and_waiting_events() {
    let mut progress = Progress::default();
    progress.change_gold(9, LIMIT, GameTime::ZERO, "test", None).unwrap();
    let record = progress.record(GameTime::ZERO);
    let restored = Progress::restore(&record, GameTime::ZERO);
    assert_eq!(restored.gold(), 9);
    assert_eq!(restored.gold_events(), progress.gold_events());
}

#[test]
fn forced_outcomes_are_taken_in_order_and_the_box_goes_when_empty() {
    let (mut world, key) = gold_world();
    let p = world.player_mut(key).unwrap();
    assert_eq!(p.take_forced(), None);
    p.force(ForcedOutcome::Destroy, 2);
    p.force(ForcedOutcome::Value(42), 1);
    p.force(ForcedOutcome::Success, 0);
    assert_eq!(p.take_forced(), Some(ForcedOutcome::Destroy));
    assert_eq!(p.take_forced(), Some(ForcedOutcome::Destroy));
    assert_eq!(p.take_forced(), Some(ForcedOutcome::Value(42)));
    assert_eq!(p.take_forced(), None);
    assert!(p.interaction().is_none(), "an empty interaction is not kept");
    p.force(ForcedOutcome::Fail, u16::MAX);
    assert_eq!(
        p.clear_forced(),
        u32::from(MAX_FORCED),
        "one call forces at most MAX_FORCED"
    );
    assert!(p.interaction().is_none());
    for name in ["success", "fail", "fixed", "destroy", "ruin", "downgrade", "17"] {
        assert_eq!(
            ForcedOutcome::parse(name).map(ForcedOutcome::name).as_deref(),
            Some(name)
        );
    }
    assert_eq!(ForcedOutcome::parse("maybe"), None);
}

#[test]
fn a_held_answer_reaches_the_output_only_when_its_save_is_stored() {
    let (mut world, key) = gold_world();
    world.hold(key, "gold 5 0");
    world.hold(key, "msg 0 done");
    assert!(world.player(key).unwrap().is_holding());
    assert!(flushed(&mut world).is_empty(), "nothing is sent while held");
    let mut holding = Vec::new();
    world.take_holding(&mut holding);
    assert_eq!(holding, [key], "listed once for its save");
    assert!(!world.release_held(key, 9), "not before its save is sent");
    world.held_saved_as(key, 4);
    assert!(!world.release_held(key, 3), "an older save does not release it");
    assert!(world.held_delayed(key), "the first failure is told");
    assert!(!world.held_delayed(key), "only once");
    assert!(world.release_held(key, 4));
    assert!(!world.player(key).unwrap().is_holding());
    assert!(world.player(key).unwrap().interaction().is_none());
    assert_eq!(flushed(&mut world), ["gold 5 0", "msg 0 done"]);
}

#[test]
fn holding_more_after_the_save_was_sent_waits_for_a_new_save() {
    let (mut world, key) = gold_world();
    let mut holding = Vec::new();
    world.hold(key, "gold 5 0");
    world.take_holding(&mut holding);
    world.held_saved_as(key, 4);
    world.hold(key, "gold 6 0");
    world.take_holding(&mut holding);
    assert_eq!(holding, [key], "listed again");
    assert!(
        !world.release_held(key, 4),
        "the save sent before does not hold what came after"
    );
    world.held_saved_as(key, 5);
    assert!(world.release_held(key, 5));
    assert_eq!(flushed(&mut world), ["gold 5 0", "gold 6 0"]);
}

#[test]
fn a_failed_handler_holds_nothing() {
    let (mut world, key) = gold_world();
    let mut holding = Vec::new();
    world.stage_output();
    world.hold(key, "gold 5 0");
    world.rollback_output();
    assert!(!world.player(key).unwrap().is_holding());
    world.take_holding(&mut holding);
    assert!(holding.is_empty());

    // An answer held and saved before: a failed handler leaves it as it was.
    world.hold(key, "gold 5 0");
    world.take_holding(&mut holding);
    world.held_saved_as(key, 2);
    world.stage_output();
    world.hold(key, "gold 7 0");
    world.rollback_output();
    world.take_holding(&mut holding);
    assert!(holding.is_empty());
    assert!(world.release_held(key, 2));
    assert_eq!(flushed(&mut world), ["gold 5 0"]);
}

/// The social side tables (D157): an invitation counts until it expires and goes with either side; a group disbands
/// when one member is left, its leader the first in join order.
#[test]
fn invitations_expire_and_groups_disband_at_one_member() {
    use world::social::{Groups, Invitations, InviteKind};
    let (a, b, c) = (
        ids::CharacterId::new(1),
        ids::CharacterId::new(2),
        ids::CharacterId::new(3),
    );
    let mut invitations = Invitations::default();
    invitations.invite(a, b, InviteKind::Group, GameTime::from_millis(60_000));
    invitations.invite(c, a, InviteKind::Trade, GameTime::from_millis(10_000));
    assert!(invitations.is_pending(a, b, InviteKind::Group, GameTime::from_millis(59_999)));
    assert!(
        !invitations.is_pending(a, b, InviteKind::Friend, GameTime::ZERO),
        "another kind"
    );
    assert!(
        !invitations.is_pending(a, b, InviteKind::Group, GameTime::from_millis(60_000)),
        "expired"
    );
    assert_eq!(invitations.expire(GameTime::from_millis(10_000)), 1);
    assert_eq!(invitations.drop_character(b), 1, "the invited one left");
    assert!(invitations.is_empty());

    let mut world = World::new();
    let keys: Vec<PlayerKey> = (1..=3)
        .map(|n| world.insert_player(player(n, Codepage::Windows1252)).unwrap())
        .collect();
    // The player's entries go when it leaves the world.
    world.social_mut().cache_mut(keys[0]).blacklist.insert(b);
    assert!(world.social().blacklists(keys[0], b));
    assert!(world.social_bytes(keys[0]).unwrap() > 0);
    world.remove_player(keys[0], GameTime::ZERO).unwrap();
    assert!(world.social().cache(keys[0]).is_none());
    let mut groups = Groups::default();
    let id = groups.form(&keys[..2]).unwrap();
    assert!(groups.join(id, keys[2]));
    assert!(!groups.join(id, keys[2]), "already in it");
    assert_eq!(groups.leave(keys[0]), Some((id, false)));
    assert_eq!(
        groups.get(id).unwrap().members,
        vec![keys[1], keys[2]],
        "the next in join order leads"
    );
    assert_eq!(groups.leave(keys[1]), Some((id, true)), "one left: disbanded");
    assert_eq!(groups.of(keys[2]), None);
    assert!(groups.is_empty());
}

/// Drops shared by order (D161): the turn goes round the members in join order, skipping those `eligible` refuses
/// (not on the kill's instance), and stays on the member it pointed to when one before it leaves.
#[test]
fn the_turn_of_a_group_skips_members_elsewhere() {
    use world::social::{Groups, Sharing};
    let mut world = World::new();
    let keys: Vec<PlayerKey> = (1..=3)
        .map(|n| world.insert_player(player(n, Codepage::Windows1252)).unwrap())
        .collect();
    let mut groups = Groups::default();
    let id = groups.form(&keys[..2]).unwrap();
    assert!(groups.join(id, keys[2]));
    assert_eq!(
        groups.get(id).unwrap().sharing,
        Sharing::ByOrder,
        "a new group shares by order"
    );
    let all = |_| true;
    assert_eq!(groups.next_in_turn(id, all), Some(keys[0]));
    assert_eq!(groups.next_in_turn(id, all), Some(keys[1]));
    assert_eq!(groups.next_in_turn(id, all), Some(keys[2]));
    assert_eq!(groups.next_in_turn(id, all), Some(keys[0]), "round again");
    // The second member stands elsewhere: skipped.
    let away = keys[1];
    assert_eq!(groups.next_in_turn(id, |m| m != away), Some(keys[2]));
    assert_eq!(groups.next_in_turn(id, |m| m != away), Some(keys[0]));
    assert_eq!(groups.next_in_turn(id, |_| false), None, "no one there: the turn stays");
    assert_eq!(groups.next_in_turn(id, all), Some(keys[1]));
    // The turn points to the third; the first leaves: still the third's.
    assert_eq!(groups.leave(keys[0]), Some((id, false)));
    assert_eq!(
        groups.get(id).unwrap().leader(),
        Some(keys[1]),
        "the next in join order leads"
    );
    assert_eq!(groups.next_in_turn(id, all), Some(keys[2]));
}

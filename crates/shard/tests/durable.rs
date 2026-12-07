//! Durable answers (D141, `docs/spec/economy/durability.md`): an action's answer is held until a save that holds its
//! outcome is stored; superseded releases nothing; a failure tells the player once and sends the save again; leaving
//! drops the answer; an answer about another session's save never touches the player.

use crate::support::{Harness, TOWN, cell};
use ids::CharacterId;
use shard::{DURABLE_RETRY_MS, Inbound, Outbound, SAVE_DELAYED, SaveFailed, Saved};
use world::SessionId;

/// The versions of the saves in `outbound`, by character.
fn saves(outbound: &[Outbound]) -> Vec<(u64, u64)> {
    outbound
        .iter()
        .filter_map(|m| match m {
            Outbound::Save { character, version, .. } => Some((character.get(), *version)),
            _ => None,
        })
        .collect()
}

fn answer(h: &mut Harness, n: u64, version: u64, result: Result<Saved, SaveFailed>) {
    h.handle(Inbound::SaveDone {
        character: CharacterId::new(n),
        session: SessionId::new(n),
        version,
        result,
    });
}

fn entered() -> Harness {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.take(1);
    h.take_outbound();
    h
}

#[test]
fn the_answer_waits_for_its_save_and_shows_once_it_is_stored() {
    let mut h = entered();
    h.send(1, &["attempt 5"]);
    assert_eq!(h.take(1), ["map sees it"], "what is not held goes out at once");
    assert_eq!(
        saves(&h.take_outbound()),
        [(1, 4)],
        "a save is sent at once, off the periodic interval"
    );
    answer(&mut h, 1, 4, Ok(Saved::Stored(4)));
    assert_eq!(h.take(1), ["gold 5 0", "msg 0 done"]);
    let p = h.shard.world().players().next().unwrap().1;
    assert!(!p.is_holding());
    assert_eq!(p.progress().gold(), 5);
}

#[test]
fn an_action_while_an_answer_is_held_is_refused_as_busy() {
    let mut h = entered();
    h.send(1, &["attempt 5", "attempt 7"]);
    assert_eq!(h.take(1), ["map sees it", "busy"]);
    assert_eq!(
        saves(&h.take_outbound()),
        [(1, 4)],
        "the refused one changed nothing and sent no save"
    );
    answer(&mut h, 1, 4, Ok(Saved::Stored(4)));
    h.send(1, &["attempt 7"]);
    h.take(1);
    assert_eq!(saves(&h.take_outbound()), [(1, 5)]);
    answer(&mut h, 1, 5, Ok(Saved::Stored(5)));
    assert_eq!(h.take(1), ["gold 12 0", "msg 0 done"]);
}

#[test]
fn superseded_releases_nothing_and_the_newer_save_releases_it() {
    let mut h = entered();
    h.send(1, &["attempt 5"]);
    h.take(1);
    assert_eq!(saves(&h.take_outbound()), [(1, 4)]);
    h.send(1, &["walk 1 1", "go 2 1 1"]);
    assert_eq!(saves(&h.take_outbound()), [(1, 5)], "a map change saves again");
    answer(&mut h, 1, 4, Ok(Saved::Superseded));
    assert!(
        !h.take(1).iter().any(|l| l.starts_with("gold")),
        "superseded is not stored"
    );
    answer(&mut h, 1, 5, Ok(Saved::Stored(5)));
    // The answer first, then the map change that waited behind it (PR #19 B4).
    assert!(h.take(1).starts_with(&["gold 5 0".to_owned(), "msg 0 done".to_owned()]));
}

#[test]
fn an_older_stored_save_does_not_release_a_newer_answer() {
    let mut h = entered();
    h.send(1, &["walk 1 1", "go 2 1 1"]);
    assert_eq!(saves(&h.take_outbound()), [(1, 4)]);
    h.send(1, &["attempt 5"]);
    assert_eq!(saves(&h.take_outbound()), [(1, 5)]);
    h.take(1);
    answer(&mut h, 1, 4, Ok(Saved::Stored(4)));
    assert!(h.take(1).is_empty());
    answer(&mut h, 1, 5, Ok(Saved::Stored(5)));
    assert_eq!(h.take(1), ["gold 5 0", "msg 0 done"]);
}

#[test]
fn a_failed_save_tells_the_player_once_and_is_sent_again_until_stored() {
    let mut h = entered();
    h.send(1, &["attempt 5"]);
    h.take(1);
    assert_eq!(saves(&h.take_outbound()), [(1, 4)]);
    answer(&mut h, 1, 4, Err(SaveFailed));
    let told = h.take(1);
    assert_eq!(told.len(), 1);
    assert!(
        told[0].starts_with("say 1 1 11 ") && told[0].ends_with(SAVE_DELAYED),
        "{told:?}"
    );
    // Busy at once while it waits; plays on otherwise, its output behind the answer (PR #19 B4).
    h.send(1, &["attempt 1", "echo hi"]);
    assert_eq!(h.take(1), ["busy"]);
    assert!(saves(&h.take_outbound()).is_empty());
    h.advance_to(DURABLE_RETRY_MS - 1);
    assert!(saves(&h.take_outbound()).is_empty());
    h.advance_to(DURABLE_RETRY_MS);
    assert_eq!(saves(&h.take_outbound()), [(1, 5)], "sent again after the retry time");
    answer(&mut h, 1, 5, Err(SaveFailed));
    assert!(h.take(1).is_empty(), "told once");
    h.advance_to(2 * DURABLE_RETRY_MS);
    assert_eq!(saves(&h.take_outbound()), [(1, 6)]);
    answer(&mut h, 1, 6, Ok(Saved::Stored(6)));
    assert_eq!(h.take(1), ["gold 5 0", "msg 0 done", "echo hi"]);
    h.advance_to(3 * DURABLE_RETRY_MS);
    assert!(saves(&h.take_outbound()).is_empty(), "no retry once released");
}

#[test]
fn a_later_periodic_save_stored_releases_a_delayed_answer_and_ends_the_retries() {
    let mut h = entered();
    h.send(1, &["attempt 5"]);
    h.take(1);
    h.take_outbound();
    answer(&mut h, 1, 4, Err(SaveFailed));
    h.take(1);
    h.send(1, &["walk 1 1", "go 2 1 1"]);
    assert_eq!(saves(&h.take_outbound()), [(1, 5)]);
    answer(&mut h, 1, 5, Ok(Saved::Stored(5)));
    // The answer first, then the map change that waited behind it (PR #19 B4).
    assert!(h.take(1).starts_with(&["gold 5 0".to_owned(), "msg 0 done".to_owned()]));
    h.advance_to(DURABLE_RETRY_MS);
    assert!(saves(&h.take_outbound()).is_empty(), "the retry was cancelled");
}

/// A retry sent while an earlier covering save is still in flight does not raise the version that releases the
/// answer: that earlier save, stored, releases it (council P7A N3).
#[test]
fn a_covering_save_sent_before_a_retry_releases_the_answer() {
    let mut h = entered();
    h.send(1, &["attempt 5"]);
    h.take(1);
    assert_eq!(saves(&h.take_outbound()), [(1, 4)]);
    answer(&mut h, 1, 4, Err(SaveFailed));
    h.take(1);
    h.send(1, &["walk 1 1", "go 2 1 1"]);
    assert_eq!(saves(&h.take_outbound()), [(1, 5)], "a map change's save, in flight");
    h.advance_to(DURABLE_RETRY_MS);
    assert_eq!(saves(&h.take_outbound()), [(1, 6)], "the retry");
    answer(&mut h, 1, 5, Ok(Saved::Stored(5)));
    // The answer first, then the map change that waited behind it (PR #19 B4).
    assert!(h.take(1).starts_with(&["gold 5 0".to_owned(), "msg 0 done".to_owned()]));
    answer(&mut h, 1, 6, Ok(Saved::Stored(6)));
    assert!(h.take(1).is_empty(), "released once");
    h.advance_to(2 * DURABLE_RETRY_MS);
    assert!(saves(&h.take_outbound()).is_empty(), "no retry once released");
}

#[test]
fn leaving_with_a_held_answer_saves_it_and_drops_the_bytes() {
    let mut h = entered();
    h.send(1, &["attempt 5"]);
    h.take(1);
    assert_eq!(saves(&h.take_outbound()), [(1, 4)]);
    answer(&mut h, 1, 4, Err(SaveFailed));
    h.take(1);
    h.exit(1);
    let out = h.take_outbound();
    assert_eq!(saves(&out), [(1, 5)], "the final save carries the outcome");
    assert!(out.iter().any(|m| matches!(
        m,
        Outbound::Left {
            final_save: Some(5),
            ..
        }
    )));
    answer(&mut h, 1, 5, Ok(Saved::Stored(5)));
    h.advance_to(DURABLE_RETRY_MS);
    assert!(h.take(1).is_empty(), "nothing reaches a session that left");
    assert!(saves(&h.take_outbound()).is_empty(), "its retry was cancelled with it");
}

#[test]
fn an_answer_about_another_session_never_touches_the_player() {
    let mut h = entered();
    h.send(1, &["attempt 5"]);
    h.take(1);
    h.take_outbound();
    // The same character's answer for an older session (a takeover's leftover): ignored.
    h.handle(Inbound::SaveDone {
        character: CharacterId::new(1),
        session: SessionId::new(99),
        version: 4,
        result: Ok(Saved::Stored(4)),
    });
    assert!(h.take(1).is_empty());
    let p = h.shard.world().players().next().unwrap().1;
    assert!(p.is_holding());
    assert_eq!(p.save().answered, 3, "not even its save state");
}

#[test]
fn a_failed_handler_holds_nothing_and_sends_no_save() {
    let mut h = entered();
    h.send(1, &["attempt-boom"]);
    h.take(1);
    assert!(saves(&h.take_outbound()).is_empty());
    assert!(!h.shard.world().players().next().unwrap().1.is_holding());
}

/// Council P7B U2: from the first held packet to the end of the message, what is sent to the player (by the action
/// itself and by the subscribers of its events) waits with the answer; the map's other players see theirs at once.
#[test]
fn what_a_held_action_causes_for_the_player_waits_with_its_answer() {
    let mut h = entered();
    h.enter(2, TOWN, cell(1, 0));
    h.take(1);
    h.take(2);
    h.take_outbound();
    h.send(1, &["attempt-caused"]);
    assert!(h.take(1).is_empty(), "nothing before the save is stored");
    assert_eq!(h.take(2), ["the map sees the change"], "the others at once");
    let version = saves(&h.take_outbound())[0].1;
    // A later message's refusal goes out at once.
    h.send(1, &["attempt 5"]);
    assert_eq!(h.take(1), ["busy"]);
    answer(&mut h, 1, version, Ok(Saved::Stored(version)));
    assert_eq!(
        h.take(1),
        ["msg 0 done", "sent after the hold", "caused", "the map sees the change"]
    );
}

//! Output: audiences, one encoding per codepage, the flush order and the per-step limit.

use crate::support::{CHANNEL, lines, player};
use content::CellPos;
use ids::MapId;
use proto::Codepage;
use world::{Audience, GameTime, OUTPUT_LIMIT, PlayerKey, SessionId, World};

/// Three players on the town (Polish, Russian, English clients) and one on the field.
fn world() -> (World, [PlayerKey; 4], world::MapInstanceId) {
    let mut world = World::new();
    let codepages = [
        Codepage::Windows1250,
        Codepage::Windows1251,
        Codepage::Windows1252,
        Codepage::Windows1252,
    ];
    let keys = core::array::from_fn(|i| {
        world
            .insert_player(player(u64::try_from(i).unwrap() + 1, codepages[i]))
            .unwrap()
    });
    let (town, _) = world.open_base_instance(CHANNEL, MapId::new(1), GameTime::ZERO);
    let (field, _) = world.open_base_instance(CHANNEL, MapId::new(2), GameTime::ZERO);
    for key in &keys[..3] {
        world.attach(*key, town, CellPos::new(1, 1)).unwrap();
    }
    world.attach(keys[3], field, CellPos::new(1, 1)).unwrap();
    (world, keys, town)
}

/// What each session got, decoded in its own codepage, by session number.
fn flushed(world: &mut World) -> Vec<(u64, Vec<String>, bool)> {
    let mut out = Vec::new();
    let codepage = |session: SessionId| match session.get() {
        1 => Codepage::Windows1250,
        2 => Codepage::Windows1251,
        _ => Codepage::Windows1252,
    };
    world.flush(&mut |f| out.push((f.session.get(), lines(f.bytes, codepage(f.session)), f.overflowed)));
    out
}

#[test]
fn a_map_broadcast_reaches_the_map_in_arrival_order_and_nobody_else() {
    let (mut world, keys, town) = world();
    world.broadcast(Audience::Map(town), "mv 1 1 2 3 11");
    world.broadcast(Audience::MapExcept(town, keys[1]), "say 1 1 0 hi");
    let got = flushed(&mut world);
    assert_eq!(
        got,
        [
            (1, vec!["mv 1 1 2 3 11".to_owned(), "say 1 1 0 hi".to_owned()], false),
            (2, vec!["mv 1 1 2 3 11".to_owned()], false),
            (3, vec!["mv 1 1 2 3 11".to_owned(), "say 1 1 0 hi".to_owned()], false),
        ]
    );
    assert!(!world.has_output());
    assert!(flushed(&mut world).is_empty(), "a flush empties the buffers");
}

#[test]
fn non_ascii_text_is_written_in_each_recipients_codepage() {
    let (mut world, _, _) = world();
    // `ł` exists in Windows-1250 only, `ж` in Windows-1251 only; each becomes `?` elsewhere.
    world.broadcast(Audience::Shard, "say łж");
    let got = flushed(&mut world);
    let texts: Vec<(u64, &str)> = got.iter().map(|(s, lines, _)| (*s, lines[0].as_str())).collect();
    assert_eq!(texts, [(1, "say ł?"), (2, "say ?ж"), (3, "say ??"), (4, "say ??")]);
}

#[test]
fn sessions_are_flushed_in_the_order_they_first_got_output() {
    let (mut world, keys, _) = world();
    world.send(keys[2], "a");
    world.send(keys[0], "b");
    world.send(keys[2], "c");
    let order: Vec<u64> = flushed(&mut world).iter().map(|(s, _, _)| *s).collect();
    assert_eq!(order, [3, 1]);
}

#[test]
fn a_player_that_left_in_the_step_is_not_flushed() {
    let (mut world, keys, _) = world();
    world.send(keys[0], "a");
    world.send(keys[1], "b");
    world.remove_player(keys[0], GameTime::ZERO).unwrap();
    let sessions: Vec<u64> = flushed(&mut world).iter().map(|(s, _, _)| *s).collect();
    assert_eq!(sessions, [2]);
}

#[test]
fn a_session_that_reaches_the_limit_in_one_step_is_marked_and_cut_off() {
    let (mut world, keys, _) = world();
    let big = "x".repeat(OUTPUT_LIMIT / 4);
    for _ in 0..5 {
        world.send(keys[0], &big);
    }
    let mut seen = Vec::new();
    world.flush(&mut |f| seen.push((f.session.get(), f.bytes.len(), f.overflowed)));
    assert_eq!(seen.len(), 1);
    let (session, len, overflowed) = seen[0];
    assert_eq!(session, 1);
    assert!(overflowed);
    assert!(len <= OUTPUT_LIMIT, "{len}");
    // The next step starts clean.
    world.send(keys[0], "a");
    assert_eq!(flushed(&mut world), [(1, vec!["a".to_owned()], false)]);
}

#[test]
fn a_broadcast_to_a_dropped_or_empty_instance_sends_nothing() {
    let (mut world, keys, town) = world();
    for key in &keys[..3] {
        world.detach(*key, GameTime::ZERO).unwrap();
    }
    world.broadcast(Audience::Map(town), "x");
    assert!(!world.has_output());
}

#[test]
fn a_non_ascii_broadcast_reaches_its_audience_in_arrival_order_whatever_the_codepages() {
    // Arrival order English, Russian, Polish: the reverse of the codepages' own order.
    let mut world = World::new();
    let codepages = [Codepage::Windows1252, Codepage::Windows1251, Codepage::Windows1250];
    let keys: Vec<PlayerKey> = (0..3)
        .map(|i| {
            world
                .insert_player(player(u64::try_from(i).unwrap() + 1, codepages[i]))
                .unwrap()
        })
        .collect();
    let (town, _) = world.open_base_instance(CHANNEL, MapId::new(1), GameTime::ZERO);
    for key in &keys {
        world.attach(*key, town, CellPos::new(1, 1)).unwrap();
    }
    world.broadcast(Audience::Map(town), "say łж");
    let mut order = Vec::new();
    world.flush(&mut |f| order.push(f.session.get()));
    assert_eq!(order, [1, 2, 3], "the flush follows the audience, not the codepages");
}

#[test]
fn output_taken_back_by_a_rollback_leaves_each_buffer_as_it_was() {
    let (mut world, keys, town) = world();
    world.send(keys[0], "kept");
    world.stage_output();
    world.send(keys[0], "dropped");
    world.broadcast(Audience::Map(town), "dropped too");
    world.rollback_output();
    world.stage_output();
    world.send(keys[2], "committed");
    world.commit_output();
    let got = flushed(&mut world);
    assert_eq!(
        got,
        [
            (1, vec!["kept".to_owned()], false),
            (3, vec!["committed".to_owned()], false)
        ]
    );
}

/// A crowded map join can grow a buffer far past [`world::OUTPUT_KEEP`]; a session that then goes quiet (keep-alives
/// only, no output) must not keep that capacity.
#[test]
fn a_buffer_grown_by_a_burst_shrinks_once_its_session_goes_quiet() {
    let (mut world, keys, _) = world();
    let big = "x".repeat(OUTPUT_LIMIT / 8);
    // The world's own scratch (one encoding of a packet) keeps a burst's size: warmed on another session first.
    world.send(keys[3], &big);
    flushed(&mut world);
    flushed(&mut world);
    let baseline = world.heap_bytes();
    world.send(keys[0], &big);
    flushed(&mut world);
    assert!(
        world.heap_bytes() > baseline + OUTPUT_LIMIT / 8,
        "the burst's capacity is kept for the next step"
    );
    // A busy step keeps it; the first step without output gives it back.
    world.send(keys[0], &big);
    flushed(&mut world);
    assert!(world.heap_bytes() > baseline + OUTPUT_LIMIT / 8);
    flushed(&mut world);
    assert!(
        world.heap_bytes() <= baseline + world::OUTPUT_KEEP + 64,
        "{} > {baseline} + keep",
        world.heap_bytes()
    );
}

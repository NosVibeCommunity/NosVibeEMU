//! Output: audiences, one encoding per codepage, the flush order and the per-step limit.

use crate::support::{CHANNEL, content, lines, player};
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
    world.broadcast(&content(), Audience::Map(town), "mv 1 1 2 3 11");
    world.broadcast(&content(), Audience::MapExcept(town, keys[1]), "say 1 1 0 hi");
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
    world.broadcast(&content(), Audience::Shard, "say łж");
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
    world.broadcast(&content(), Audience::Map(town), "x");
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
    world.broadcast(&content(), Audience::Map(town), "say łж");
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
    world.broadcast(&content(), Audience::Map(town), "dropped too");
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

/// After a burst grew many buffers, a quiet step must not shrink them all at once: idle and quiet buffers share one
/// budget of [`world::OUTPUT_SHRINKS_PER_FLUSH`] shrinks per flush, and the rest shrink in the next flushes.
#[test]
fn grown_buffers_shrink_a_few_per_flush_idle_and_quiet_alike() {
    const PLAYERS: usize = 40;
    let mut world = World::new();
    let (town, _) = world.open_base_instance(CHANNEL, MapId::new(1), GameTime::ZERO);
    let keys: Vec<PlayerKey> = (1..=PLAYERS as u64)
        .map(|n| {
            let key = world.insert_player(player(n, Codepage::Windows1252)).unwrap();
            world.attach(key, town, CellPos::new(1, 1)).unwrap();
            key
        })
        .collect();
    let big = "x".repeat(OUTPUT_LIMIT / 8);
    world.broadcast(&content(), Audience::Map(town), &big);
    flushed(&mut world);
    // Grown, and listed (a busy step keeps the capacity).
    world.broadcast(&content(), Audience::Map(town), &big);
    flushed(&mut world);
    let grown = |world: &World| world.heap_bytes();
    let per_buffer = OUTPUT_LIMIT / 8 - world::OUTPUT_KEEP;
    let mut before = grown(&world);
    // Half the players send a little (quiet), half nothing (idle): together at most the budget shrinks per flush.
    let mut flushes = 0;
    loop {
        for key in keys.iter().step_by(2) {
            world.send(*key, "q");
        }
        flushed(&mut world);
        flushes += 1;
        let after = grown(&world);
        let shrunk = before.saturating_sub(after) / per_buffer;
        assert!(
            shrunk <= world::OUTPUT_SHRINKS_PER_FLUSH,
            "flush {flushes} shrank {shrunk} buffers"
        );
        if after == before && flushes > 1 {
            break;
        }
        before = after;
        assert!(flushes < 100, "the buffers never shrink");
    }
    assert_eq!(flushes - 1, PLAYERS.div_ceil(world::OUTPUT_SHRINKS_PER_FLUSH));
}

/// Linked maps (`visibility.md` §1): a map broadcast on the town's base instance also reaches the base instance of
/// its linked map on the same channel, and the other way round; not another channel's, not a staging instance's. An
/// instance audience stays on its instance. The link is the content's, read at each broadcast: content without it
/// links nothing.
#[test]
fn a_map_broadcast_reaches_the_linked_maps_base_instance_on_the_same_channel() {
    let mut world = World::new();
    let linked = content();
    let (town_map, twin_map) = (MapId::new(1), MapId::new(5));
    let other_channel = ids::ChannelId::new(2);
    let keys: [PlayerKey; 4] = core::array::from_fn(|i| {
        world
            .insert_player(player(u64::try_from(i).unwrap() + 1, Codepage::Windows1252))
            .unwrap()
    });
    let (town, _) = world.open_base_instance(CHANNEL, town_map, GameTime::ZERO);
    let (twin, _) = world.open_base_instance(CHANNEL, twin_map, GameTime::ZERO);
    let (far_twin, _) = world.open_base_instance(other_channel, twin_map, GameTime::ZERO);
    let staging = world.open_instance(CHANNEL, town_map, GameTime::ZERO);
    for (key, instance) in keys.iter().zip([town, twin, far_twin, staging]) {
        world.attach(*key, instance, CellPos::new(1, 1)).unwrap();
    }
    assert_eq!(world.linked_instance(&linked, town), Some(twin));
    assert_eq!(world.linked_instance(&linked, twin), Some(town));
    assert_eq!(
        world.linked_instance(&linked, staging),
        None,
        "only base instances are linked"
    );

    world.broadcast(&linked, Audience::Map(town), "mv 1 1 2 3 11");
    world.broadcast(&linked, Audience::MapExcept(twin, keys[1]), "rest 1 2 1");
    world.broadcast(&linked, Audience::Map(staging), "dir 1 4 3");
    world.broadcast(&linked, Audience::Instance(town), "cl 1 1 0");
    world.broadcast(&linked, Audience::InstanceExcept(twin, keys[1]), "nobody");
    let got = flushed(&mut world);
    assert_eq!(
        got,
        [
            (
                1,
                vec![
                    "mv 1 1 2 3 11".to_owned(),
                    "rest 1 2 1".to_owned(),
                    "cl 1 1 0".to_owned()
                ],
                false
            ),
            (2, vec!["mv 1 1 2 3 11".to_owned()], false),
            (4, vec!["dir 1 4 3".to_owned()], false),
        ]
    );

    // Content where the town has no twin (a reload that removed the link): nothing crosses any more.
    let unlinked = content::ContentBuilder::new(content::testing::world_doc(1, (1, 1)))
        .grid(1, content::Grid::from_text("...\n...\n...").unwrap())
        .map(content::MapDoc {
            flags: vec![content::MapFlag::Base],
            ..content::MapDoc::new(1, 1, 1)
        })
        .build()
        .unwrap();
    assert_eq!(world.linked_instance(&unlinked, town), None);
    world.broadcast(&unlinked, Audience::Map(town), "mv 1 1 2 4 11");
    assert_eq!(flushed(&mut world), [(1, vec!["mv 1 1 2 4 11".to_owned()], false)]);
}

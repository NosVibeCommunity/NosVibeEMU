//! The recorder at the inbox, its file format, and the replay (`docs/spec/toolkit/recorder.md`).

use crate::support::{CHANNEL, DUNGEON, FIELD, Harness, TOWN, cell, content, record, registry};
use content::Content;
use ids::{CharacterId, MapId};
use shard::record::{
    Event, FORMAT_VERSION, FormatErrorKind, MAGIC, RecordError, Recording, ReplayError, SnapshotError, TimerState,
    replay,
};
use shard::{CommandCaller, Inbound};
use std::sync::Arc;
use world::{GameTime, Role, SessionId};

/// Answers every save the shard asked for, as a host's worker would, at the harness's time.
fn answer_saves(h: &mut Harness) {
    let saves: Vec<(CharacterId, world::SessionId, u64)> = h
        .take_outbound()
        .into_iter()
        .filter_map(|message| match message {
            shard::Outbound::Save {
                character,
                session,
                version,
                ..
            } => Some((character, session, version)),
            _ => None,
        })
        .collect();
    for (character, session, version) in saves {
        h.handle(Inbound::SaveDone {
            character,
            session,
            version,
            result: Ok(shard::Saved::Stored(version)),
        });
    }
}

/// A busy minute: entries on several maps, walks, map changes to random cells (the generator), a system timer, a
/// command, a fault that drops an instance, saves and their answers, periodic saves, a wind-down and exits.
fn busy(h: &mut Harness) {
    h.enter(1, TOWN, cell(2, 3));
    h.enter(2, TOWN, cell(2, 3));
    h.send(1, &["walk 3 3", "later 40"]);
    h.send(2, &["go 2"]);
    answer_saves(h);
    h.advance_to(50);
    h.enter(3, FIELD, cell(0, 0));
    h.send(3, &["walk 1 0", "boom"]);
    answer_saves(h);
    let _ = h.command("players.count", "", CommandCaller::Operator);
    h.send(1, &["go 6", "unknown-header 1"]);
    h.advance_to(400_000);
    answer_saves(h);
    h.exit(2);
    h.advance_to(800_000);
    answer_saves(h);
}

fn stop(h: &mut Harness) -> Recording {
    h.shard.stop_recording().expect("a recording runs")
}

#[test]
fn a_recording_from_the_start_replays_to_the_same_output() {
    let mut h = Harness::standard();
    h.shard.start_recording().unwrap();
    busy(&mut h);
    let recording = stop(&mut h);
    assert!(!recording.truncated);
    assert!(recording.snapshot.players.is_empty());
    let outputs = recording
        .events
        .iter()
        .filter(|event| matches!(event, Event::Output { .. }))
        .count();
    assert!(outputs > 20, "{outputs} packets recorded");
    assert!(recording.events.iter().any(|e| matches!(e, Event::Timers { .. })));
    let replayed = replay(&recording, content(), registry()).unwrap();
    assert_eq!(replayed.events, recording.events.len());
    assert_eq!(replayed.packets, outputs);
}

#[test]
fn a_recording_started_mid_life_restores_players_timers_and_the_generator() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(2, 3));
    h.enter(2, FIELD, cell(0, 0));
    h.enter(3, TOWN, cell(2, 3));
    h.send(1, &["walk 3 3"]);
    h.send(3, &["go 2"]); // FIELD: 2 and 3 share it now, the town keeps 1.
    h.exit(2);
    answer_saves(&mut h);
    h.advance_to(1_000);
    h.shard.start_recording().unwrap();
    let recording_start = h.shard.now();
    // A random cell (the restored generator), the periodic saves (the restored timers), then the town emptied and
    // wound down.
    h.send(1, &["go 2"]);
    h.send(3, &["walk 1 0"]);
    h.advance_to(400_000);
    answer_saves(&mut h);
    h.exit(1);
    h.advance_to(900_000);
    let recording = stop(&mut h);

    let snapshot = &recording.snapshot;
    assert_eq!(snapshot.now, recording_start);
    assert_eq!(snapshot.players.len(), 2);
    assert_eq!(snapshot.instances.len(), 2, "the town and the field");
    assert!(
        snapshot.timers.iter().any(|t| matches!(t, TimerState::Save { .. })),
        "{:?}",
        snapshot.timers
    );
    let replayed = replay(&recording, content(), registry()).unwrap();
    assert!(replayed.packets > 5);
}

#[test]
fn the_file_reads_back_as_written() {
    let mut h = Harness::standard();
    // A name and arguments with every character the format escapes.
    let mut odd = record(9, TOWN, cell(2, 3));
    odd.name = "Zoë \\ back\tslash\nline".into();
    h.enter_as(9, Role::GameMaster, odd);
    h.shard.start_recording().unwrap();
    h.send(9, &["walk 3 3", "say  two  spaces \\ and ünicode", ""]);
    h.handle(Inbound::Command {
        id: shard::CommandId(4),
        name: "players.count".into(),
        args: "a=1 b=two words\ntext=more\r\u{1}".into(),
        caller: CommandCaller::Session(SessionId::new(9)),
    });
    // A player of another shard, by its role (council R1-2).
    h.handle(Inbound::Command {
        id: shard::CommandId(5),
        name: "players.count".into(),
        args: "".into(),
        caller: CommandCaller::OnBehalf(Role::TrialGameMaster),
    });
    h.advance_to(10);
    h.exit(9);
    let recording = stop(&mut h);
    let text = recording.to_text();
    assert!(text.contains(" caller=on_behalf:trial-gm "), "{text}");
    assert!(text.starts_with(&format!("{MAGIC} {FORMAT_VERSION}\n")), "{text}");
    assert!(text.ends_with("end truncated=0\n"));
    let read = Recording::from_text(&text).unwrap();
    assert_eq!(read, recording);
    assert_eq!(read.to_text(), text);
    replay(&read, content(), registry()).unwrap();
}

#[test]
fn a_changed_packet_line_diverges_at_the_first_output_it_changes() {
    let mut h = Harness::standard();
    h.shard.start_recording().unwrap();
    h.enter(1, TOWN, cell(2, 3));
    h.enter(2, TOWN, cell(2, 3));
    h.send(1, &["walk 3 3"]);
    let recording = stop(&mut h);
    // Edited in the file, as an agent cuts a recording down into a test.
    let text = recording.to_text();
    assert!(text.contains("\n| walk 3 3\n"), "{text}");
    let edited = Recording::from_text(&text.replace("| walk 3 3\n", "| walk 4 3\n")).unwrap();
    let message = edited
        .events
        .iter()
        .position(|event| matches!(event, Event::Message { lines, .. } if !lines.is_empty()))
        .unwrap();
    let Err(ReplayError::Diverged(divergence)) = replay(&edited, content(), registry()) else {
        panic!("the changed walk must diverge")
    };
    // The message is replayed as edited; the first difference is what the other player is told.
    assert!(divergence.index > message, "{divergence}");
    assert_eq!(divergence.expected.as_deref(), Some("> 2 mv 1 3 3"));
    assert_eq!(divergence.found.as_deref(), Some("> 2 mv 1 4 3"));
}

#[test]
fn an_output_the_replay_does_not_send_is_reported() {
    let mut h = Harness::standard();
    h.shard.start_recording().unwrap();
    h.enter(1, TOWN, cell(2, 3));
    h.enter(2, TOWN, cell(2, 3));
    h.send(1, &["walk 3 3"]);
    let mut recording = stop(&mut h);
    let index = recording
        .events
        .iter()
        .rposition(|event| matches!(event, Event::Output { .. }))
        .unwrap();
    recording.events[index] = Event::Output {
        session: SessionId::new(2),
        line: "mv 1 9 9".into(),
    };
    let Err(ReplayError::Diverged(divergence)) = replay(&recording, content(), registry()) else {
        panic!()
    };
    assert_eq!(divergence.index, index);
    assert_eq!(divergence.expected.as_deref(), Some("> 2 mv 1 9 9"));
    assert_eq!(divergence.found.as_deref(), Some("> 2 mv 1 3 3"));
}

#[test]
fn a_recording_is_refused_when_its_state_cannot_be_captured() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(2, 3));
    // A system timer holds a handler no file can name.
    h.send(1, &["later 30"]);
    assert_eq!(
        h.shard.start_recording(),
        Err(RecordError::Snapshot(SnapshotError::SystemTimers(1)))
    );
    h.advance_to(40);
    // Output not flushed yet: the host flushes first.
    h.shard.handle(
        Inbound::Packets {
            session: SessionId::new(1),
        },
        GameTime::from_millis(40),
        &mut shard::NoPackets,
    );
    h.shard.handle(
        Inbound::Enter {
            session: SessionId::new(2),
            account: ids::AccountId::new(2),
            role: Role::Player,
            character: record(2, TOWN, cell(2, 3)),
            save_floor: 0,
            channel: CHANNEL,
            region: proto::Region::English,
        },
        GameTime::from_millis(40),
        &mut shard::NoPackets,
    );
    assert_eq!(
        h.shard.start_recording(),
        Err(RecordError::Snapshot(SnapshotError::OutputPending))
    );
    h.advance_to(40);
    h.shard.start_recording().unwrap();
    assert_eq!(h.shard.start_recording(), Err(RecordError::AlreadyRecording));
}

#[test]
fn a_recording_stops_growing_at_its_limit_and_its_prefix_replays() {
    let mut h = Harness::standard();
    // Room for the list's first 16 slots and what their events own, not for the 32 it would double to: it grows to
    // the slots the rest of the limit holds instead, and stops there.
    let limit = 24 * size_of::<Event>();
    h.shard.start_recording_with_limit(limit).unwrap();
    busy(&mut h);
    assert!(h.shard.recording_bytes().unwrap() <= limit);
    let recording = stop(&mut h);
    assert!(recording.truncated);
    assert!(
        (17..24).contains(&recording.events.len()),
        "{} events",
        recording.events.len()
    );
    let text = recording.to_text();
    assert!(text.ends_with("end truncated=1\n"));
    replay(&recording, content(), registry()).unwrap();
}

#[test]
fn a_fault_and_its_evacuation_replay() {
    let mut h = Harness::new(crate::support::content_with_safe(MapId::new(3)), registry(), 11);
    h.enter(1, FIELD, cell(0, 0));
    h.shard.start_recording().unwrap();
    h.enter(2, FIELD, cell(0, 0));
    h.send(1, &["boom"]);
    // The dungeon's join breaks: a second fault, on the dungeon's fresh instance.
    h.send(2, &[&format!("go {}", DUNGEON.get())]);
    let recording = stop(&mut h);
    assert!(
        recording
            .events
            .iter()
            .any(|event| matches!(event, Event::Outbound(text) if text.starts_with("Fault"))),
        "{}",
        recording.to_text()
    );
    replay(&recording, crate::support::content_with_safe(MapId::new(3)), registry()).unwrap();
}

#[test]
fn other_content_is_refused() {
    let mut h = Harness::standard();
    h.shard.start_recording().unwrap();
    h.enter(1, TOWN, cell(2, 3));
    let recording = stop(&mut h);
    let other: Arc<Content> = Arc::new(
        content::load(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../synthetic-content"
        )))
        .unwrap(),
    );
    assert!(matches!(
        replay(&recording, other, registry()),
        Err(ReplayError::Content { .. })
    ));
}

/// Content of the same size (the same maps, portals and grid bytes) with another definition is refused too: the
/// stamp carries a digest of every definition.
#[test]
fn content_of_the_same_size_with_other_definitions_is_refused() {
    let mut h = Harness::standard();
    h.shard.start_recording().unwrap();
    h.enter(1, TOWN, cell(2, 3));
    let recording = stop(&mut h);
    let other = crate::support::content_with_safe(DUNGEON);
    assert_eq!(other.grid_bytes(), content().grid_bytes());
    assert_eq!(other.maps().len(), content().maps().len());
    assert!(matches!(
        replay(&recording, other, registry()),
        Err(ReplayError::Content { .. })
    ));
    replay(&recording, content(), registry()).unwrap();
}

#[test]
fn a_damaged_file_names_its_line() {
    let mut h = Harness::standard();
    h.shard.start_recording().unwrap();
    h.enter(1, TOWN, cell(2, 3));
    let text = stop(&mut h).to_text();

    let error = Recording::from_text("hello\n").unwrap_err();
    assert_eq!((error.line, error.kind), (1, FormatErrorKind::NotARecording));
    let first = format!("{MAGIC} {FORMAT_VERSION}\n");
    let error = Recording::from_text(&text.replacen(&first, &format!("{MAGIC} 2\n"), 1)).unwrap_err();
    assert_eq!((error.line, error.kind), (1, FormatErrorKind::Version(2)));
    let error = Recording::from_text(&text.replacen("seed=", "sead=", 1)).unwrap_err();
    assert_eq!((error.line, error.kind), (3, FormatErrorKind::Missing("seed")));
    let cut = &text[..text.len() - "end truncated=0\n".len()];
    assert_eq!(Recording::from_text(cut).unwrap_err().kind, FormatErrorKind::Unfinished);
    let bad = text.replacen("\n@", "\n@x", 1);
    assert_eq!(
        Recording::from_text(&bad).unwrap_err().kind,
        FormatErrorKind::BadValue("@")
    );
    // The file ends at its `end` line: anything after it (an event pasted below, a second recording, even an empty
    // line) is refused with the first such line, not dropped (council K14).
    let end = text.lines().count();
    for (after, line) in [("@1 exit session=1\n", end + 1), ("\n\nflush\n", end + 1)] {
        let error = Recording::from_text(&format!("{text}{after}")).unwrap_err();
        assert_eq!((error.line, error.kind), (line, FormatErrorKind::AfterEnd), "{after:?}");
    }
    let twice = Recording::from_text(&format!("{text}{text}")).unwrap_err();
    assert_eq!((twice.line, twice.kind), (end + 1, FormatErrorKind::AfterEnd));
    assert!(twice.to_string().contains(&format!("line {}", end + 1)), "{twice}");
}

/// The recorded shard of `registry()` sends nothing for `quiet` (no system takes the header). Another build's
/// systems, which send a packet or ask the host for a save there, must diverge at that boundary: every flush and every
/// take is recorded, the empty ones too, so nothing new can slip past a boundary the recorded shard left empty, even
/// when no later flush or take comes (council K3).
#[test]
fn output_or_a_message_at_an_empty_recorded_boundary_diverges() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(2, 3));
    h.shard.start_recording().unwrap();
    h.send(1, &["quiet"]);
    let recording = stop(&mut h);
    assert_eq!(
        recording.events.iter().skip(1).collect::<Vec<_>>(),
        [&Event::Flush, &Event::Take],
        "the message, then an empty flush and an empty take"
    );
    replay(&recording, content(), registry()).unwrap();
    let text = recording.to_text();
    assert!(text.contains("\nflush\ntake\nend "), "{text}");
    assert_eq!(Recording::from_text(&text).unwrap(), recording);

    let later_build = |system: fn(&mut game_api::Registrar<'_>)| {
        let mut builder = game_api::RegistryBuilder::new();
        builder.add("probe", crate::support::probe).add("later", system);
        Arc::new(builder.build().unwrap())
    };
    let chatty = later_build(|r| {
        r.packet("quiet", |ctx, player, _| {
            ctx.send_text(player, "noise");
            Ok(())
        });
    });
    let Err(ReplayError::Diverged(divergence)) = replay(&recording, content(), chatty) else {
        panic!("a packet where none was sent must diverge")
    };
    assert_eq!(divergence.index, 2, "{divergence}");
    assert_eq!(
        (divergence.expected.as_deref(), divergence.found.as_deref()),
        (Some("take"), Some("> 1 noise"))
    );
    let disconnecting = later_build(|r| {
        r.packet("quiet", |ctx, player, _| {
            ctx.request(game_api::Request::Disconnect {
                player,
                reason: game_api::DisconnectReason::Duplicate,
            });
            Ok(())
        });
    });
    let Err(ReplayError::Diverged(divergence)) = replay(&recording, content(), disconnecting) else {
        panic!("a message to the host where none was asked must diverge")
    };
    assert_eq!(divergence.index, 3, "{divergence}");
    assert_eq!(divergence.expected, None, "{divergence}");
    assert!(
        divergence
            .found
            .as_deref()
            .is_some_and(|found| found.starts_with("< Disconnect")),
        "{divergence}"
    );
}

/// Y8: what an entry carries (its items, their lines and its pending events) and a grant's runs count towards the
/// recording's limit: a recording of a character entering with a large inventory reaches it.
#[test]
fn an_entrys_items_and_a_grants_runs_count_towards_the_limit() {
    use world::items::{IdRun, ItemEvent, ItemEventKind, ItemInstance, ItemPlace, ItemsSnapshot, PendingEvent};
    let mut h = Harness::standard();
    h.shard.start_recording().unwrap();
    let before = h.shard.recording_bytes().unwrap();
    let mut character = record(5, TOWN, cell(1, 1));
    let items: Vec<(ItemPlace, ItemInstance)> = (0..48)
        .map(|slot| {
            (
                ItemPlace::Pocket(ids::Pocket::Main, slot),
                ItemInstance::new(
                    ids::ItemInstanceId::new(u64::from(slot) + 1),
                    ids::ItemVnum::new(2024),
                    1,
                ),
            )
        })
        .collect();
    let events: Vec<PendingEvent> = (0..32)
        .map(|n| PendingEvent {
            event: ItemEvent {
                at: GameTime::ZERO,
                kind: ItemEventKind::Created,
                item: Some(ids::ItemInstanceId::new(n + 1)),
                vnum: ids::ItemVnum::new(2024),
                amount: 1,
                source: "x".repeat(100).into(),
                detail: None,
            },
            key: None,
        })
        .collect();
    character.items = Box::new(ItemsSnapshot {
        items,
        events,
        ..ItemsSnapshot::default()
    });
    let carried = size_of::<ItemsSnapshot>() + character.items.heap_bytes();
    h.enter_as(5, Role::Player, character);
    let entered = h.shard.recording_bytes().unwrap();
    assert!(entered - before >= carried, "{entered} - {before} < {carried}");
    let runs = vec![IdRun { first: 1, count: 1 }; 64].into_boxed_slice();
    let granted = size_of_val(&*runs);
    h.handle(Inbound::ItemIds { runs });
    assert!(h.shard.recording_bytes().unwrap() - entered >= granted);
}

/// A recording of format 12's first writer (batch A of phase 6, released) reads: the companion fields task 6.4 added
/// (`free_mates`, a player's `mate_limits`, `auto_revive`, `team_delay`, `companions`, an entry's `mate_limits`,
/// `auto_revive`, `companions`) are absent from it and read as none, and a new character's limits and options.
#[test]
fn a_recording_of_format_12s_first_writer_reads() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(2, 3));
    h.enter(2, FIELD, cell(0, 0));
    answer_saves(&mut h);
    h.advance_to(1_000);
    h.shard.start_recording().unwrap();
    h.enter(3, TOWN, cell(2, 3));
    h.send(1, &["walk 3 3"]);
    h.advance_to(2_000);
    let recording = stop(&mut h);
    assert!(!recording.snapshot.players.is_empty() && !recording.snapshot.instances.is_empty());
    let text = recording.to_text();
    // What the first writer did not write.
    let first: String = text
        .lines()
        .map(|line| {
            line.split(' ')
                .filter(|word| {
                    ![
                        "free_mates=",
                        "mate_limits=",
                        "auto_revive=",
                        "team_delay=",
                        "companions=",
                    ]
                    .iter()
                    .any(|field| word.starts_with(field))
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .map(|line| line + "\n")
        .collect();
    assert_ne!(first, text);
    assert!(first.contains("\ninstance ") && first.contains("\nplayer ") && first.contains(" enter "));
    let read = Recording::from_text(&first).unwrap();
    assert_eq!(read, recording);
    replay(&read, content(), registry()).unwrap();
}

/// Format 13: a held answer (sent, its save failed: delayed), its retry timer, the gold events waiting, and every
/// `save_done` result read back as written; the replay releases the answer as the recorded shard did.
#[test]
fn a_held_answer_its_retry_and_the_gold_log_are_recorded_and_replay() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(2, 3));
    h.send(1, &["attempt 5"]);
    let version = |h: &mut Harness| {
        h.take_outbound()
            .iter()
            .find_map(|m| match m {
                shard::Outbound::Save { version, .. } => Some(*version),
                _ => None,
            })
            .unwrap()
    };
    let first = version(&mut h);
    h.handle(Inbound::SaveDone {
        character: CharacterId::new(1),
        session: SessionId::new(1),
        version: first,
        result: Err(shard::SaveFailed),
    });
    h.shard.start_recording().unwrap();
    h.send(1, &["walk 3 3", "go 2"]);
    let second = version(&mut h);
    h.handle(Inbound::SaveDone {
        character: CharacterId::new(1),
        session: SessionId::new(1),
        version: second,
        result: Ok(shard::Saved::Superseded),
    });
    h.advance_to(shard::DURABLE_RETRY_MS);
    let third = version(&mut h);
    h.handle(Inbound::SaveDone {
        character: CharacterId::new(1),
        session: SessionId::new(1),
        version: third,
        result: Ok(shard::Saved::Stored(third)),
    });
    assert!(h.take(1).iter().any(|line| line == "msg 0 done"));
    let recording = stop(&mut h);
    let player = &recording.snapshot.players[0];
    assert_eq!(player.held.as_ref().and_then(world::HeldAnswer::version), Some(first));
    assert!(player.held.as_ref().is_some_and(world::HeldAnswer::is_delayed));
    assert_eq!(player.progress.gold_events().len(), 1);
    assert!(
        recording
            .snapshot
            .timers
            .iter()
            .any(|t| matches!(t, TimerState::DurableRetry { .. }))
    );
    let text = recording.to_text();
    for word in [
        "gold_event key=",
        "timer durable_retry",
        "result=superseded",
        "result=stored:",
    ] {
        assert!(text.contains(word), "{word}: {text}");
    }
    let read = Recording::from_text(&text).unwrap();
    assert_eq!(read, recording);
    replay(&read, content(), registry()).unwrap();
}

/// Format 14: the realm's answers (delivered text with every audience, an operation reserved and refused) are recorded,
/// read back as written and replay; a joint save's answers too.
#[test]
fn the_realms_answers_and_a_joint_save_are_recorded_and_replay() {
    use game_api::realm::{Deliver, RealmAnswer, RealmAnswerKind, RealmOp, RealmOpId, RealmWrite, Refusal};
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(2, 3));
    h.enter(2, TOWN, cell(2, 3));
    answer_saves(&mut h);
    h.shard.start_recording().unwrap();
    for to in [
        Deliver::All,
        Deliver::AllExcept(CharacterId::new(1)),
        Deliver::Channel(CHANNEL),
        Deliver::Characters([CharacterId::new(2)].into()),
    ] {
        h.handle(Inbound::Realm(RealmAnswer::Deliver {
            to,
            text: "msg 5 a shout, with % and spaces".into(),
        }));
    }
    h.send(1, &["joint 2"]);
    let joint: Vec<(CharacterId, SessionId, u64)> = h
        .take_outbound()
        .into_iter()
        .filter_map(|message| match message {
            shard::Outbound::SaveJoint { saves, .. } => Some(saves),
            _ => None,
        })
        .flat_map(|saves| saves.into_iter().map(|p| (p.character, p.session, p.version)))
        .collect();
    assert_eq!(joint.len(), 2);
    for (character, session, version) in joint {
        h.handle(Inbound::SaveDone {
            character,
            session,
            version,
            result: Ok(shard::Saved::Stored(version)),
        });
    }
    h.handle(Inbound::Realm(RealmAnswer::Reserved {
        character: CharacterId::new(1),
        op_id: RealmOpId(7),
        op: RealmOp::Probe {
            key: 3,
            write: RealmWrite::None,
        },
    }));
    h.handle(Inbound::Realm(RealmAnswer::Refused {
        character: CharacterId::new(2),
        kind: RealmAnswerKind::Probe,
        why: Refusal::Busy,
    }));
    assert_eq!(h.take(2).last().map(String::as_str), Some("refused Busy"));
    let recording = stop(&mut h);
    let text = recording.to_text();
    assert_eq!(text.matches(" realm ").count(), 6, "{text}");
    let read = Recording::from_text(&text).unwrap();
    assert_eq!(read, recording);
    assert_eq!(read.to_text(), text);
    replay(&read, content(), registry()).unwrap();
}

/// Review R1-15: a recording started mid-session keeps the number of the last joint save (the next one follows it) and
/// each player's social cache (blacklist, last speaker): the file reads back as written, and the replay shows the same
/// cache.
#[test]
fn a_recording_keeps_the_joint_saves_number_and_the_social_caches() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(2, 3));
    h.enter(2, TOWN, cell(2, 3));
    answer_saves(&mut h);
    h.send(1, &["blacklist 2", "joint 2"]);
    answer_joints(&mut h);
    answer_saves(&mut h);
    h.take(1);
    h.take(2);
    h.advance_to(500);
    h.shard.start_recording().unwrap();
    h.send(1, &["showcache"]);
    assert_eq!(h.take(1), ["cache 2 Some(0)"]);
    h.send(1, &["joint 2"]);
    assert_eq!(answer_joints(&mut h), [2], "the joint saves' numbering goes on");
    let recording = stop(&mut h);
    assert_eq!(recording.snapshot.next_joint, 1);
    let cached = recording
        .snapshot
        .players
        .iter()
        .find(|p| p.character == CharacterId::new(1))
        .and_then(|p| p.social_cache.clone())
        .expect("its cache");
    assert!(cached.blacklist.contains(&CharacterId::new(2)));
    assert_eq!(cached.last_speaker, Some(game_api::GameTime::from_millis(0)));
    let text = recording.to_text();
    assert!(text.contains(" next_joint=1"), "{text}");
    assert!(text.contains(" social_cache=2/0/0/-"), "{text}");
    let read = Recording::from_text(&text).unwrap();
    assert_eq!(read, recording);
    assert_eq!(read.to_text(), text);
    replay(&read, content(), registry()).unwrap();
}

/// Task 8.7: a recording started mid-trade keeps each side (partner, gold, flags, and the items with their numbers),
/// and reads back as written.
#[test]
fn a_recording_keeps_a_trade_side_with_its_item_numbers() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(2, 3));
    h.enter(2, TOWN, cell(2, 3));
    answer_saves(&mut h);
    h.send(1, &["tradeside 2"]);
    h.shard.start_recording().unwrap();
    let recording = stop(&mut h);
    let side = recording
        .snapshot
        .players
        .iter()
        .find(|p| p.character == CharacterId::new(1))
        .and_then(|p| p.trade.clone())
        .expect("its trade");
    assert_eq!(side.items.first().map(|item| item.item.get()), Some(77));
    let text = recording.to_text();
    assert!(text.contains("2/25/1/0/1:3:4:77"), "{text}");
    let read = Recording::from_text(&text).unwrap();
    assert_eq!(read, recording);
    replay(&read, content(), registry()).unwrap();
}

/// PR #20 review: a recording started mid-session preserves pending shard-local invitations (with kinds and deadlines)
/// and the group ID counter so replay matches the live shard when accepting the invitation and forming the next group.
#[test]
fn a_recording_keeps_pending_invitations_and_next_group() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(2, 3));
    h.enter(2, TOWN, cell(2, 3));
    answer_saves(&mut h);
    h.take(1);
    h.take(2);
    h.send(1, &["groupcycle 2", "finvite 2"]);
    assert_eq!(h.take(1), ["group 1"]);
    h.take(2);
    h.shard.start_recording().unwrap();
    h.send(2, &["faccept 1"]);
    assert_eq!(h.take(2), ["accepted"]);
    h.send(1, &["groupcycle 2"]);
    assert_eq!(h.take(1), ["group 2"]);
    let recording = stop(&mut h);
    assert_eq!(recording.snapshot.next_group, 1);
    assert_eq!(
        recording.snapshot.invitations,
        [(
            CharacterId::new(1),
            CharacterId::new(2),
            world::social::InviteKind::Friend,
            game_api::GameTime::from_millis(60_000),
        )]
    );
    let text = recording.to_text();
    assert!(text.contains(" next_group=1 invitations=1:2:friend:60000"), "{text}");
    let read = Recording::from_text(&text).unwrap();
    assert_eq!(read, recording);
    assert_eq!(read.to_text(), text);
    replay(&read, content(), registry()).unwrap();
}

/// Answers every joint save the shard asked for as stored; their numbers.
fn answer_joints(h: &mut Harness) -> Vec<u64> {
    let mut ids = Vec::new();
    let mut parts = Vec::new();
    for message in h.take_outbound() {
        if let shard::Outbound::SaveJoint { saves, id } = message {
            ids.push(id.0);
            parts.extend(saves.into_iter().map(|p| (p.character, p.session, p.version)));
        }
    }
    for (character, session, version) in parts {
        h.handle(Inbound::SaveDone {
            character,
            session,
            version,
            result: Ok(shard::Saved::Stored(version)),
        });
    }
    ids
}

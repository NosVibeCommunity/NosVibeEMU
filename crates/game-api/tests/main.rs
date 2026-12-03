//! The tests of `game-api`: registration and its checks, slot order, decoding a channel line.

use content::reload::{ContentPart, ReadDeclaration, ReloadPolicy};
use game_api::{
    Access, CommandSpec, EventKind, MapJoinSlot, Registrar, RegistryBuilder, RegistryError, WorldEntrySlot, decode,
    header_of,
};
use world::Role;

fn nothing(_: &mut game_api::Ctx<'_>, _: world::PlayerKey) {}

fn handler(_: &mut game_api::Ctx<'_>, _: world::PlayerKey, _: &str) -> Result<(), game_api::PacketError> {
    Ok(())
}

fn command(name: &'static str) -> CommandSpec {
    CommandSpec {
        name,
        summary: "",
        access: Access {
            role: Role::GameMaster,
            changes_state: false,
        },
        handler: |_, _| Ok(String::new()),
    }
}

fn walker(r: &mut Registrar<'_>) {
    r.packet("walk", handler);
    r.map_join(MapJoinSlot::At, nothing);
    r.world_entry(WorldEntrySlot::Gold, nothing);
    r.command(command("player.teleport"));
    r.reads(ContentPart::MapGrid);
}

#[test]
fn slots_run_in_their_sequences_order_whatever_the_registration_order() {
    let mut builder = RegistryBuilder::new();
    builder.add("late", |r| {
        r.map_join(MapJoinSlot::Players, nothing);
        r.world_entry(WorldEntrySlot::QuickList, nothing);
    });
    builder.add("early", |r| {
        r.map_join(MapJoinSlot::CharacterInfo, nothing);
        r.map_join(MapJoinSlot::At, nothing);
        r.world_entry(WorldEntrySlot::SkillList, nothing);
    });
    let registry = builder.build().unwrap();
    let joins: Vec<_> = registry.map_join().iter().map(|(slot, r)| (*slot, r.system)).collect();
    assert_eq!(
        joins,
        [
            (MapJoinSlot::CharacterInfo, "early"),
            (MapJoinSlot::At, "early"),
            (MapJoinSlot::Players, "late")
        ]
    );
    let entries: Vec<_> = registry.world_entry().iter().map(|(slot, _)| *slot).collect();
    assert_eq!(entries, [WorldEntrySlot::SkillList, WorldEntrySlot::QuickList]);
}

#[test]
fn the_slot_lists_are_complete_and_in_declaration_order() {
    assert!(WorldEntrySlot::ALL.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(MapJoinSlot::ALL.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(WorldEntrySlot::ALL.first(), Some(&WorldEntrySlot::SkillList));
    assert_eq!(MapJoinSlot::ALL.last(), Some(&MapJoinSlot::Players));
}

#[test]
fn subscribers_run_in_the_order_systems_were_added() {
    let mut builder = RegistryBuilder::new();
    builder.add("b", |r| r.on(EventKind::JoinedMap, |_, _| {}));
    builder.add("a", |r| r.on(EventKind::JoinedMap, |_, _| {}));
    let registry = builder.build().unwrap();
    let order: Vec<_> = registry
        .subscribers(EventKind::JoinedMap)
        .iter()
        .map(|s| s.system)
        .collect();
    assert_eq!(order, ["b", "a"]);
    assert!(registry.subscribers(EventKind::LeftMap).is_empty());
    assert_eq!(registry.systems(), ["b", "a"]);
}

#[test]
fn packets_and_commands_are_found_by_name() {
    let mut builder = RegistryBuilder::new();
    builder.add("walker", walker);
    builder.add("talker", |r| {
        r.packet("say", handler);
        r.packet("$", handler);
        r.command(command("chat.shout"));
    });
    let registry = builder.build().unwrap();
    assert_eq!(registry.packet("walk").map(|e| e.system), Some("walker"));
    assert_eq!(registry.packet("say").map(|e| e.system), Some("talker"));
    assert!(registry.packet("wal").is_none());
    assert_eq!(registry.headers().collect::<Vec<_>>(), ["$", "say", "walk"]);
    assert_eq!(registry.command("chat.shout").map(|(s, _)| s), Some("talker"));
    assert!(registry.command("chat").is_none());
    let names: Vec<_> = registry.commands().map(|(_, c)| c.name).collect();
    assert_eq!(names, ["chat.shout", "player.teleport"]);
}

#[test]
fn every_conflict_is_refused_with_its_systems() {
    let mut builder = RegistryBuilder::new();
    builder.add("walker", walker);
    builder.add("copycat", walker);
    builder.add("walker", |_| {});
    builder.add("broken", |r| {
        r.packet("", handler);
        r.packet("two words", handler);
        r.command(command("has space"));
        r.placement(|_, _, a| content::Place {
            map: a.map,
            cell: a.cell,
        });
        r.placement(|_, _, a| content::Place {
            map: a.map,
            cell: a.cell,
        });
        r.reads(ContentPart::Portals);
        r.reads_with(ReadDeclaration {
            part: ContentPart::Portals,
            policy: ReloadPolicy::Pin,
        });
    });
    let errors = builder.build().unwrap_err().0;
    assert_eq!(
        errors,
        [
            RegistryError::DuplicatePacket {
                header: "walk",
                first: "walker",
                second: "copycat"
            },
            RegistryError::DuplicateMapJoinSlot {
                slot: MapJoinSlot::At,
                first: "walker",
                second: "copycat"
            },
            RegistryError::DuplicateWorldEntrySlot {
                slot: WorldEntrySlot::Gold,
                first: "walker",
                second: "copycat"
            },
            RegistryError::BadCommand {
                name: "player.teleport",
                system: "copycat"
            },
            RegistryError::DuplicateSystem("walker"),
            RegistryError::BadHeader {
                system: "broken",
                header: ""
            },
            RegistryError::BadHeader {
                system: "broken",
                header: "two words"
            },
            RegistryError::BadCommand {
                name: "has space",
                system: "broken"
            },
            RegistryError::DuplicatePlacement {
                first: "broken",
                second: "broken"
            },
            RegistryError::ConflictingRead {
                system: "broken",
                part: ContentPart::Portals
            },
        ]
    );
}

#[test]
fn content_declarations_name_their_readers_and_policies() {
    let mut builder = RegistryBuilder::new();
    builder.add("walker", walker);
    builder.add("again", |r| {
        r.reads(ContentPart::MapGrid);
        r.reads(ContentPart::MapGrid); // The same declaration twice is one.
    });
    let registry = builder.build().unwrap();
    let readers: Vec<_> = registry.readers_of(ContentPart::MapGrid).collect();
    assert_eq!(
        readers,
        [
            (game_api::ENGINE, ReloadPolicy::Reconcile),
            ("walker", ReloadPolicy::Reconcile),
            ("again", ReloadPolicy::Reconcile)
        ]
    );
}

/// A stand-in packet: `ping <number>`.
#[derive(Debug, PartialEq, Eq)]
struct Ping(u32);

impl<'a> proto::Fields<'a> for Ping {
    fn encode_fields(&self, w: &mut proto::Writer<'_>) {
        w.push_u64(u64::from(self.0));
    }

    fn decode_fields(r: &mut proto::Reader<'a>) -> Result<Self, proto::DecodeError> {
        let n = <u32 as proto::Field>::decode(r)?;
        r.finish()?;
        Ok(Self(n))
    }
}

impl proto::Packet<'_> for Ping {
    const HEADER: &'static str = "ping";
}

#[test]
fn a_channel_line_decodes_with_carets_as_separators() {
    assert_eq!(decode::<Ping>("ping 7"), Ok(Ping(7)));
    assert_eq!(decode::<Ping>("ping^7"), Ok(Ping(7)));
    assert!(decode::<Ping>("pong 7").is_err());
    assert!(decode::<Ping>("ping x").is_err());
    assert_eq!(header_of("walk 1 2"), "walk");
    assert_eq!(header_of("walk^1"), "walk");
    assert_eq!(header_of(""), "");
}

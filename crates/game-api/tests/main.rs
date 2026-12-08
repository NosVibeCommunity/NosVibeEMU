//! The tests of `game-api`: registration and its checks, slot order, decoding a channel line, views and pins.

mod search;
mod views;

use content::reload::{ContentPart, ReloadPolicy};
use game_api::{
    Access, ChatForm, CommandSpec, EventKind, MapJoinSlot, Registrar, RegistryBuilder, RegistryError, WorldEntrySlot,
    decode, header_of,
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
        aliases: &[],
        params: &[],
        reach: game_api::Reach::Every,
        chat: ChatForm::Generic,
        access: Access {
            role: Role::GameMaster,
            changes_state: false,
        },
        handler: |_, _| Ok(String::new()),
    }
}

content::declare_reads!(
    struct WalkerReads {
        MapGrid: ReadAtUse,
    }
);

fn walker(r: &mut Registrar<'_>) {
    r.packet("walk", handler);
    r.map_join(MapJoinSlot::At, nothing);
    r.world_entry(WorldEntrySlot::Gold, nothing);
    r.command(command("player.teleport"));
    r.reads::<WalkerReads>();
}

content::declare_reads!(
    struct DrawerReads {
        Portals: Reconcile,
        MapGrid: Pin,
    }
);

fn reconcile_nothing(_: &mut game_api::Ctx<'_>, _: &content::Diff, _: world::MapInstanceId) {}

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
    assert_eq!(MapJoinSlot::ALL.last(), Some(&MapJoinSlot::Npcs));
    // The entities of the map follow the players present, monsters, drops, NPCs (reference server, map join).
    let players = MapJoinSlot::ALL.iter().position(|&slot| slot == MapJoinSlot::Players);
    let monsters = MapJoinSlot::ALL.iter().position(|&slot| slot == MapJoinSlot::Monsters);
    assert!(players < monsters);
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
        r.reads::<DrawerReads>();
        r.reads::<WalkerReads>();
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
            RegistryError::TwoDeclarations { system: "broken" },
            RegistryError::MissingReconciler {
                system: "broken",
                part: ContentPart::Portals
            },
        ]
    );
}

/// D37: the reader that declares `Reconcile` registers the reconciler, and only it; one reconciler per part.
#[test]
fn a_reconcile_declaration_and_its_reconciler_come_together() {
    let mut builder = RegistryBuilder::new();
    // Declared `Reconcile` without a reconciler.
    builder.add("forgetful", |r| r.reads::<DrawerReads>());
    // A reconciler of a part read at use, and one of a part not declared at all.
    builder.add("eager", |r| {
        r.reads::<WalkerReads>();
        r.reconcile(ContentPart::MapGrid, reconcile_nothing, None);
        r.reconcile(ContentPart::Portals, reconcile_nothing, None);
    });
    // A reconciler without any declaration.
    builder.add("undeclared", |r| {
        r.reconcile(ContentPart::Portals, reconcile_nothing, None)
    });
    // A part reconciled twice.
    builder.add("twice", |r| {
        r.reads::<DrawerReads>();
        r.reconcile(ContentPart::Portals, reconcile_nothing, None);
        r.reconcile(ContentPart::Portals, reconcile_nothing, None);
    });
    // Fine: declared, reconciled once, with a checker.
    builder.add("fine", |r| {
        r.reads::<DrawerReads>();
        r.reconcile(ContentPart::Portals, reconcile_nothing, Some(|_, _| {}));
    });
    let errors = builder.build().unwrap_err().0;
    assert_eq!(
        errors,
        [
            RegistryError::UnexpectedReconciler {
                system: "twice",
                part: ContentPart::Portals
            },
            RegistryError::MissingReconciler {
                system: "forgetful",
                part: ContentPart::Portals
            },
            RegistryError::UnexpectedReconciler {
                system: "eager",
                part: ContentPart::MapGrid
            },
            RegistryError::UnexpectedReconciler {
                system: "eager",
                part: ContentPart::Portals
            },
            RegistryError::UnexpectedReconciler {
                system: "undeclared",
                part: ContentPart::Portals
            },
        ]
    );

    let mut builder = RegistryBuilder::new();
    builder.add("fine", |r| {
        r.reads::<DrawerReads>();
        r.reconcile(ContentPart::Portals, reconcile_nothing, None);
    });
    let registry = builder.build().unwrap();
    let reconcilers: Vec<_> = registry.reconcilers().iter().map(|r| (r.system, r.part)).collect();
    assert_eq!(reconcilers, [("fine", ContentPart::Portals)]);
}

#[test]
fn content_declarations_name_their_readers_and_policies() {
    content::declare_reads!(
        struct PinnerReads {
            MapGrid: Pin,
        }
    );
    let mut builder = RegistryBuilder::new();
    builder.add("walker", walker);
    builder.add("again", |r| r.reads::<PinnerReads>());
    let registry = builder.build().unwrap();
    assert_eq!(
        registry.reader(game_api::ENGINE),
        Some(core::any::TypeId::of::<game_api::EngineReads>())
    );
    assert_eq!(registry.reader("walker"), Some(core::any::TypeId::of::<WalkerReads>()));
    assert_eq!(registry.reader("nobody"), None);
    // Each reader has its own policy for the part (`docs/plan/phase-3.md` D37).
    let readers: Vec<_> = registry.readers_of(ContentPart::MapGrid).collect();
    assert_eq!(
        readers,
        [
            (game_api::ENGINE, ReloadPolicy::Reconcile),
            ("walker", ReloadPolicy::ReadAtUse),
            ("again", ReloadPolicy::Pin)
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

#[test]
fn a_command_name_or_alias_taken_or_malformed_is_refused() {
    use game_api::{Param, ParamKind};
    let mut builder = RegistryBuilder::new();
    builder.add("teleporter", |r| {
        r.command(CommandSpec {
            aliases: &["teleport", "tp"],
            ..command("player.teleport")
        });
    });
    builder.add("other", |r| {
        // An alias taken by another command's alias, and a name taken by an alias.
        r.command(CommandSpec {
            aliases: &["tp"],
            ..command("portal.use")
        });
        r.command(command("teleport"));
        // Uppercase, a leading digit, a dash: not a command name.
        r.command(command("Players.list"));
        r.command(command("1st"));
        r.command(command("chat-shout"));
        // An alias equal to its own name.
        r.command(CommandSpec {
            aliases: &["shout"],
            ..command("shout")
        });
        // Fine.
        r.command(CommandSpec {
            aliases: &["go"],
            params: const { &[Param::optional("map", ParamKind::Integer, "")] },
            ..command("map.go")
        });
    });
    let errors = builder.build().unwrap_err().0;
    let refused: Vec<_> = errors
        .iter()
        .map(|e| match e {
            RegistryError::BadCommand { name, system } => (*name, *system),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        refused,
        [
            ("tp", "other"),
            ("teleport", "other"),
            ("Players.list", "other"),
            ("1st", "other"),
            ("chat-shout", "other"),
            ("shout", "other"),
        ]
    );
}

#[test]
fn parameters_must_make_one_argument_line() {
    use game_api::{Param, ParamKind};
    const TEXT_NOT_LAST: &[Param] = &[
        Param::required("line", ParamKind::Text, ""),
        Param::required("player", ParamKind::Player, ""),
    ];
    const REQUIRED_AFTER_OPTIONAL: &[Param] = &[
        Param::optional("x", ParamKind::Integer, ""),
        Param::required("y", ParamKind::Integer, ""),
    ];
    const TWICE: &[Param] = &[
        Param::required("x", ParamKind::Integer, ""),
        Param::optional("x", ParamKind::Integer, ""),
    ];
    const MALFORMED: &[Param] = &[Param::required("to-map", ParamKind::Integer, "")];
    const FINE: &[Param] = &[
        Param::required("player", ParamKind::Player, ""),
        Param::optional("x", ParamKind::Integer, ""),
        Param::optional("line", ParamKind::Json, ""),
    ];
    let mut builder = RegistryBuilder::new();
    builder.add("system", |r| {
        for (name, params) in [
            ("a", TEXT_NOT_LAST),
            ("b", REQUIRED_AFTER_OPTIONAL),
            ("c", TWICE),
            ("d", MALFORMED),
            ("e", FINE),
        ] {
            r.command(CommandSpec {
                params,
                ..command(name)
            });
        }
    });
    let errors = builder.build().unwrap_err().0;
    assert_eq!(
        errors,
        [
            RegistryError::BadParams {
                command: "a",
                param: "line"
            },
            RegistryError::BadParams {
                command: "b",
                param: "y"
            },
            RegistryError::BadParams {
                command: "c",
                param: "x"
            },
            RegistryError::BadParams {
                command: "d",
                param: "to-map"
            },
        ]
    );
}

#[test]
fn keyed_arguments_read_by_name_with_the_rest_of_the_line_after_a_line_break() {
    use game_api::{Args, BadArg};
    let args = Args::new("map=1 x=-4 player=Alice\nline=say a=b  c");
    assert_eq!(args.get("map"), Some("1"));
    assert_eq!(args.get("player"), Some("Alice"));
    // The rest of the line keeps its spaces and `=`; a key inside it is not an argument.
    assert_eq!(args.get("line"), Some("say a=b  c"));
    assert_eq!(args.get("a"), None);
    assert_eq!(args.get("y"), None);
    assert_eq!(args.number::<u16>("map"), Ok(Some(1)));
    assert_eq!(args.number::<i16>("x"), Ok(Some(-4)));
    // Out of the type's range, or not a number.
    assert_eq!(args.number::<u16>("x"), Err(BadArg("x")));
    assert_eq!(args.number::<u16>("player"), Err(BadArg("player")));
    assert_eq!(args.number::<u16>("y"), Ok(None));
    assert_eq!(args.required_number::<u16>("y"), Err(BadArg("y")));
    assert_eq!(args.required("player"), Ok("Alice"));
    // Nothing at all, and an empty value.
    assert_eq!(Args::new("").get("map"), None);
    assert_eq!(Args::new("map=").get("map"), Some(""));
    // A name is matched whole: `x` is not `xx`.
    assert_eq!(Args::new("xx=1").get("x"), None);
}

fn run_handler(
    _: &mut game_api::Ctx<'_>,
    _: world::PlayerKey,
    _: game_api::NpcRunCall,
) -> Result<(), game_api::PacketError> {
    Ok(())
}

fn use_handler(
    _: &mut game_api::Ctx<'_>,
    _: world::PlayerKey,
    _: game_api::ItemUseCall<'_>,
) -> Result<game_api::ItemUsed, game_api::PacketError> {
    Ok(game_api::ItemUsed::Kept)
}

/// The second level of dispatch (D134): one handler per `n_run` kind, `guri` kind and item use, each found with its
/// system; a second registration of any is refused naming both systems.
#[test]
fn shared_headers_take_one_handler_per_kind() {
    use game_api::{ItemUseKey, NpcRun};
    use ids::ItemKind;
    const fn run(needs_npc: bool) -> NpcRun {
        NpcRun {
            needs_npc,
            handler: run_handler,
        }
    }
    let mut builder = RegistryBuilder::new();
    builder.add("npcs", |r| {
        r.npc_run(2, run(true));
        r.npc_run(12, run(true));
    });
    builder.add("companions", |r| r.npc_run(4, run(false)));
    builder.add("presence", |r| r.guri(10, handler));
    builder.add("inventory", |r| r.item_use(ItemKind::Potion, 0, use_handler));
    let registry = builder.build().unwrap();
    assert_eq!(
        registry.npc_run(4).map(|r| (r.system, r.function.needs_npc)),
        Some(("companions", false))
    );
    assert_eq!(registry.npc_run(12).map(|r| r.system), Some("npcs"));
    assert!(registry.npc_run(14).is_none());
    assert_eq!(
        registry.npc_runs().map(|(kind, _)| kind).collect::<Vec<_>>(),
        [2, 4, 12]
    );
    assert_eq!(registry.guri(10).map(|g| g.system), Some("presence"));
    assert!(registry.guri(204).is_none());
    assert_eq!(
        registry.item_use(ItemKind::Potion, 0).map(|u| u.system),
        Some("inventory")
    );
    assert!(registry.item_use(ItemKind::Potion, 1).is_none());
    assert!(registry.item_use(ItemKind::Special, 0).is_none());

    let mut builder = RegistryBuilder::new();
    builder.add("companions", |r| {
        r.npc_run(4, run(false));
        r.guri(10, handler);
        r.item_use(ItemKind::Special, 150, use_handler);
    });
    builder.add("thief", |r| {
        r.npc_run(4, run(true));
        r.guri(10, handler);
        r.item_use(ItemKind::Special, 150, use_handler);
    });
    let errors = builder.build().unwrap_err().0;
    assert_eq!(
        errors,
        [
            RegistryError::DuplicateNpcRun {
                kind: 4,
                first: "companions",
                second: "thief"
            },
            RegistryError::DuplicateGuri {
                kind: 10,
                first: "companions",
                second: "thief"
            },
            RegistryError::DuplicateItemUse {
                key: ItemUseKey {
                    kind: ItemKind::Special,
                    effect: 150
                },
                first: "companions",
                second: "thief"
            },
        ]
    );
}

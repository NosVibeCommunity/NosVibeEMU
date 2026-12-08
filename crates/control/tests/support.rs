//! A fake world for the front ends: two shards that answer by script, and a few commands of every kind.

use control::{
    Availability, Caller, Commands, CommandsBuilder, Control, Dispatch, HostCall, HostSpec, Mode, ShardAnswer,
    ShardAnswers,
};
use game_api::{
    Access, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Param, ParamKind, Reach, RegistryBuilder,
};
use std::sync::{Arc, Mutex};
use world::Role;

/// What a shard answers: a function of the command, its keyed arguments and the caller it was given.
pub type Script = Box<dyn Fn(&str, &str, &Caller) -> ShardAnswer + Send + Sync>;

/// Shards that answer by script and remember every call (shard, name, args, caller).
pub struct FakeShards {
    pub shards: Vec<Script>,
    pub calls: Mutex<Vec<(usize, String, String, Caller)>>,
}

impl Dispatch for FakeShards {
    fn every_shard<'a>(&'a self, name: &'a str, args: &'a str, caller: &'a Caller) -> ShardAnswers<'a> {
        Box::pin(async move {
            self.shards
                .iter()
                .enumerate()
                .map(|(index, shard)| {
                    self.calls
                        .lock()
                        .unwrap()
                        .push((index, name.to_owned(), args.to_owned(), caller.clone()));
                    shard(name, args, caller)
                })
                .collect()
        })
    }
}

fn unreachable(_: &mut Ctx<'_>, _: CommandCall<'_>) -> Result<String, CommandError> {
    unreachable!("the fake shards answer instead")
}

pub const TELEPORT_PARAMS: &[Param] = &[
    Param::required("map", ParamKind::Integer, "the map"),
    Param::optional("x", ParamKind::Integer, "the column"),
    Param::optional("y", ParamKind::Integer, "the row"),
    Param::optional("player", ParamKind::Player, "who"),
];

pub const INJECT_PARAMS: &[Param] = &[
    Param::required("player", ParamKind::Player, "who"),
    Param::required("direction", ParamKind::Choice(&["in", "out"]), "which way"),
    Param::required("line", ParamKind::Text, "the packet"),
];

pub const FIXTURE_PARAMS: &[Param] = &[
    Param::required("name", ParamKind::Word, "the account"),
    Param::optional("fixture", ParamKind::Json, "what to make"),
];

/// The registry of a system with two shard commands: `players.list` (every shard) and `player.teleport` (the shard
/// of the player, `$teleport`, game masters, changes the world).
pub fn registry() -> game_api::Registry {
    let mut builder = RegistryBuilder::new();
    builder.add("world", |r| {
        r.command(CommandSpec {
            name: "players.list",
            aliases: &[],
            summary: "the players",
            params: &[],
            access: Access {
                role: Role::GameMaster,
                changes_state: false,
            },
            reach: Reach::Every,
            chat: ChatForm::Generic,
            handler: unreachable,
        });
        r.command(CommandSpec {
            name: "player.teleport",
            aliases: &["teleport"],
            summary: "moves a player",
            params: TELEPORT_PARAMS,
            access: Access {
                role: Role::GameMaster,
                changes_state: true,
            },
            reach: Reach::Find,
            chat: ChatForm::Template("Teleported {player} to map {map} ({x}, {y})."),
            handler: unreachable,
        });
    });
    builder.build().unwrap()
}

/// Every command: the registry's, `packets.inject` (host, changes the world), `fixture.apply` (host, development
/// only, administrators) and `echo` (host, players: answers its arguments as a JSON string).
pub fn commands(mode: Mode) -> Commands {
    let mut builder = CommandsBuilder::new(mode);
    builder.shard_commands(&registry());
    let echo = |call: HostCall| -> control::HostFuture {
        Box::pin(async move { Ok(serde_json::Value::String(call.args).to_string()) })
    };
    builder.host(
        "runtime",
        HostSpec {
            name: "packets.inject",
            aliases: &[],
            summary: "sends a line",
            params: INJECT_PARAMS,
            access: Access {
                role: Role::Administrator,
                changes_state: true,
            },
            availability: Availability::Always,
            chat: ChatForm::Generic,
        },
        Arc::new(echo),
    );
    builder.host(
        "server",
        HostSpec {
            name: "fixture.apply",
            aliases: &[],
            summary: "makes an account",
            params: FIXTURE_PARAMS,
            access: Access {
                role: Role::Administrator,
                changes_state: true,
            },
            availability: Availability::Development,
            chat: ChatForm::Generic,
        },
        Arc::new(echo),
    );
    builder.host(
        "server",
        HostSpec {
            name: "echo",
            aliases: &["e"],
            summary: "answers its arguments",
            params: const { &[Param::optional("text", ParamKind::Text, "anything")] },
            access: Access {
                role: Role::Player,
                changes_state: false,
            },
            availability: Availability::Always,
            chat: ChatForm::Generic,
        },
        Arc::new(echo),
    );
    builder.build().unwrap()
}

/// A [`Control`] over [`commands`] and `shards`.
pub fn control(mode: Mode, shards: Vec<Script>) -> (Arc<Control>, Arc<FakeShards>) {
    let fake = Arc::new(FakeShards {
        shards,
        calls: Mutex::new(Vec::new()),
    });
    let control = Arc::new(Control::new(commands(mode), Arc::clone(&fake) as Arc<dyn Dispatch>));
    (control, fake)
}

/// A shard that answers `answer` to everything.
pub fn answers(answer: ShardAnswer) -> Script {
    Box::new(move |_, _, _| answer.clone())
}

/// Runs a future to its end on a fresh runtime.
pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

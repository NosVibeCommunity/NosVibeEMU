//! The server's part of the commands (`docs/spec/toolkit/commands.md`): the commands whose state is the server's
//! (the accounts, the log), and the front ends' start: the command set, the `$` lines, MCP. The content's commands
//! are `runtime`'s, which owns the content service.

use crate::logs::LogRing;
use control::http::{HttpConfig, HttpLimits, RunningMcp, Token};
use control::mcp::Mcp;
use control::{Availability, Caller, CommandsBuilder, Control, Dispatch, HostCall, HostFuture, HostSpec, Mode};
use game_api::{Access, Args, ChatForm, ChatList, CommandError, Param, ParamKind, Role as CommandRole};
use ids::{CharacterSlot, Gender, HairColor, HairStyle, MapId};
use lobby::rules::password_allowed;
use persistence::{
    AccountStatus, CharacterAccount, CharacterName, ClientPasswordDigest, CredentialHasher, LoginName, NewAccount,
    NewBan, NewCharacter, Position, ReplaceAccount, ReplaceCharactersError, Repositories, Role, StartingValues,
    Timestamp,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

/// Who registers these commands.
const OWNER: &str = "server";

/// The name MCP gives the server in `initialize`.
pub const MCP_NAME: &str = "nosvibe";

/// The longest `wait.log` wait.
const MAX_WAIT_MS: u64 = 60_000;

/// The `wait.log` wait when none is given.
const DEFAULT_WAIT_MS: u64 = 5_000;

/// The largest fixture, in bytes of JSON.
const MAX_FIXTURE_BYTES: usize = 16 * 1024;

/// What the server's commands read.
pub struct ServerState {
    /// The content the world runs, read at each use (`ReadAtUse`): never a version kept since the start.
    pub content: runtime::ContentReader,
    /// The accounts and characters.
    pub repos: Repositories,
    /// Hashes a fixture's password.
    pub hasher: CredentialHasher,
    /// The log's recent lines.
    pub logs: Arc<LogRing>,
    /// The way to the shards (the command front ends').
    pub dispatch: Arc<dyn Dispatch>,
    /// The world's sessions, in the world or leaving (a fixture checks that the world holds none of the account).
    pub world_sessions: runtime::SessionsReader,
    /// The lobby's sessions: a fixture holds its account out of the lobby while it applies.
    pub sessions: Arc<lobby::Sessions>,
}

/// The command set of a server in `mode`: the systems' and the world's (`registry`), the runtime's, the server's.
///
/// # Errors
/// The registration mistakes (two commands with one name: a bug).
pub fn build_control(
    mode: Mode,
    registry: &game_api::Registry,
    world: &runtime::Runtime,
    state: ServerState,
) -> Result<Arc<Control>, String> {
    let mut commands = CommandsBuilder::new(mode);
    commands.shard_commands(registry);
    world.register_commands(&mut commands);
    let dispatch = Arc::clone(&state.dispatch);
    register(&mut commands, &Arc::new(state));
    let commands = commands
        .build()
        .map_err(|errors| errors.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "))?;
    Ok(Arc::new(Control::new(commands, dispatch)))
}

/// Starts MCP on `bind` (a loopback address) with `token`.
///
/// # Errors
/// [`control::http::StartError`] when the address is not loopback or cannot be bound.
pub async fn start_mcp(
    control: Arc<Control>,
    bind: SocketAddr,
    token: Token,
    max_connections: usize,
) -> Result<RunningMcp, control::http::StartError> {
    let limits = HttpLimits {
        max_connections,
        ..HttpLimits::default()
    };
    let mcp = Mcp::new(control, MCP_NAME, env!("CARGO_PKG_VERSION"));
    control::http::start(bind, mcp, HttpConfig { token, limits }).await
}

fn register(commands: &mut CommandsBuilder, state: &Arc<ServerState>) {
    host(
        commands,
        state,
        HostSpec {
            name: "fixture.apply",
            aliases: &[],
            summary: "Puts an account and its characters in a known state: creates the account when absent (with the \
                      password and role), and replaces the characters of the listed slots (class, level, job level, \
                      place). Refused while a character of the account is in the world. Fixture: {\"account\", \
                      \"password\", \"role\", \"characters\": [{\"slot\", \"name\", \"class\", \"gender\", \
                      \"level\", \"job_level\", \"map\", \"x\", \"y\"}]}.",
            params: const {
                &[Param::required(
                    "fixture",
                    ParamKind::Json,
                    "the fixture, a JSON object",
                )]
            },
            access: Access {
                role: CommandRole::Administrator,
                changes_state: true,
            },
            availability: Availability::Development,
            chat: ChatForm::Generic,
        },
        fixture_apply,
    );
    host(
        commands,
        state,
        HostSpec {
            name: "wait.log",
            aliases: &[],
            summary: "Waits until the log prints a line that holds `text` and answers it. Without `after`, only a \
                      line printed from now on; with it, the first kept above that line number (the last 1024 lines \
                      are kept).",
            params: const {
                &[
                    Param::required("text", ParamKind::Word, "what the line holds"),
                    Param::optional(
                        "timeout_ms",
                        ParamKind::Integer,
                        "how long to wait, at most 60000 (default 5000)",
                    ),
                    Param::optional("after", ParamKind::Integer, "a log line's number"),
                ]
            },
            access: Access {
                role: CommandRole::Administrator,
                changes_state: false,
            },
            availability: Availability::Always,
            chat: ChatForm::Generic,
        },
        wait_log,
    );
    register_accounts(commands, state);
}

/// What `account.ban`'s duration may be.
const DURATION: &str = "30m, 12h, 7d (minutes, hours, days) or perm";

/// The longest ban a game master gives: 7 days (the reference server's 168 hours; owner question 3 of
/// `docs/plan/commands.md`).
const GM_MAX_BAN: Duration = Duration::from_secs(7 * 24 * 3600);

/// The longest timed ban anyone gives (a longer one is `perm`): ten years.
const MAX_BAN: Duration = Duration::from_secs(3650 * 24 * 3600);

/// The roles a role parameter takes, by name.
const ROLES: &[&str] = &["player", "moderator", "trial-gm", "gm", "admin"];

/// Registers `account.ban`, `account.unban`, `account.bans` and `account.role` (decision D176): the accounts are the
/// server's, through the repository.
fn register_accounts(commands: &mut CommandsBuilder, state: &Arc<ServerState>) {
    const TARGET: Param = Param::required("player", ParamKind::Player, "a character of the account");
    let write = |role| Access {
        role,
        changes_state: true,
    };
    host_call(
        commands,
        state,
        HostSpec {
            name: "account.ban",
            aliases: &["ban"],
            summary: "Bans the account of a player: for 30m, 12h, 7d (a game master up to 7 days) or perm (an \
                      administrator), with a reason; kicks the player when online. Not an account of your role or \
                      higher.",
            params: const {
                &[
                    TARGET,
                    Param::required("duration", ParamKind::Word, DURATION),
                    Param::required("reason", ParamKind::Text, "why, as the account's history shows it"),
                ]
            },
            access: write(CommandRole::GameMaster),
            availability: Availability::Always,
            chat: ChatForm::Template("{player}'s account is banned {length}[ (until {until:utc})]: {reason}."),
        },
        account_ban,
    );
    host_call(
        commands,
        state,
        HostSpec {
            name: "account.unban",
            aliases: &["unban"],
            summary: "Lifts every ban of a player's account in force or to come, with a reason.",
            params: const {
                &[
                    TARGET,
                    Param::required("reason", ParamKind::Text, "why, as the account's history shows it"),
                ]
            },
            access: write(CommandRole::GameMaster),
            availability: Availability::Always,
            chat: ChatForm::Template("{player}'s account is unbanned ({lifted} bans lifted)."),
        },
        account_unban,
    );
    host_call(
        commands,
        state,
        HostSpec {
            name: "account.bans",
            aliases: &["bans", "penaltyinfo"],
            summary: "The bans of a player's account, lifted ones included, newest first (at most 20).",
            params: &[TARGET],
            access: Access {
                role: CommandRole::GameMaster,
                changes_state: false,
            },
            availability: Availability::Always,
            chat: ChatForm::List(
                ChatList::new(
                    "{starts:utc}[ to {ends:utc}][ {permanent}]: {reason} (by {issued_by})[, lifted {lifted_at:utc}: \
                     {lift_reason}]",
                    "No bans.",
                )
                .of("bans")
                .head("{player}'s bans:"),
            ),
        },
        account_bans,
    );
    host_call(
        commands,
        state,
        HostSpec {
            name: "account.role",
            aliases: &["setrank"],
            summary: "Sets the role of a player's account, below your own, from its next login ($kick applies it at \
                      once).",
            params: const {
                &[
                    TARGET,
                    Param::required("role", ParamKind::Choice(ROLES), "the new role"),
                ]
            },
            access: write(CommandRole::Administrator),
            availability: Availability::Always,
            chat: ChatForm::Template("{player}'s account is now {role} (from the next login)."),
        },
        account_role,
    );
}

/// Registers a host command whose handler also reads who calls it ([`HostCall::caller`]).
fn host_call<F, Fut>(commands: &mut CommandsBuilder, state: &Arc<ServerState>, spec: HostSpec, run: F)
where
    F: Fn(Arc<ServerState>, HostCall) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<Value, CommandError>> + Send + 'static,
{
    let state = Arc::clone(state);
    let handler = move |call: HostCall| -> HostFuture {
        let answer = run(Arc::clone(&state), call);
        Box::pin(async move { answer.await.map(|value| value.to_string()) })
    };
    commands.host(OWNER, spec, Arc::new(handler));
}

/// Who acts on an account: its role (the operator stands above every role) and the name a ban records.
struct Actor {
    role: Option<CommandRole>,
    name: String,
}

impl Actor {
    fn of(caller: &Caller) -> Self {
        match caller {
            Caller::Operator => Self {
                role: None,
                name: "operator".to_owned(),
            },
            Caller::Player(player) => Self {
                role: Some(player.role),
                name: player.name.to_string(),
            },
        }
    }

    /// Whether it may act on an account of `role`: only below its own (reference server: a rank at or above one's
    /// own is refused; D176).
    fn outranks(&self, role: Role) -> bool {
        self.role.is_none_or(|own| world_role(role) < own)
    }
}

/// The store's role as the commands' role.
const fn world_role(role: Role) -> CommandRole {
    match role {
        Role::Player => CommandRole::Player,
        Role::Moderator => CommandRole::Moderator,
        Role::TrialGameMaster => CommandRole::TrialGameMaster,
        Role::GameMaster => CommandRole::GameMaster,
        Role::Administrator => CommandRole::Administrator,
    }
}

/// The store failed under an account command: logged, and told.
fn store_failed(error: impl std::fmt::Display) -> CommandError {
    tracing::warn!(%error, "an account command: the database failed");
    CommandError::Refused("the database failed; see the log")
}

/// The account of the character named in `args`, and the character's name as stored.
async fn target_account(
    state: &ServerState,
    args: &Args<'_>,
    usage: &'static str,
) -> Result<CharacterAccount, CommandError> {
    let name = args.required("player").map_err(|_| CommandError::Usage(usage))?;
    state
        .repos
        .accounts
        .account_of_character(name)
        .await
        .map_err(store_failed)?
        .ok_or(CommandError::NotFound("player"))
}

/// A ban's length: `<n>m`, `<n>h`, `<n>d` or `perm` (`None`), and how the answer says it.
fn parse_duration(text: &str) -> Option<(Option<Duration>, String)> {
    if text.eq_ignore_ascii_case("perm") {
        return Some((None, "for good".to_owned()));
    }
    let unit = text.chars().last()?;
    let count: u64 = text
        .get(..text.len() - unit.len_utf8())?
        .parse()
        .ok()
        .filter(|n| *n > 0)?;
    let (seconds, word) = match unit.to_ascii_lowercase() {
        'm' => (60, "minute"),
        'h' => (3600, "hour"),
        'd' => (86_400, "day"),
        _ => return None,
    };
    let length = Duration::from_secs(count.checked_mul(seconds)?);
    let plural = if count == 1 { "" } else { "s" };
    Some((Some(length), format!("for {count} {word}{plural}")))
}

/// `$ban <player> <duration> <reason>` (D176): the ban written, then the player kicked when online on any channel (the
/// lobby refuses its next login already).
async fn account_ban(state: Arc<ServerState>, call: HostCall) -> Result<Value, CommandError> {
    const USAGE: &str = "account.ban <player> <duration> <reason>";
    let args = Args::new(&call.args);
    let actor = Actor::of(&call.caller);
    let target = target_account(&state, &args, USAGE).await?;
    let duration = args.required("duration").map_err(|_| CommandError::Usage(USAGE))?;
    let (length, said) = parse_duration(duration).ok_or(CommandError::Refused(
        "the duration is 30m, 12h, 7d (minutes, hours, days) or perm",
    ))?;
    let reason = args.required("reason").map_err(|_| CommandError::Usage(USAGE))?.trim();
    if reason.is_empty() {
        return Err(CommandError::Usage(USAGE));
    }
    if !actor.outranks(target.role) {
        return Err(CommandError::Refused(
            "you may not ban an account of your role or higher",
        ));
    }
    let game_master = actor.role.is_some_and(|role| role < CommandRole::Administrator);
    match length {
        None if game_master => return Err(CommandError::Refused("a game master bans for at most 7 days")),
        Some(length) if game_master && length > GM_MAX_BAN => {
            return Err(CommandError::Refused("a game master bans for at most 7 days"));
        }
        Some(length) if length > MAX_BAN => {
            return Err(CommandError::Refused("a timed ban lasts at most 3650 days: perm"));
        }
        _ => {}
    }
    let now = Timestamp::now();
    let ends_at = length.map(|length| now.saturating_add(length));
    state
        .repos
        .accounts
        .add_ban(NewBan {
            account: target.account,
            reason: reason.to_owned(),
            issued_by: actor.name.clone(),
            starts_at: now,
            ends_at,
        })
        .await
        .map_err(store_failed)?;
    tracing::info!(account = %target.account, by = %actor.name, ?ends_at, "account banned");
    let kicked = kick(&state, &target.name).await;
    Ok(json!({
        "player": target.name,
        "account": target.account.get(),
        "length": said,
        "until": ends_at.map(Timestamp::unix_micros),
        "reason": reason,
        "kicked": kicked,
    }))
}

/// Kicks the player named `name` when it is online (`session.kick` on every shard): whether it was.
async fn kick(state: &ServerState, name: &str) -> bool {
    let args = format!("player={name}");
    let answers = state
        .dispatch
        .every_shard("session.kick", &args, &Caller::Operator)
        .await;
    control::join(game_api::Reach::Find, answers).is_ok()
}

/// `$unban <player> <reason>`: every ban of the account in force or to come lifted, with the reason.
async fn account_unban(state: Arc<ServerState>, call: HostCall) -> Result<Value, CommandError> {
    const USAGE: &str = "account.unban <player> <reason>";
    let args = Args::new(&call.args);
    let actor = Actor::of(&call.caller);
    let target = target_account(&state, &args, USAGE).await?;
    let reason = args.required("reason").map_err(|_| CommandError::Usage(USAGE))?.trim();
    if reason.is_empty() {
        return Err(CommandError::Usage(USAGE));
    }
    if !actor.outranks(target.role) {
        return Err(CommandError::Refused(
            "you may not unban an account of your role or higher",
        ));
    }
    let lift = format!("{reason} (by {})", actor.name);
    let lifted = state
        .repos
        .accounts
        .lift_bans(target.account, &lift, Timestamp::now())
        .await
        .map_err(store_failed)?;
    Ok(json!({ "player": target.name, "account": target.account.get(), "lifted": lifted }))
}

/// `$bans <player>`: the account's bans, newest first.
async fn account_bans(state: Arc<ServerState>, call: HostCall) -> Result<Value, CommandError> {
    let args = Args::new(&call.args);
    let target = target_account(&state, &args, "account.bans <player>").await?;
    let bans = state.repos.accounts.bans(target.account).await.map_err(store_failed)?;
    let bans: Vec<Value> = bans
        .into_iter()
        .map(|record| {
            let (lifted_at, lift_reason) = record
                .lifted
                .map_or((None, None), |(at, reason)| (Some(at.unix_micros()), Some(reason)));
            json!({
                "starts": record.ban.starts_at.unix_micros(),
                "ends": record.ban.ends_at.map(Timestamp::unix_micros),
                "permanent": record.ban.ends_at.is_none().then_some("for good"),
                "reason": record.ban.reason,
                "issued_by": record.ban.issued_by,
                "lifted_at": lifted_at,
                "lift_reason": lift_reason,
            })
        })
        .collect();
    Ok(json!({ "player": target.name, "account": target.account.get(), "bans": bans }))
}

/// `$setrank <player> <role>`: below the caller's own role, on an account below it (reference server: `setrank`); it
/// applies from the account's next login.
async fn account_role(state: Arc<ServerState>, call: HostCall) -> Result<Value, CommandError> {
    const USAGE: &str = "account.role <player> <role>";
    let args = Args::new(&call.args);
    let actor = Actor::of(&call.caller);
    let target = target_account(&state, &args, USAGE).await?;
    let name = args.required("role").map_err(|_| CommandError::Usage(USAGE))?;
    let role = parse_role(name).ok_or(CommandError::Usage(USAGE))?;
    if !actor.outranks(target.role) || !actor.outranks(role) {
        return Err(CommandError::Refused(
            "you may only set a role below yours, on an account below yours",
        ));
    }
    state
        .repos
        .accounts
        .set_role(target.account, role)
        .await
        .map_err(store_failed)?;
    tracing::info!(account = %target.account, by = %actor.name, role = name, "account role set");
    Ok(json!({ "player": target.name, "account": target.account.get(), "role": name }))
}

/// Registers a host command whose handler is an async function of the server's state and its keyed arguments.
fn host<F, Fut>(commands: &mut CommandsBuilder, state: &Arc<ServerState>, spec: HostSpec, run: F)
where
    F: Fn(Arc<ServerState>, String) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<Value, CommandError>> + Send + 'static,
{
    let state = Arc::clone(state);
    let handler = move |call: HostCall| -> HostFuture {
        let answer = run(Arc::clone(&state), call.args);
        Box::pin(async move { answer.await.map(|value| value.to_string()) })
    };
    commands.host(OWNER, spec, Arc::new(handler));
}

async fn wait_log(state: Arc<ServerState>, args: String) -> Result<Value, CommandError> {
    const USAGE: &str = "wait.log <text> [<timeout_ms>] [<after>]";
    let args = Args::new(&args);
    let usage = |_| CommandError::Usage(USAGE);
    let text = args.required("text").map_err(usage)?;
    let timeout = args
        .number::<u64>("timeout_ms")
        .map_err(usage)?
        .unwrap_or(DEFAULT_WAIT_MS);
    if timeout > MAX_WAIT_MS {
        return Err(CommandError::Usage(USAGE));
    }
    let after = match args.number::<u64>("after").map_err(usage)? {
        Some(after) => after,
        None => state.logs.last(),
    };
    let (reply, answer) = tokio::sync::oneshot::channel();
    state
        .logs
        .wait(text, after, reply)
        .map_err(|_| CommandError::Refused("too many waits on the log at once"))?;
    match tokio::time::timeout(Duration::from_millis(timeout), answer).await {
        Ok(Ok(line)) => Ok(line.to_json()),
        Ok(Err(_)) | Err(_) => Err(CommandError::Refused("no such line in time")),
    }
}

/// A fixture (`fixture.apply`).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    /// The login name.
    account: String,
    /// The password, for an account the fixture creates.
    #[serde(default)]
    password: Option<String>,
    /// The role of an account the fixture creates (`player` when absent); an existing account must have it.
    #[serde(default)]
    role: Option<String>,
    /// The characters to put in their slots.
    #[serde(default)]
    characters: Vec<FixtureCharacter>,
}

/// One character of a fixture.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureCharacter {
    slot: u8,
    name: String,
    /// `adventurer` (the default) or `martial_artist`: the classes a new character can start as.
    #[serde(default)]
    class: Option<String>,
    /// 0 (male, the default) or 1.
    #[serde(default)]
    gender: Option<u8>,
    #[serde(default)]
    level: Option<u8>,
    #[serde(default)]
    job_level: Option<u8>,
    /// The map; with `x` and `y`, a walkable cell. Absent: the content's start.
    #[serde(default)]
    map: Option<u16>,
    #[serde(default)]
    x: Option<u16>,
    #[serde(default)]
    y: Option<u16>,
    /// Its items: exactly these (none when absent).
    #[serde(default)]
    items: Vec<FixtureItem>,
    /// Its tattoos, at most two.
    #[serde(default)]
    tattoos: Vec<FixtureTattoo>,
}

/// An item of a fixture's character (`runtime::fixture::ItemSpec`).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureItem {
    vnum: u32,
    #[serde(default)]
    amount: Option<u16>,
    #[serde(default)]
    rarity: Option<i8>,
    #[serde(default)]
    upgrade: Option<u8>,
    /// The worn slot's name.
    #[serde(default)]
    worn: Option<String>,
    /// The pocket slot.
    #[serde(default)]
    slot: Option<u8>,
    #[serde(default)]
    shell: Option<FixtureShell>,
    #[serde(default)]
    runes: Option<FixtureRunes>,
    /// (option, value) each.
    #[serde(default)]
    cellons: Vec<(u8, i32)>,
    #[serde(default)]
    fairy: Option<u16>,
}

/// A shell: its grade, its level and its lines, (option, value) each.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureShell {
    grade: String,
    level: u16,
    #[serde(default)]
    lines: Vec<(u8, i32)>,
}

/// Carved runes: the level and the lines, (rune, tier) each.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureRunes {
    level: u8,
    #[serde(default)]
    lines: Vec<(u16, u8)>,
}

/// A tattoo: a tattoo skill and its level.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureTattoo {
    skill: u16,
    level: u8,
}

impl FixtureItem {
    fn spec(&self) -> runtime::fixture::ItemSpec {
        runtime::fixture::ItemSpec {
            vnum: self.vnum,
            amount: self.amount,
            rarity: self.rarity,
            upgrade: self.upgrade,
            worn: self.worn.clone(),
            slot: self.slot,
            shell: self.shell.as_ref().map(|s| (s.grade.clone(), s.level, s.lines.clone())),
            runes: self.runes.as_ref().map(|r| (r.level, r.lines.clone())),
            cellons: self.cellons.clone(),
            fairy: self.fairy,
        }
    }
}

/// The database failed under a fixture: logged, and told.
fn failed(error: impl std::fmt::Display) -> CommandError {
    tracing::warn!(%error, "fixture.apply: the database failed");
    CommandError::Refused("the database failed under the fixture; see the log")
}

/// Why a fixture is refused: a message for the operator.
fn bad(message: &'static str) -> CommandError {
    CommandError::Refused(message)
}

fn parse_role(text: &str) -> Option<Role> {
    Some(match text {
        "player" => Role::Player,
        "moderator" => Role::Moderator,
        "trial-gm" => Role::TrialGameMaster,
        "gm" => Role::GameMaster,
        "admin" => Role::Administrator,
        _ => return None,
    })
}

/// A character of the fixture, checked against the content.
fn new_character(
    content: &content::Content,
    account: ids::AccountId,
    character: &FixtureCharacter,
) -> Result<NewCharacter, CommandError> {
    let slot = CharacterSlot::new(character.slot);
    if slot.get() >= persistence::CHARACTER_SLOTS {
        return Err(bad("a character's slot is out of range"));
    }
    let name = CharacterName::new(&character.name).map_err(|_| bad("a character's name is not valid"))?;
    let mut start = match character.class.as_deref() {
        None | Some("adventurer") => StartingValues::adventurer(),
        Some("martial_artist") => StartingValues::martial_artist(),
        // The classes a character changes to: the adventurer's starting values with the class (task 4.7).
        Some(class @ ("swordsman" | "archer" | "mage")) => StartingValues {
            class: match class {
                "swordsman" => ids::Class::Swordsman,
                "archer" => ids::Class::Archer,
                _ => ids::Class::Mage,
            },
            ..StartingValues::adventurer()
        },
        Some(_) => return Err(bad("a character's class is not one of the game's five")),
    };
    let gender = Gender::from_code(character.gender.unwrap_or(0)).ok_or(bad("a character's gender must be 0 or 1"))?;
    if let Some(level) = character.level {
        if level == 0 {
            return Err(bad("a character's level must be at least 1"));
        }
        start.stats.level = level;
    }
    if let Some(job_level) = character.job_level {
        if job_level == 0 {
            return Err(bad("a character's job level must be at least 1"));
        }
        start.stats.job_level = job_level;
    }
    let world_start = content.view::<runtime::HostReads>().world().start();
    let position = match (character.map, character.x, character.y) {
        (None, None, None) => Position {
            map: world_start.map,
            x: world_start.cell.x,
            y: world_start.cell.y,
        },
        (Some(map), Some(x), Some(y)) => {
            let grid = content
                .view::<runtime::HostReads>()
                .grid(MapId::new(map))
                .ok_or(bad("a character's map does not exist"))?;
            if !grid.is_walkable(content::CellPos::new(x, y)) {
                return Err(bad("a character's cell is not walkable"));
            }
            Position {
                map: MapId::new(map),
                x,
                y,
            }
        }
        _ => return Err(bad("a character's place needs map, x and y together")),
    };
    start.stats.position = position;
    let specs: Vec<runtime::fixture::ItemSpec> = character.items.iter().map(FixtureItem::spec).collect();
    start.items = runtime::fixture::fixture_items(content, &specs).map_err(bad)?;
    let tattoos: Vec<(u16, u8)> = character.tattoos.iter().map(|t| (t.skill, t.level)).collect();
    start.stats.extra.tattoos = runtime::fixture::fixture_tattoos(content, &tattoos).map_err(bad)?;
    Ok(NewCharacter::new(
        account,
        slot,
        name,
        (gender, HairStyle::A, HairColor::new(0)),
        &start,
    ))
}

async fn fixture_apply(state: Arc<ServerState>, args: String) -> Result<Value, CommandError> {
    let args = Args::new(&args);
    let text = args
        .required("fixture")
        .map_err(|_| CommandError::Usage("fixture.apply <fixture>"))?;
    if text.len() > MAX_FIXTURE_BYTES {
        return Err(bad("the fixture is larger than 16 KiB"));
    }
    // The whole fixture is checked before anything is written.
    let fixture: Fixture = serde_json::from_str(text).map_err(|_| bad("the fixture does not fit its form"))?;
    let login = LoginName::new(&fixture.account).map_err(|_| bad("the account name is not valid"))?;
    let role = match fixture.role.as_deref() {
        None => Role::Player,
        Some(text) => parse_role(text).ok_or(bad("the role must be player, moderator, trial-gm, gm or admin"))?,
    };
    let content = state.content.current();
    // The account each character is for is set by the store (the account may not exist yet).
    let mut characters: Vec<NewCharacter> = fixture
        .characters
        .iter()
        .map(|character| new_character(&content, ids::AccountId::new(0), character))
        .collect::<Result<_, _>>()?;
    for (index, character) in characters.iter().enumerate() {
        let before = characters.get(..index).unwrap_or_default();
        if before.iter().any(|other| other.slot == character.slot) {
            return Err(bad("two characters of the fixture take one slot"));
        }
        if before.iter().any(|other| other.name.same_as(&character.name)) {
            return Err(bad("two characters of the fixture have one name"));
        }
    }
    let repos = &state.repos;
    let existing = repos.accounts.find_by_login(&login).await.map_err(failed)?;
    let (target, _hold) = match existing {
        Some(account) => {
            if fixture.role.is_some() && account.role != role {
                return Err(bad("the account exists with another role"));
            }
            // No session of the account (signed in, choosing, in the world), and none until the fixture is written:
            // a client that read the character list never enters with a row the fixture replaces.
            let hold = state
                .sessions
                .hold_account(account.id, tokio::time::Instant::now())
                .map_err(|refused| match refused {
                    lobby::HoldError::HasSession => bad("the account has a session: sign it out first"),
                    lobby::HoldError::Held => bad("another fixture is being applied to the account"),
                })?;
            // The world may still hold a session the lobby let go: in the world, or leaving with its final save late
            // (council J3: `players.list` no longer shows that one). Its save must not land on a row the fixture
            // replaces.
            let held = state
                .world_sessions
                .holds_account(account.id)
                .await
                .map_err(|_| CommandError::Refused("a shard did not answer; try again"))?;
            if held {
                return Err(bad(
                    "the world still holds a session of the account (in the world, or leaving with its last save): \
                     try again once it left",
                ));
            }
            for character in &mut characters {
                character.account = account.id;
            }
            (ReplaceAccount::Existing(account.id), Some(hold))
        }
        None => {
            let password = fixture
                .password
                .as_deref()
                .ok_or(bad("a new account needs a password"))?;
            if !password_allowed(password) {
                return Err(bad("the password is not one a client can send"));
            }
            let credential = state
                .hasher
                .hash(&ClientPasswordDigest::from_password(password))
                .await
                .map_err(|_| CommandError::Refused("hashing the password failed"))?;
            let account = NewAccount {
                login,
                credential,
                role,
                status: AccountStatus::Active,
            };
            (ReplaceAccount::New(account), None)
        }
    };
    let created = matches!(target, ReplaceAccount::New(_));
    // The account, the slots' deletions and the new characters in one step: all or nothing. Each character is saved
    // once (version 1), so the world puts it where the fixture says rather than on the start of a new character.
    let replaced = repos
        .characters
        .replace_characters(target, characters, 1, Timestamp::now())
        .await
        .map_err(|error| match error {
            ReplaceCharactersError::LoginTaken => bad("the account was created in the meantime: apply it again"),
            ReplaceCharactersError::NameTaken => bad("a character's name is taken by another character"),
            ReplaceCharactersError::SlotTwice => bad("two characters of the fixture take one slot"),
            ReplaceCharactersError::Repo(error) => failed(error),
        })?;
    let answer: Vec<Value> = replaced
        .characters
        .iter()
        .map(|c| json!({ "slot": c.slot.get(), "character": c.id.get(), "name": c.name.as_str() }))
        .collect();
    Ok(json!({
        "account": replaced.account.get(),
        "created": created,
        "characters": answer,
    }))
}

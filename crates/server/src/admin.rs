//! The server's part of the commands (`docs/spec/toolkit/commands.md`): the commands whose state is the server's
//! (the content it loaded, the accounts, the log), and the front ends' start: the command set, the `$` lines, MCP.

use crate::logs::LogRing;
use control::http::{HttpConfig, HttpLimits, RunningMcp, Token};
use control::mcp::Mcp;
use control::{Availability, Caller, CommandsBuilder, Control, Dispatch, HostCall, HostFuture, HostSpec, Mode};
use game_api::{Access, Args, CommandError, Param, ParamKind, Role as CommandRole};
use ids::{CharacterSlot, Gender, HairColor, HairStyle, MapId};
use lobby::rules::password_allowed;
use persistence::{
    AccountStatus, CharacterName, ClientPasswordDigest, CredentialHasher, LoginName, NewAccount, NewCharacter,
    Position, ReplaceAccount, ReplaceCharactersError, Repositories, Role, StartingValues, Timestamp,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::future::Future;
use std::net::SocketAddr;
use std::path::PathBuf;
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
    /// Where it was loaded from.
    pub content_path: PathBuf,
    /// The accounts and characters.
    pub repos: Repositories,
    /// Hashes a fixture's password.
    pub hasher: CredentialHasher,
    /// The log's recent lines.
    pub logs: Arc<LogRing>,
    /// The way to the shards (a fixture checks that nobody plays the account).
    pub dispatch: Arc<dyn Dispatch>,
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
            name: "content.status",
            aliases: &[],
            summary: "The content the world runs: its version, its folder, how many maps and portals, the bytes of \
                      its grids.",
            params: &[],
            access: Access {
                role: CommandRole::GameMaster,
                changes_state: false,
            },
            availability: Availability::Always,
        },
        content_status,
    );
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
        },
        wait_log,
    );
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

async fn content_status(state: Arc<ServerState>, _: String) -> Result<Value, CommandError> {
    let content = state.content.current();
    Ok(json!({
        "version": content.version().get(),
        "path": state.content_path.display().to_string(),
        "maps": content.maps().len(),
        "portals": content.portals().len(),
        "grid_bytes": content.grid_bytes(),
        // Live reload comes in Phase 3 (plan §7): the content a server starts with is the one it runs.
        "reload": "none",
    }))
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
        Some(_) => return Err(bad("a character's class must be adventurer or martial_artist")),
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
    let world_start = content.world().start();
    let position = match (character.map, character.x, character.y) {
        (None, None, None) => Position {
            map: world_start.map,
            x: world_start.cell.x,
            y: world_start.cell.y,
        },
        (Some(map), Some(x), Some(y)) => {
            let def = content
                .map(MapId::new(map))
                .ok_or(bad("a character's map does not exist"))?;
            if !def.grid().is_walkable(content::CellPos::new(x, y)) {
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
            // The world may still hold a character whose session the lobby let go (its final save is late).
            if in_world(state.dispatch.as_ref(), account.id).await? {
                return Err(bad("a character of the account is in the world: leave first"));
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

/// Whether a character of `account` is in the world (`players.list` on every shard).
async fn in_world(dispatch: &dyn Dispatch, account: ids::AccountId) -> Result<bool, CommandError> {
    let answers = dispatch.every_shard("players.list", "", &Caller::Operator).await;
    for answer in answers {
        let players = answer.map_err(|_| CommandError::Refused("a shard did not answer; try again"))??;
        let players: Value =
            serde_json::from_str(&players).map_err(|_| CommandError::Refused("a shard answered badly"))?;
        let found = players
            .as_array()
            .is_some_and(|players| players.iter().any(|player| player["account"] == json!(account.get())));
        if found {
            return Ok(true);
        }
    }
    Ok(false)
}

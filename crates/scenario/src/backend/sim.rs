//! [`SimBackend`]: a script's world in the simulator (`testkit::sim`): the game's systems and the world's commands, as
//! the server registers them, on virtual time.

use super::sim_content::{SimContent, World, content_command};
use super::{Applied, Backend, ClientId, Entered, Mode, Setup};
use crate::error::Error;
use crate::fixture::{Fixture, FixtureError};
use content::Content;
use control::{
    Caller, CommandsBuilder, Control, Dispatch, DispatchError, GameAnswer, HostCall, HostHandler, JoinError,
    PlayerCaller, Run, ShardAnswers,
};
use game::builder;
use ids::{AccountId, ChannelId, CharacterId, CharacterSlot};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Instant;
use testkit::sim::{CommandCaller, Login, Region, Role, SessionId, SimConfig, SimError, Simulator};

/// An account the simulator holds.
#[derive(Debug)]
struct Account {
    id: AccountId,
    password: Option<String>,
    role: Role,
    /// The character of each slot.
    slots: BTreeMap<u8, CharacterId>,
}

/// A client of the script in the simulator.
#[derive(Clone, Copy, Debug)]
struct SimClient {
    session: SessionId,
    account: AccountId,
    channel: ChannelId,
    character: CharacterId,
    slot: u8,
}

/// The way from the command front end (`control::Control`) to the simulator's shards, for the `$` lines and the
/// content commands: the simulator is lent to it for one call. A player's own shard runs the command as the player,
/// the others as the operator, as the host's dispatch does (`commands.md` §3).
#[derive(Debug)]
struct SimDispatch {
    sim: Mutex<Option<Simulator>>,
    /// The content commands' world: the versions, the overlay, the staged plan.
    content: Mutex<SimContent>,
    /// Every character the script made, for the saved references of a removed map.
    characters: Mutex<Vec<CharacterId>>,
}

impl SimDispatch {
    /// A content command's handler: its arguments read by the host's parser, run on the lent simulator.
    fn content_handler(dispatch: &Arc<Self>, registry: &Arc<game_api::Registry>, name: &'static str) -> HostHandler {
        let (dispatch, registry) = (Arc::clone(dispatch), Arc::clone(registry));
        Arc::new(move |call: HostCall| {
            let answer = dispatch.run_content(name, &call, &registry);
            Box::pin(core::future::ready(answer))
        })
    }

    fn run_content(
        &self,
        name: &'static str,
        call: &HostCall,
        registry: &game_api::Registry,
    ) -> Result<String, game_api::CommandError> {
        let read = runtime::content_answers::ContentCall::read(name, &call.args)?;
        let caller = match &call.caller {
            Caller::Operator => "operator".to_owned(),
            Caller::Player(player) => player.name.to_string(),
        };
        let mut lent = self.sim.lock().unwrap_or_else(PoisonError::into_inner);
        let sim = lent
            .as_mut()
            .ok_or(game_api::CommandError::Refused("the simulator is not built"))?;
        let characters = self.characters.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let world = World {
            sim,
            registry,
            characters: &characters,
        };
        let answer = self
            .content
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .command(read, &caller, world);
        Ok(answer.to_string())
    }
}

impl Dispatch for SimDispatch {
    fn every_shard<'a>(&'a self, name: &'a str, args: &'a str, caller: &'a Caller) -> ShardAnswers<'a> {
        let mut lent = self.sim.lock().unwrap_or_else(PoisonError::into_inner);
        let answers = match lent.as_mut() {
            None => vec![Err(DispatchError::Gone)],
            Some(sim) => {
                let own = match caller {
                    Caller::Player(player) => sim.shard_index(player.channel).map(|shard| (shard, player.session)),
                    Caller::Operator => None,
                };
                // As the runtime: every other shard runs it on the player's behalf, with its role.
                let others = match caller {
                    Caller::Player(player) => CommandCaller::OnBehalf(player.role),
                    Caller::Operator => CommandCaller::Operator,
                };
                (0..sim.shard_count())
                    .map(|shard| {
                        let caller = match own {
                            Some((own, session)) if own == shard => CommandCaller::Session(session),
                            _ => others,
                        };
                        sim.command_on(shard, name, args, caller)
                            .map_err(|_| DispatchError::Gone)
                    })
                    .collect()
            }
        };
        Box::pin(core::future::ready(answers))
    }
}

/// Runs a future that never waits (the simulator's dispatch answers at once) to its end.
fn run_now<F: Future>(future: F) -> Option<F::Output> {
    let mut future = core::pin::pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    match future.as_mut().poll(&mut context) {
        Poll::Ready(output) => Some(output),
        Poll::Pending => None,
    }
}

/// A script's world in the simulator. Accounts and characters are numbered from 1 in the order fixtures create them,
/// sessions in the order clients enter, so two runs of one script see the same numbers.
pub struct SimBackend {
    registry: Arc<game_api::Registry>,
    /// The command front end over the shards' commands (the `$` lines and [`Backend::command`]).
    control: Control,
    /// The lent simulator, and the content commands' world (the versions, the overlay, the staged plan).
    dispatch: Arc<SimDispatch>,
    setup: Setup,
    sim: Option<Simulator>,
    /// By login name without case (as `persistence` keeps them unique).
    accounts: BTreeMap<String, Account>,
    next_account: u64,
    next_character: u64,
    clients: Vec<SimClient>,
    /// What the content commands answered, each after the transcript entry it came at: rendered into the transcript
    /// (`content.status` is a look, and left out).
    notes: Vec<(usize, String)>,
}

impl std::fmt::Debug for SimBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SimBackend")
            .field("setup", &self.setup)
            .finish_non_exhaustive()
    }
}

/// Why the simulator's world cannot be built.
#[derive(Debug)]
pub enum BuildError {
    /// The systems' registrations conflict.
    Registry(game_api::RegistryErrors),
    /// The commands conflict.
    Commands(String),
}

impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Registry(errors) => write!(f, "the systems do not register: {errors:?}"),
            Self::Commands(errors) => write!(f, "the commands do not register: {errors}"),
        }
    }
}

impl std::error::Error for BuildError {}

impl SimBackend {
    /// The game's systems with the world's commands, as `server` registers them (`docs/spec/toolkit/commands.md`
    /// §1), on `content`, read from `folder` if given (`content.apply` reads it again, as a server's rescan does).
    ///
    /// # Errors
    /// [`BuildError`] when the registrations conflict (a bug).
    pub fn new(content: Arc<Content>, folder: Option<PathBuf>) -> Result<Self, BuildError> {
        let mut systems = builder();
        systems.add(runtime::WORLD_COMMANDS, runtime::register_world_commands);
        let registry = Arc::new(systems.build().map_err(BuildError::Registry)?);
        let dispatch = Arc::new(SimDispatch {
            sim: Mutex::new(None),
            content: Mutex::new(SimContent::new(&content, folder)),
            characters: Mutex::new(Vec::new()),
        });
        let mut commands = CommandsBuilder::new(control::Mode::Development);
        commands.shard_commands(&registry);
        // The content commands as the server registers them (its specs: names, alias, parameters, roles, modes).
        for spec in runtime::content_answers::content_specs() {
            commands.host(
                "runtime",
                spec,
                SimDispatch::content_handler(&dispatch, &registry, spec.name),
            );
        }
        let commands = commands.build().map_err(|errors| {
            BuildError::Commands(errors.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "))
        })?;
        let control = Control::new(commands, Arc::clone(&dispatch) as Arc<dyn Dispatch>);
        Ok(Self {
            notes: Vec::new(),
            registry,
            control,
            dispatch,
            setup: Setup::default(),
            sim: None,
            accounts: BTreeMap::new(),
            next_account: 1,
            next_character: 1,
            clients: Vec::new(),
        })
    }

    /// The simulator, built on first use from the setup.
    fn sim(&mut self) -> &mut Simulator {
        // The version the world runs, from the store: no other reference to the start's version is kept (a script's
        // world releases it as a server does, `retain` permitting).
        let (dispatch, registry, setup) = (&self.dispatch, &self.registry, self.setup);
        self.sim.get_or_insert_with(|| {
            let content = Arc::clone(
                dispatch
                    .content
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .current(),
            );
            let config = SimConfig {
                channels: (1..=setup.channels).map(ChannelId::new).collect(),
                shards: usize::from(setup.channels.min(2)),
                seed: setup.seed,
                ..SimConfig::default()
            };
            let mut sim = Simulator::new(content, Arc::clone(registry), &config);
            sim.mark_join_ends(super::JOIN_END);
            sim
        })
    }

    fn session(&self, client: ClientId) -> Result<SessionId, Error> {
        self.clients
            .get(client)
            .map(|client| client.session)
            .ok_or_else(|| Error::Usage(format!("no client {client}")))
    }

    /// Whether a client of `account` is in the world.
    fn playing(&self, account: AccountId) -> bool {
        let sim = self.sim.as_ref();
        self.clients
            .iter()
            .any(|client| client.account == account && sim.is_some_and(|sim| !sim.is_closed(client.session)))
    }

    /// Whether a character other than those of `except`'s replaced slots has `name`, without case.
    fn name_taken(&self, name: &str, except: Option<(AccountId, &[u8])>) -> bool {
        let Some(sim) = self.sim.as_ref() else {
            return false;
        };
        self.accounts.values().any(|account| {
            account.slots.iter().any(|(slot, id)| {
                let replaced = except.is_some_and(|(of, slots)| of == account.id && slots.contains(slot));
                !replaced && sim.store().get(*id).is_some_and(|c| c.name.eq_ignore_ascii_case(name))
            })
        })
    }
}

impl SimBackend {
    fn name_of(sim: &Simulator, character: CharacterId) -> String {
        sim.store()
            .get(character)
            .map_or_else(String::new, |c| c.name.to_string())
    }

    /// A client enters with `login` and the character of `slot`.
    fn enter_session(&mut self, login: Login, slot: u8) -> Result<Entered, Error> {
        let sim = self.sim();
        let session = sim.enter_from(login, CharacterSlot::new(slot))?;
        let name = Self::name_of(sim, login.character);
        self.clients.push(SimClient {
            session,
            account: login.account,
            channel: login.channel,
            character: login.character,
            slot,
        });
        Ok(Entered {
            client: self.clients.len() - 1,
            account: login.account.get(),
            character: login.character.get(),
            name,
            received: Vec::new(),
        })
    }

    /// Runs the `$` lines the shards took out since the last call, in order, and sends each answer to its client.
    fn run_command_lines(&mut self) -> Result<(), Error> {
        // The simulator knows the line that runs ([`Simulator::begin_line`]): the number only fills the caller.
        let mut line_number = 0;
        for (session, line) in self.sim().take_command_lines() {
            let Some(client) = self.clients.iter().find(|client| client.session == session).copied() else {
                // No client of the script: nothing runs or is answered.
                continue;
            };
            let role = self
                .accounts
                .values()
                .find(|account| account.id == client.account)
                .map_or(Role::Player, |account| account.role);
            let name = self
                .sim()
                .store()
                .get(client.character)
                .map_or_else(|| "".into(), |character| character.name.clone());
            line_number += 1;
            let caller = PlayerCaller {
                session,
                channel: client.channel,
                role,
                name,
                line: line_number,
            };
            self.sim().begin_line(session);
            *self.dispatch.sim.lock().unwrap_or_else(PoisonError::into_inner) = self.sim.take();
            let answer = run_now(self.control.game_line(caller, &line));
            self.sim = self.dispatch.sim.lock().unwrap_or_else(PoisonError::into_inner).take();
            let answer = answer.unwrap_or_else(|| GameAnswer::failed(&format!("{line}: waits for the host")));
            let packets = runtime::answer_packets(client.character, &answer);
            self.sim().answer_line(session, &packets)?;
        }
        Ok(())
    }
}

impl SimBackend {
    /// Runs a content command through the command front end, as MCP runs it live (its arguments checked against its
    /// parameters, then read by the host's parser); its answer, noted in the transcript where it ran (but
    /// `content.status`'s).
    fn content_command(&mut self, dotted: &'static str, args: &Map<String, Value>) -> Result<Value, Error> {
        let sim = self.sim();
        let at = sim.transcript().entries().len();
        let time = sim.now().as_millis();
        *self.dispatch.sim.lock().unwrap_or_else(PoisonError::into_inner) = self.sim.take();
        let answer = run_now(self.control.call_json(dotted, args));
        self.sim = self.dispatch.sim.lock().unwrap_or_else(PoisonError::into_inner).take();
        let text = answer
            .unwrap_or(Err(control::CallError::Command(game_api::CommandError::Refused(
                "waits for the host",
            ))))
            .map_err(|error| Error::Command {
                name: dotted.to_owned(),
                message: error.to_string(),
            })?;
        let answer: Value = serde_json::from_str(&text).map_err(|_| Error::NotJson(dotted.to_owned()))?;
        if dotted != "content.status" {
            let line = format!("[{:>5}.{:03}] {dotted} {answer}", time / 1000, time % 1000);
            self.notes.push((at, line));
        }
        Ok(answer)
    }

    /// Every character the script made (the current ones of every account's slots), for the content commands.
    fn note_characters(&self) {
        let characters = self
            .accounts
            .values()
            .flat_map(|account| account.slots.values().copied())
            .collect();
        *self.dispatch.characters.lock().unwrap_or_else(PoisonError::into_inner) = characters;
    }
}

/// The transcript with each note before the entry it came at (notes at the end after every entry). One transcript
/// line per entry: a packet line holds no line break.
fn with_notes(transcript: &str, notes: &[(usize, String)]) -> String {
    let mut text =
        String::with_capacity(transcript.len() + notes.iter().map(|(_, note)| note.len() + 1).sum::<usize>());
    let mut notes = notes.iter().peekable();
    for (index, line) in transcript.lines().enumerate() {
        while let Some((_, note)) = notes.next_if(|(at, _)| *at <= index) {
            text.push_str(note);
            text.push('\n');
        }
        text.push_str(line);
        text.push('\n');
    }
    for (_, note) in notes {
        text.push_str(note);
        text.push('\n');
    }
    text
}

fn refused(why: &'static str) -> Error {
    Error::Fixture(FixtureError::Invalid(why))
}

impl Backend for SimBackend {
    fn mode(&self) -> Mode {
        Mode::Simulator
    }

    fn setup(&mut self, setup: Setup) -> Result<(), Error> {
        if self.sim.is_some() {
            return Err(Error::Usage("setup comes before anything else".into()));
        }
        self.setup = setup;
        Ok(())
    }

    /// `fixture.apply`'s rules, in its order (`docs/spec/toolkit/commands.md` §10): everything is checked before
    /// anything is written, so a refused fixture leaves no account and no numbers used.
    fn apply(&mut self, fixture: &Fixture) -> Result<Applied, Error> {
        self.sim();
        let key = fixture.account.to_ascii_lowercase();
        let existing = self.accounts.get(&key);
        let role = fixture.check_account(existing.is_none())?;
        let existing = match existing {
            Some(account) if fixture.role.is_some() && account.role != role => {
                return Err(refused("the account exists with another role"));
            }
            Some(account) => Some(account.id),
            None => None,
        };
        let replaced: Vec<u8> = fixture.characters.iter().map(|c| c.slot).collect();
        let mut records = Vec::with_capacity(fixture.characters.len());
        // The fixture's items take the simulator's next numbers, as the database's sequence gives them.
        let mut next_item = self.sim().next_item_id();
        for (offset, character) in (0..).zip(&fixture.characters) {
            let id = CharacterId::new(self.next_character + offset);
            let current = Arc::clone(
                self.dispatch
                    .content
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .current(),
            );
            records.push(character.record(id, next_item, &current)?);
            next_item += character.items.len() as u64;
        }
        if existing.is_some_and(|account| self.playing(account)) {
            return Err(refused("a character of the account is in the world: leave first"));
        }
        for (index, record) in records.iter().enumerate() {
            let twice = records[..index]
                .iter()
                .any(|r| r.name.eq_ignore_ascii_case(&record.name));
            let except = existing.map(|account| (account, replaced.as_slice()));
            if twice || self.name_taken(&record.name, except) {
                return Err(refused("a character could not be created (its name is taken?)"));
            }
        }

        // Checked: now written.
        let account = existing.unwrap_or_else(|| {
            let id = AccountId::new(self.next_account);
            self.next_account += 1;
            self.accounts.insert(
                key.clone(),
                Account {
                    id,
                    password: fixture.password.clone(),
                    role,
                    slots: BTreeMap::new(),
                },
            );
            id
        });
        self.next_character += records.len() as u64;
        self.sim().use_item_ids(next_item);
        let mut slots = Vec::with_capacity(records.len());
        for (character, record) in fixture.characters.iter().zip(records) {
            slots.push((character.slot, record.id));
            self.sim().store_mut().insert(record);
        }
        if let Some(stored) = self.accounts.get_mut(&key) {
            stored.slots.extend(slots);
        }
        self.note_characters();
        Ok(Applied { account: account.get() })
    }

    fn enter(&mut self, fixture: &Fixture, slot: u8, channel: u8) -> Result<Entered, Error> {
        let key = fixture.account.to_ascii_lowercase();
        let account = self
            .accounts
            .get(&key)
            .ok_or_else(|| Error::LoginRefused(format!("no account {}", fixture.account)))?;
        if account.password != fixture.password {
            return Err(Error::LoginRefused("the password differs from the account's".into()));
        }
        let (id, role) = (account.id, account.role);
        let character = *account
            .slots
            .get(&slot)
            .ok_or_else(|| Error::Usage(format!("{} has no character in slot {slot}", fixture.account)))?;
        if self.playing(id) {
            return Err(Error::LoginRefused("the account is already in the world".into()));
        }
        let login = Login {
            account: id,
            role,
            character,
            channel: ChannelId::new(channel),
            region: Region::English,
        };
        self.enter_session(login, slot)
    }

    /// The simulator carried the move out as the host does (`testkit::sim`: `mz` and `it` after the save, then the
    /// connection's end); the client enters the target channel with the same account, character and slot, as the
    /// lobby's `DAC` takes it there.
    fn follow(&mut self, client: ClientId) -> Result<(Entered, u8), Error> {
        let old = *self
            .clients
            .get(client)
            .ok_or_else(|| Error::Usage(format!("no client {client}")))?;
        let sim = self.sim();
        sim.moved_to(old.session)
            .ok_or_else(|| Error::NoMove(Self::name_of(sim, old.character)))?;
        // The ticket is used by the `DAC` that follows the move, before the world entry, as the lobby takes it.
        let channel = sim
            .claim_move(old.session)
            .ok_or_else(|| Error::TicketUsed(Self::name_of(sim, old.character)))?;
        let role = self
            .accounts
            .values()
            .find(|account| account.id == old.account)
            .map_or(Role::Player, |account| account.role);
        let login = Login {
            account: old.account,
            role,
            character: old.character,
            channel,
            region: Region::English,
        };
        Ok((self.enter_session(login, old.slot)?, channel.get()))
    }

    /// The line goes to the world as the client's packet; a `$` line is taken out on the way, as the host does, and
    /// runs through the command front end (`control::Control::game_line`: its parser, role check and answer), whose
    /// answer comes back as `say` lines (`runtime::answer_packets`), as live.
    fn send(&mut self, client: ClientId, line: &str) -> Result<(), Error> {
        let session = self.session(client)?;
        self.sim().send(session, &[line])?;
        self.run_command_lines()
    }

    fn receive(&mut self, client: ClientId, _: Instant, into: &mut VecDeque<String>) -> Result<bool, Error> {
        let session = self.session(client)?;
        let lines = self.sim().received(session)?;
        let any = !lines.is_empty();
        into.extend(lines);
        Ok(any)
    }

    fn is_closed(&self, client: ClientId) -> bool {
        match (self.sim.as_ref(), self.clients.get(client)) {
            (Some(sim), Some(client)) => sim.is_closed(client.session),
            _ => true,
        }
    }

    fn leave(&mut self, client: ClientId) -> Result<(), Error> {
        let session = self.session(client)?;
        Ok(self.sim().disconnect(session)?)
    }

    /// A shard command, as a host runs it: on every shard, the answers joined by its reach (`commands.md` §3); a
    /// content command as the host's content service answers it ([`SimContent`]), noted in the transcript.
    fn command(&mut self, name: &str, args: Map<String, Value>) -> Result<Value, Error> {
        if let Some(dotted) = content_command(name) {
            return self.content_command(dotted, &args);
        }
        // The economy's host commands, on the simulator's store (`runtime`'s `audit.check`, `audit.realm` and
        // `saves.fail`).
        match name {
            "audit.check" | "audit" | "audit_check" => {
                let player = args
                    .get("player")
                    .and_then(Value::as_str)
                    .ok_or_else(|| Error::Command {
                        name: "audit.check".to_owned(),
                        message: "usage: audit.check <character>".to_owned(),
                    })?;
                let report = self.sim().store().audit(player).ok_or_else(|| Error::Command {
                    name: "audit.check".to_owned(),
                    message: game_api::CommandError::NotFound("character").to_string(),
                })?;
                return serde_json::from_str(&report.to_json()).map_err(|_| Error::NotJson("audit.check".to_owned()));
            }
            "audit.realm" | "audit_realm" => {
                let report = self.sim().store().audit_realm();
                return serde_json::from_str(&report.to_json()).map_err(|_| Error::NotJson("audit.realm".to_owned()));
            }
            "saves.fail" | "saves_fail" => {
                let count = args
                    .get("count")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|&n| n <= 100)
                    .ok_or_else(|| Error::Command {
                        name: "saves.fail".to_owned(),
                        message: "usage: saves.fail <count> (0 to 100)".to_owned(),
                    })?;
                self.sim().store_mut().fail_next(count);
                return Ok(serde_json::json!({ "failing": count }));
            }
            _ => {}
        }
        let commands = self.control.commands();
        let command = commands
            .get(name)
            .or_else(|| commands.by_tool(name))
            .ok_or_else(|| Error::NotInSimulator(name.to_owned()))?;
        let (dotted, params) = (command.name, command.params);
        let Run::Shard(reach) = command.run else {
            return Err(Error::NotInSimulator(dotted.to_owned()));
        };
        let keyed = control::args::from_json(params, &args).map_err(|error| Error::Command {
            name: dotted.to_owned(),
            message: format!("{error}; usage: {}", control::args::usage(dotted, params)),
        })?;
        let sim = self.sim();
        let answers = (0..sim.shard_count())
            // A shard that does not answer is stopped (the simulator never makes one busy).
            .map(|shard| {
                sim.command_on(shard, dotted, &keyed, CommandCaller::Operator)
                    .map_err(|_| DispatchError::Gone)
            })
            .collect();
        let text = control::join(reach, answers).map_err(|error| Error::Command {
            name: dotted.to_owned(),
            message: match error {
                JoinError::Command(error) => error.to_string(),
                JoinError::Dispatch(error) => error.to_string(),
                JoinError::NotAList => "a shard answered a malformed list".to_owned(),
            },
        })?;
        serde_json::from_str(&text).map_err(|_| Error::NotJson(dotted.to_owned()))
    }

    /// One jump, as a live server's `time.advance` moves its clock (not the simulator's stepping to each deadline),
    /// answered once nothing is due any more; work still due after the drain's batches is the live command's error.
    fn advance(&mut self, ms: u64) -> Result<u64, Error> {
        let sim = self.sim();
        match sim.jump(ms) {
            Ok(()) => Ok(sim.now().as_millis()),
            Err(SimError::Unsettled) => Err(Error::Command {
                name: "time.advance".to_owned(),
                message: control::CallError::Command(game_api::CommandError::Refused(runtime::UNSETTLED)).to_string(),
            }),
            Err(error) => Err(error.into()),
        }
    }

    fn now(&mut self) -> Result<u64, Error> {
        Ok(self.sim().now().as_millis())
    }

    fn finish(&mut self) -> Result<Option<String>, Error> {
        let transcript = self.sim().transcript().render();
        Ok(Some(with_notes(&transcript, &self.notes)))
    }
}

#[cfg(test)]
mod tests {
    use super::with_notes;

    /// A note goes before the entry it came at, notes at one place in their order, and those after every entry last.
    #[test]
    fn notes_go_where_they_came() {
        let transcript = "[    0.000] #1 < a\n[    0.000] #1 < b\n";
        let notes = [
            (0, "first".to_owned()),
            (1, "second".to_owned()),
            (1, "third".to_owned()),
            (2, "last".to_owned()),
        ];
        assert_eq!(
            with_notes(transcript, &notes),
            "first\n[    0.000] #1 < a\nsecond\nthird\n[    0.000] #1 < b\nlast\n"
        );
        assert_eq!(with_notes(transcript, &[]), transcript);
    }
}

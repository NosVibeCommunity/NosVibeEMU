//! [`SimBackend`]: a script's world in the simulator (`testkit::sim`): the game's systems and the world's commands, as
//! the server registers them, on virtual time.

use super::{Applied, Backend, ClientId, Entered, Mode, Setup};
use crate::error::Error;
use crate::fixture::{Fixture, FixtureError};
use content::Content;
use control::{Commands, CommandsBuilder, DispatchError, JoinError, Run};
use game::builder;
use ids::{AccountId, ChannelId, CharacterId};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::Instant;
use testkit::sim::{CommandCaller, Login, Region, Role, SessionId, SimConfig, Simulator};

/// An account the simulator holds.
#[derive(Debug)]
struct Account {
    id: AccountId,
    password: Option<String>,
    role: Role,
    /// The character of each slot.
    slots: BTreeMap<u8, CharacterId>,
}

/// A script's world in the simulator. Accounts and characters are numbered from 1 in the order fixtures create them,
/// sessions in the order clients enter, so two runs of one script see the same numbers.
pub struct SimBackend {
    content: Arc<Content>,
    registry: Arc<game_api::Registry>,
    commands: Commands,
    setup: Setup,
    sim: Option<Simulator>,
    /// By login name without case (as `persistence` keeps them unique).
    accounts: BTreeMap<String, Account>,
    next_account: u64,
    next_character: u64,
    clients: Vec<(SessionId, AccountId)>,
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
    /// §1), on `content`.
    ///
    /// # Errors
    /// [`BuildError`] when the registrations conflict (a bug).
    pub fn new(content: Arc<Content>) -> Result<Self, BuildError> {
        let mut systems = builder();
        systems.add(runtime::WORLD_COMMANDS, runtime::register_world_commands);
        let registry = Arc::new(systems.build().map_err(BuildError::Registry)?);
        let mut commands = CommandsBuilder::new(control::Mode::Development);
        commands.shard_commands(&registry);
        let commands = commands.build().map_err(|errors| {
            BuildError::Commands(errors.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "))
        })?;
        Ok(Self {
            content,
            registry,
            commands,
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
        let (content, registry, setup) = (&self.content, &self.registry, self.setup);
        self.sim.get_or_insert_with(|| {
            let config = SimConfig {
                channels: (1..=setup.channels).map(ChannelId::new).collect(),
                shards: usize::from(setup.channels.min(2)),
                seed: setup.seed,
                ..SimConfig::default()
            };
            Simulator::new(Arc::clone(content), Arc::clone(registry), &config)
        })
    }

    fn session(&self, client: ClientId) -> Result<SessionId, Error> {
        self.clients
            .get(client)
            .map(|(session, _)| *session)
            .ok_or_else(|| Error::Usage(format!("no client {client}")))
    }

    /// Whether a client of `account` is in the world.
    fn playing(&self, account: AccountId) -> bool {
        let sim = self.sim.as_ref();
        self.clients
            .iter()
            .any(|(session, of)| *of == account && sim.is_some_and(|sim| !sim.is_closed(*session)))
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

    /// `fixture.apply`'s rules, in its order (`docs/spec/toolkit/commands.md` §10).
    fn apply(&mut self, fixture: &Fixture) -> Result<Applied, Error> {
        self.sim();
        let key = fixture.account.to_ascii_lowercase();
        let existing = self.accounts.get(&key);
        let role = fixture.check_account(existing.is_none())?;
        let account = match existing {
            Some(account) => {
                if fixture.role.is_some() && account.role != role {
                    return Err(refused("the account exists with another role"));
                }
                account.id
            }
            None => {
                let id = AccountId::new(self.next_account);
                self.next_account += 1;
                let account = Account {
                    id,
                    password: fixture.password.clone(),
                    role,
                    slots: BTreeMap::new(),
                };
                self.accounts.insert(key.clone(), account);
                id
            }
        };
        let replaced: Vec<u8> = fixture.characters.iter().map(|c| c.slot).collect();
        let mut records = Vec::with_capacity(fixture.characters.len());
        for (offset, character) in (0..).zip(&fixture.characters) {
            let id = CharacterId::new(self.next_character + offset);
            records.push(character.record(id, &self.content)?);
        }
        if self.playing(account) {
            return Err(refused("a character of the account is in the world: leave first"));
        }
        for (index, record) in records.iter().enumerate() {
            let twice = records[..index]
                .iter()
                .any(|r| r.name.eq_ignore_ascii_case(&record.name));
            if twice || self.name_taken(&record.name, Some((account, &replaced))) {
                return Err(refused("a character could not be created (its name is taken?)"));
            }
        }
        self.next_character += records.len() as u64;
        let mut slots = Vec::with_capacity(records.len());
        for (character, record) in fixture.characters.iter().zip(records) {
            slots.push((character.slot, record.id));
            self.sim().store_mut().insert(record);
        }
        if let Some(stored) = self.accounts.get_mut(&key) {
            stored.slots.extend(slots);
        }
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
        let sim = self.sim();
        let session = sim.enter(login)?;
        let name = sim
            .store()
            .get(character)
            .map_or_else(String::new, |c| c.name.to_string());
        self.clients.push((session, id));
        Ok(Entered {
            client: self.clients.len() - 1,
            account: id.get(),
            character: character.get(),
            name,
            received: Vec::new(),
        })
    }

    fn send(&mut self, client: ClientId, line: &str) -> Result<(), Error> {
        let session = self.session(client)?;
        Ok(self.sim().send(session, &[line])?)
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
            (Some(sim), Some((session, _))) => sim.is_closed(*session),
            _ => true,
        }
    }

    fn leave(&mut self, client: ClientId) -> Result<(), Error> {
        let session = self.session(client)?;
        Ok(self.sim().disconnect(session)?)
    }

    /// A shard command, as a host runs it: on every shard, the answers joined by its reach (`commands.md` §3).
    fn command(&mut self, name: &str, args: Map<String, Value>) -> Result<Value, Error> {
        let command = self
            .commands
            .get(name)
            .or_else(|| self.commands.by_tool(name))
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

    fn advance(&mut self, ms: u64) -> Result<u64, Error> {
        let sim = self.sim();
        sim.advance(ms)?;
        Ok(sim.now().as_millis())
    }

    fn now(&mut self) -> Result<u64, Error> {
        Ok(self.sim().now().as_millis())
    }

    fn finish(&mut self) -> Result<Option<String>, Error> {
        Ok(Some(self.sim().transcript().render()))
    }
}

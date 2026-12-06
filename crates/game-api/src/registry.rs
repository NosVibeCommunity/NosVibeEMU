//! Registration: how a system tells the engine what it handles. Each system crate has one function,
//! `pub fn register(r: &mut Registrar<'_>)`; the `game` crate calls them all in a fixed order and builds the
//! [`Registry`] the shards run on.

use crate::command::{CommandSpec, Param, is_command_name};
use crate::ctx::Ctx;
use crate::event::{Event, EventKind};
use crate::reconcile::{Checker, EngineReads, Reconciler, ReconcilerEntry};
use crate::slot::{MapJoinSlot, WorldEntrySlot};
use content::reload::{ContentPart, ReadDeclaration, ReloadPolicy};
use content::{CellPos, Declared, Place};
use core::any::TypeId;
use core::fmt;
use ids::MapId;
use proto::DecodeError;
use world::{MapInstanceId, PlayerKey};

/// Why a packet handler did nothing. The engine counts these and moves on: the reference server ignores packets it
/// cannot read or that make no sense in the player's state, and so does the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PacketError {
    /// The line is not a packet of the handler's kind.
    Malformed(DecodeError),
    /// The packet makes no sense now (the player is between maps, sitting, ...).
    NotNow,
}

impl From<DecodeError> for PacketError {
    fn from(error: DecodeError) -> Self {
        Self::Malformed(error)
    }
}

/// A system's registration function: `pub fn register(r: &mut Registrar<'_>)` in its crate.
pub type Register = fn(&mut Registrar<'_>);

/// Handles one client packet: the player who sent it, and the whole line (header first). Decode it with
/// [`crate::decode`].
pub type PacketHandler = for<'s> fn(&mut Ctx<'s>, PlayerKey, &str) -> Result<(), PacketError>;
/// Sends one slot of the entry sequence to a player.
pub type SlotContributor = for<'s> fn(&mut Ctx<'s>, PlayerKey);
/// Runs when an event of its kind happens.
pub type EventHandler = for<'s> fn(&mut Ctx<'s>, &Event);
/// Runs on every tick of an active map instance.
pub type TickHandler = for<'s> fn(&mut Ctx<'s>, MapInstanceId);
/// Chooses where a player entering the world stands; the engine falls back to the safe place when the answer is not
/// a walkable cell of an existing map.
pub type PlacementHandler = for<'s> fn(&mut Ctx<'s>, PlayerKey, Arrival) -> Place;

/// What the engine knows of a player entering the world, for the placement ([`PlacementHandler`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arrival {
    /// The map stored for the character.
    pub map: MapId,
    /// The cell stored for the character (maybe not walkable, maybe outside the grid).
    pub cell: CellPos,
    /// Whether the world never saved the character (a new character: its stored save version is 0).
    pub never_saved: bool,
}

/// A registration the [`RegistryBuilder`] refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegistryError {
    /// Two systems have the same name.
    DuplicateSystem(&'static str),
    /// A header that is empty or holds a space.
    BadHeader {
        /// The system.
        system: &'static str,
        /// The header.
        header: &'static str,
    },
    /// Two handlers for one packet header.
    DuplicatePacket {
        /// The header.
        header: &'static str,
        /// The system that registered it first.
        first: &'static str,
        /// The system that registered it again.
        second: &'static str,
    },
    /// Two contributors for one world entry slot.
    DuplicateWorldEntrySlot {
        /// The slot.
        slot: WorldEntrySlot,
        /// The system that registered it first.
        first: &'static str,
        /// The system that registered it again.
        second: &'static str,
    },
    /// Two contributors for one map join slot.
    DuplicateMapJoinSlot {
        /// The slot.
        slot: MapJoinSlot,
        /// The system that registered it first.
        first: &'static str,
        /// The system that registered it again.
        second: &'static str,
    },
    /// A command whose name or alias is taken (by a name or an alias) or malformed
    /// ([`crate::command::is_command_name`]).
    BadCommand {
        /// The name or alias.
        name: &'static str,
        /// The system.
        system: &'static str,
    },
    /// A command whose parameters do not make one argument line: a name that is malformed or taken twice, a rest of
    /// the line ([`crate::ParamKind::is_rest`]) that is not last, or a required parameter after one that may be left
    /// out (a `$` line could not leave it out).
    BadParams {
        /// The command.
        command: &'static str,
        /// The parameter.
        param: &'static str,
    },
    /// Two placement handlers.
    DuplicatePlacement {
        /// The system that registered it first.
        first: &'static str,
        /// The system that registered it again.
        second: &'static str,
    },
    /// A system registered a second declaration of what it reads ([`Registrar::reads`]): one type says it all.
    TwoDeclarations {
        /// The system.
        system: &'static str,
    },
    /// A system declares a part `Reconcile` and registers no reconciler for it.
    MissingReconciler {
        /// The system.
        system: &'static str,
        /// The part.
        part: ContentPart,
    },
    /// A system registers a reconciler of a part its declaration does not say `Reconcile` (or registers it twice).
    UnexpectedReconciler {
        /// The system.
        system: &'static str,
        /// The part.
        part: ContentPart,
    },
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateSystem(system) => write!(f, "system `{system}` is registered twice"),
            Self::BadHeader { system, header } => {
                write!(
                    f,
                    "system `{system}`: packet header {header:?} is empty or holds a space"
                )
            }
            Self::DuplicatePacket { header, first, second } => {
                write!(f, "packet `{header}` is handled by `{first}` and `{second}`")
            }
            Self::DuplicateWorldEntrySlot { slot, first, second } => {
                write!(f, "world entry slot {slot:?} is filled by `{first}` and `{second}`")
            }
            Self::DuplicateMapJoinSlot { slot, first, second } => {
                write!(f, "map join slot {slot:?} is filled by `{first}` and `{second}`")
            }
            Self::BadCommand { name, system } => {
                write!(f, "system `{system}`: command name {name:?} is taken or malformed")
            }
            Self::BadParams { command, param } => {
                write!(
                    f,
                    "command `{command}`: parameter {param:?} is malformed, taken or out of order"
                )
            }
            Self::DuplicatePlacement { first, second } => {
                write!(f, "the placement is registered by `{first}` and `{second}`")
            }
            Self::TwoDeclarations { system } => {
                write!(f, "system `{system}` registers two declarations of what it reads")
            }
            Self::MissingReconciler { system, part } => {
                write!(
                    f,
                    "system `{system}` declares {part:?} `Reconcile` without a reconciler"
                )
            }
            Self::UnexpectedReconciler { system, part } => write!(
                f,
                "system `{system}` registers a reconciler of {part:?} it does not declare `Reconcile`, or two"
            ),
        }
    }
}

impl std::error::Error for RegistryError {}

/// Every registration refused by [`RegistryBuilder::build`], in the order made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegistryErrors(pub Vec<RegistryError>);

impl fmt::Display for RegistryErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (n, error) in self.0.iter().enumerate() {
            if n > 0 {
                f.write_str("; ")?;
            }
            fmt::Display::fmt(error, f)?;
        }
        Ok(())
    }
}

impl std::error::Error for RegistryErrors {}

/// A packet handler and the system it belongs to.
#[derive(Clone, Copy, Debug)]
pub struct PacketEntry {
    /// The system.
    pub system: &'static str,
    /// The handler.
    pub handler: PacketHandler,
}

/// A registered function and the system it belongs to.
#[derive(Clone, Copy, Debug)]
pub struct Registered<F> {
    /// The system.
    pub system: &'static str,
    /// The function.
    pub function: F,
}

/// What a system registers, gathered by [`RegistryBuilder::add`].
#[derive(Debug)]
pub struct Registrar<'b> {
    system: &'static str,
    builder: &'b mut RegistryBuilder,
}

impl Registrar<'_> {
    /// Declares what the system reads: the parts of the content and its own policy for each, as the type `R` made by
    /// `content::declare_reads!` in the system's crate (plan §7.1; the policy is the reader's: `docs/plan/phase-3.md`
    /// D37). [`Ctx::view`] gives views of `R` only, so the system reads nothing else. One declaration per system.
    pub fn reads<R: Declared>(&mut self) {
        let system = self.system;
        if self.builder.declarations.iter().any(|d| d.system == system) {
            self.builder.errors.push(RegistryError::TwoDeclarations { system });
            return;
        }
        self.builder.declarations.push(Declaration {
            system,
            reader: TypeId::of::<R>(),
            reads: R::READS,
        });
    }

    /// Registers the system's reconciler of a part it declares `Reconcile`, and the checker of the state it keeps
    /// (`None` when that state is the clients': `docs/spec/content/reload.md` §5). The registry refuses a `Reconcile`
    /// declaration without its reconciler and a reconciler without its declaration.
    pub fn reconcile(&mut self, part: ContentPart, reconcile: Reconciler, check: Option<Checker>) {
        let system = self.system;
        if self
            .builder
            .reconcilers
            .iter()
            .any(|r| r.system == system && r.part == part)
        {
            self.builder
                .errors
                .push(RegistryError::UnexpectedReconciler { system, part });
            return;
        }
        self.builder.reconcilers.push(ReconcilerEntry {
            system,
            part,
            reconcile,
            check,
        });
    }

    /// Handles the client packet with `header`.
    pub fn packet(&mut self, header: &'static str, handler: PacketHandler) {
        let system = self.system;
        if header.is_empty() || header.contains(' ') {
            self.builder.errors.push(RegistryError::BadHeader { system, header });
            return;
        }
        if let Some((_, first)) = self.builder.packets.iter().find(|(h, _)| *h == header) {
            self.builder.errors.push(RegistryError::DuplicatePacket {
                header,
                first: first.system,
                second: system,
            });
            return;
        }
        self.builder.packets.push((header, PacketEntry { system, handler }));
    }

    /// Fills a slot of the world entry.
    pub fn world_entry(&mut self, slot: WorldEntrySlot, contributor: SlotContributor) {
        let system = self.system;
        if let Some((_, first)) = self.builder.world_entry.iter().find(|(s, _)| *s == slot) {
            self.builder.errors.push(RegistryError::DuplicateWorldEntrySlot {
                slot,
                first: first.system,
                second: system,
            });
            return;
        }
        self.builder.world_entry.push((slot, registered(system, contributor)));
    }

    /// Fills a slot of the map join.
    pub fn map_join(&mut self, slot: MapJoinSlot, contributor: SlotContributor) {
        let system = self.system;
        if let Some((_, first)) = self.builder.map_join.iter().find(|(s, _)| *s == slot) {
            self.builder.errors.push(RegistryError::DuplicateMapJoinSlot {
                slot,
                first: first.system,
                second: system,
            });
            return;
        }
        self.builder.map_join.push((slot, registered(system, contributor)));
    }

    /// Runs `handler` on every event of `kind`, after the subscribers of the systems added before.
    pub fn on(&mut self, kind: EventKind, handler: EventHandler) {
        let system = self.system;
        if let Some(list) = self.builder.events.get_mut(kind.index()) {
            list.push(registered(system, handler));
        }
    }

    /// Runs `handler` on every tick of every active map instance.
    pub fn tick(&mut self, handler: TickHandler) {
        let system = self.system;
        self.builder.ticks.push(registered(system, handler));
    }

    /// Adds a command.
    pub fn command(&mut self, spec: CommandSpec) {
        let system = self.system;
        let taken = |name: &str| {
            self.builder
                .commands
                .iter()
                .any(|(_, c)| c.name == name || c.aliases.contains(&name))
        };
        let names = core::iter::once(spec.name).chain(spec.aliases.iter().copied());
        let bad = names.enumerate().find(|&(index, name)| {
            !is_command_name(name)
                || taken(name)
                || core::iter::once(spec.name)
                    .chain(spec.aliases.iter().copied())
                    .take(index)
                    .any(|earlier| earlier == name)
        });
        if let Some((_, name)) = bad {
            self.builder.errors.push(RegistryError::BadCommand { name, system });
            return;
        }
        if let Some(param) = bad_param(spec.params) {
            self.builder.errors.push(RegistryError::BadParams {
                command: spec.name,
                param,
            });
            return;
        }
        self.builder.commands.push((system, spec));
    }

    /// Adds a command for development only (D32, `docs/spec/toolkit/commands.md` §4): a server in production leaves it
    /// out of every front end, as the host's development commands (forced outcomes, test actions).
    pub fn development_command(&mut self, spec: CommandSpec) {
        let before = self.builder.commands.len();
        self.command(spec);
        if self.builder.commands.len() > before {
            self.builder.development.push(spec.name);
        }
    }

    /// Chooses where players entering the world stand (one system at most; the engine's rule otherwise).
    pub fn placement(&mut self, handler: PlacementHandler) {
        let system = self.system;
        if let Some(first) = self.builder.placement {
            self.builder.errors.push(RegistryError::DuplicatePlacement {
                first: first.system,
                second: system,
            });
            return;
        }
        self.builder.placement = Some(registered(system, handler));
    }
}

/// The first parameter of `params` that breaks the rules of [`RegistryError::BadParams`].
fn bad_param(params: &[Param]) -> Option<&'static str> {
    let mut optional_seen = false;
    for (index, param) in params.iter().enumerate() {
        let well_formed = !param.name.is_empty()
            && param
                .name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        let taken = params.iter().take(index).any(|p| p.name == param.name);
        let rest_not_last = param.kind.is_rest() && index + 1 != params.len();
        let required_after_optional = param.required && optional_seen;
        if !well_formed || taken || rest_not_last || required_after_optional {
            return Some(param.name);
        }
        optional_seen |= !param.required;
    }
    None
}

const fn registered<F>(system: &'static str, function: F) -> Registered<F> {
    Registered { system, function }
}

/// The name the engine's own content declaration ([`EngineReads`]) and its code go under.
pub const ENGINE: &str = "engine";

/// A reader's declaration, as registered: its marker type and what it lists.
#[derive(Clone, Copy, Debug)]
struct Declaration {
    system: &'static str,
    reader: TypeId,
    reads: &'static [ReadDeclaration],
}

impl Declaration {
    fn of<R: Declared>(system: &'static str) -> Self {
        Self {
            system,
            reader: TypeId::of::<R>(),
            reads: R::READS,
        }
    }
}

/// Gathers the registrations of every system, then checks and freezes them into a [`Registry`].
#[derive(Debug)]
pub struct RegistryBuilder {
    systems: Vec<&'static str>,
    declarations: Vec<Declaration>,
    reconcilers: Vec<ReconcilerEntry>,
    packets: Vec<(&'static str, PacketEntry)>,
    world_entry: Vec<(WorldEntrySlot, Registered<SlotContributor>)>,
    map_join: Vec<(MapJoinSlot, Registered<SlotContributor>)>,
    events: [Vec<Registered<EventHandler>>; EventKind::ALL.len()],
    ticks: Vec<Registered<TickHandler>>,
    commands: Vec<(&'static str, CommandSpec)>,
    /// The names of the development-only commands among `commands`.
    development: Vec<&'static str>,
    placement: Option<Registered<PlacementHandler>>,
    errors: Vec<RegistryError>,
}

impl Default for RegistryBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl RegistryBuilder {
    /// Nothing registered but the engine's own content declaration ([`EngineReads`], whose reconcilers are the
    /// shard's).
    #[must_use]
    pub fn new() -> Self {
        Self {
            systems: Vec::new(),
            declarations: vec![Declaration::of::<EngineReads>(ENGINE)],
            reconcilers: Vec::new(),
            packets: Vec::new(),
            world_entry: Vec::new(),
            map_join: Vec::new(),
            events: Default::default(),
            ticks: Vec::new(),
            commands: Vec::new(),
            development: Vec::new(),
            placement: None,
            errors: Vec::new(),
        }
    }

    /// Lets the system `name` register through `register`. The order of the calls is the order of event subscribers
    /// and ticks.
    pub fn add(&mut self, name: &'static str, register: Register) -> &mut Self {
        if self.systems.contains(&name) {
            self.errors.push(RegistryError::DuplicateSystem(name));
            return self;
        }
        self.systems.push(name);
        register(&mut Registrar {
            system: name,
            builder: self,
        });
        self
    }

    /// The registry, or every registration it refused.
    ///
    /// # Errors
    /// [`RegistryErrors`] when two systems registered the same packet, slot, command or placement, a header or a
    /// command name is malformed, a system declared its reads twice, or a `Reconcile` declaration and the reconcilers
    /// do not match.
    pub fn build(mut self) -> Result<Registry, RegistryErrors> {
        self.check_reconcilers();
        if !self.errors.is_empty() {
            return Err(RegistryErrors(self.errors));
        }
        let mut packets = self.packets;
        packets.sort_unstable_by_key(|(header, _)| *header);
        let mut world_entry = self.world_entry;
        world_entry.sort_unstable_by_key(|(slot, _)| *slot);
        let mut map_join = self.map_join;
        map_join.sort_unstable_by_key(|(slot, _)| *slot);
        let mut commands = self.commands;
        commands.sort_unstable_by_key(|(_, spec)| spec.name);
        let reads = self
            .declarations
            .iter()
            .flat_map(|d| d.reads.iter().map(move |read| (d.system, *read)))
            .collect();
        Ok(Registry {
            systems: self.systems.into_boxed_slice(),
            declarations: self.declarations.into_boxed_slice(),
            reads,
            reconcilers: self.reconcilers.into_boxed_slice(),
            packets: packets.into_boxed_slice(),
            world_entry: world_entry.into_boxed_slice(),
            map_join: map_join.into_boxed_slice(),
            events: self.events.map(Vec::into_boxed_slice),
            ticks: self.ticks.into_boxed_slice(),
            commands: commands.into_boxed_slice(),
            development: self.development.into_boxed_slice(),
            placement: self.placement,
        })
    }
}

impl RegistryBuilder {
    /// Refuses every `Reconcile` declaration of a system without its reconciler, and every reconciler of a part the
    /// system does not declare `Reconcile` (D37: the reader that keeps derived state repairs it). The engine's
    /// reconcilers are the shard's own: its declaration is not checked here.
    fn check_reconcilers(&mut self) {
        for declaration in &self.declarations {
            if declaration.system == ENGINE {
                continue;
            }
            for read in declaration.reads {
                let reconciled = self
                    .reconcilers
                    .iter()
                    .any(|r| r.system == declaration.system && r.part == read.part);
                if read.policy == ReloadPolicy::Reconcile && !reconciled {
                    self.errors.push(RegistryError::MissingReconciler {
                        system: declaration.system,
                        part: read.part,
                    });
                }
            }
        }
        for reconciler in &self.reconcilers {
            let declared = self.declarations.iter().any(|d| {
                d.system == reconciler.system
                    && d.reads
                        .iter()
                        .any(|read| read.part == reconciler.part && read.policy == ReloadPolicy::Reconcile)
            });
            if !declared {
                self.errors.push(RegistryError::UnexpectedReconciler {
                    system: reconciler.system,
                    part: reconciler.part,
                });
            }
        }
    }
}

/// Everything the systems registered, checked and in the order the engine runs it: packets by header (a binary
/// search per packet), slots in their sequence's order, subscribers and ticks in the order the systems were added.
/// Immutable; every shard shares one.
#[derive(Debug)]
pub struct Registry {
    systems: Box<[&'static str]>,
    declarations: Box<[Declaration]>,
    reads: Box<[(&'static str, ReadDeclaration)]>,
    reconcilers: Box<[ReconcilerEntry]>,
    packets: Box<[(&'static str, PacketEntry)]>,
    world_entry: Box<[(WorldEntrySlot, Registered<SlotContributor>)]>,
    map_join: Box<[(MapJoinSlot, Registered<SlotContributor>)]>,
    events: [Box<[Registered<EventHandler>]>; EventKind::ALL.len()],
    ticks: Box<[Registered<TickHandler>]>,
    commands: Box<[(&'static str, CommandSpec)]>,
    development: Box<[&'static str]>,
    placement: Option<Registered<PlacementHandler>>,
}

impl Registry {
    /// Whether the command `name` is for development only ([`Registrar::development_command`]).
    #[must_use]
    pub fn is_development(&self, name: &str) -> bool {
        self.development.contains(&name)
    }

    /// The systems, in the order they were added.
    #[must_use]
    pub fn systems(&self) -> &[&'static str] {
        &self.systems
    }

    /// Every content declaration: the system (or [`ENGINE`]) and what it reads under which policy, the engine's
    /// first, then the systems' in the order they declared.
    #[must_use]
    pub fn reads(&self) -> &[(&'static str, ReadDeclaration)] {
        &self.reads
    }

    /// The marker type a system (or [`ENGINE`]) declared its reads with ([`Registrar::reads`]): the only type
    /// [`Ctx::view`] accepts while its code runs. One comparison per system: there are few.
    #[must_use]
    pub fn reader(&self, system: &str) -> Option<TypeId> {
        self.declarations.iter().find(|d| d.system == system).map(|d| d.reader)
    }

    /// The systems' reconcilers, in the order the systems were added (the engine's are the shard's own).
    #[must_use]
    pub fn reconcilers(&self) -> &[ReconcilerEntry] {
        &self.reconcilers
    }

    /// The policies under which `part` is read, by whom.
    pub fn readers_of(&self, part: ContentPart) -> impl Iterator<Item = (&'static str, ReloadPolicy)> + '_ {
        self.reads
            .iter()
            .filter(move |(_, d)| d.part == part)
            .map(|(s, d)| (*s, d.policy))
    }

    /// The handler of a packet header.
    #[must_use]
    pub fn packet(&self, header: &str) -> Option<&PacketEntry> {
        let index = self.packets.binary_search_by(|(h, _)| (*h).cmp(header)).ok()?;
        self.packets.get(index).map(|(_, entry)| entry)
    }

    /// Every handled header, in order.
    pub fn headers(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.packets.iter().map(|(header, _)| *header)
    }

    /// The world entry contributors, in the order sent.
    #[must_use]
    pub fn world_entry(&self) -> &[(WorldEntrySlot, Registered<SlotContributor>)] {
        &self.world_entry
    }

    /// The map join contributors, in the order sent.
    #[must_use]
    pub fn map_join(&self) -> &[(MapJoinSlot, Registered<SlotContributor>)] {
        &self.map_join
    }

    /// The subscribers of an event kind, in the order they run.
    #[must_use]
    pub fn subscribers(&self, kind: EventKind) -> &[Registered<EventHandler>] {
        self.events.get(kind.index()).map_or(&[], |list| list)
    }

    /// The tick handlers.
    #[must_use]
    pub fn ticks(&self) -> &[Registered<TickHandler>] {
        &self.ticks
    }

    /// A command by name, with its system. (Aliases are the front ends' to resolve: they hand the shard the name.)
    #[must_use]
    pub fn command(&self, name: &str) -> Option<(&'static str, &CommandSpec)> {
        let index = self.commands.binary_search_by(|(_, c)| c.name.cmp(name)).ok()?;
        self.commands.get(index).map(|(system, spec)| (*system, spec))
    }

    /// Every command, by name, with its system.
    pub fn commands(&self) -> impl Iterator<Item = (&'static str, &CommandSpec)> + '_ {
        self.commands.iter().map(|(system, spec)| (*system, spec))
    }

    /// The placement handler, if a system registered one.
    #[must_use]
    pub const fn placement(&self) -> Option<Registered<PlacementHandler>> {
        self.placement
    }
}

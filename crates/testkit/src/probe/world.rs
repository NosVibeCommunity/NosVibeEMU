//! The probe world (`docs/spec/content/reload.md` §7): the simulator with the server's systems and the probe's pin
//! system on two channels, probe players placed around the focus, their client models, and the standard activity.

use super::model::ClientModel;
use super::{ProbeFailure, ProbeReads};
use crate::sim::{CharacterRecord, CommandCaller, Login, Region, Role, SessionId, SimConfig, SimError, Simulator};
use content::probe::Focus;
use content::{CellPos, Content, View};
use game_api::items::{
    CellonLine, ItemInstance, ItemPlace, ItemsSnapshot, Lines, PartnerProgress, PartnerSkill, RuneLine, RuneLines,
    ShellLine, ShellLines, Tattoo,
};
use game_api::{Ctx, PacketError, PinKey, PlayerKey, Register, Registrar, Registry, RegistryErrors};
use ids::{
    AccountId, ChannelId, CharacterId, CharacterSlot, Class, EquipSlot, Gender, HairColor, HairStyle, ItemInstanceId,
    ItemKind, ItemVnum, MapId, Pocket,
};
use std::sync::Arc;

/// The probe's two channels, one shard each.
pub const CHANNELS: [ChannelId; 2] = [ChannelId::new(1), ChannelId::new(2)];

/// The name of the probe's pin system.
pub const PIN_SYSTEM: &str = "probe-pin";

content::declare_reads!(
    /// What the probe's pin system reads: every part, through its pin (D51). It keeps nothing but the key its client
    /// holds, so nothing needs reconciling.
    pub struct PinReads {
        MapGrid: Pin,
        MapAttributes: Pin,
        Portals: Pin,
        WorldSettings: Pin,
        BaseSpeed: Pin,
    }
);

/// The probe's pin system: `probe_pin` pins the step's version and answers `probe_key <key>`; `probe_read <key>` reads
/// every part of the pinned version around the player and answers `probe_read <version>`; `probe_unpin <key>` lets
/// it go. The client keeps the key, so the system keeps no state.
fn pin_system(r: &mut Registrar<'_>) {
    r.reads::<PinReads>();
    r.packet("probe_pin", |ctx, player, _| {
        let key = ctx.pin();
        ctx.send_text(player, &format!("probe_key {}", key.get()));
        Ok(())
    });
    r.packet("probe_read", read_pinned);
    r.packet("probe_unpin", |ctx, _, line| {
        let key = pin_key(line)?;
        ctx.unpin(key).then_some(()).ok_or(PacketError::NotNow)
    });
}

/// The key of a `probe_read` or `probe_unpin` line (a line without one is refused as out of place).
fn pin_key(line: &str) -> Result<PinKey, PacketError> {
    line.split(' ')
        .nth(1)
        .and_then(|key| key.parse().ok())
        .map(PinKey::new)
        .ok_or(PacketError::NotNow)
}

fn read_pinned(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let key = pin_key(line)?;
    let (map, class) = ctx
        .player(player)
        .and_then(|p| Some((p.location()?.map, p.appearance.class)))
        .ok_or(PacketError::NotNow)?;
    let view = ctx.view_pinned::<PinReads>(key).ok_or(PacketError::NotNow)?;
    let _ = (view.grid(map), view.map(map), view.portals_on(map).len());
    let _ = (view.world().portal_cooldown_ms(), view.base_speed(class));
    ctx.send_text(player, &format!("probe_read {}", view.version()));
    Ok(())
}

/// The client ID of the first monster a `monster.spawn` answer lists (`{"spawned":[{"id":3,...`).
fn first_id(answer: &str) -> Option<u32> {
    let rest = answer.split_once("\"id\":")?.1;
    rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

/// The registry of the probe world: the server's systems and commands, the pin system, then `extra` (a probe test's
/// systems).
///
/// # Errors
/// [`RegistryErrors`] when the systems' registrations conflict.
pub fn registry(extra: &[(&'static str, Register)]) -> Result<Registry, RegistryErrors> {
    let mut builder = game::builder();
    builder
        .add(runtime::WORLD_COMMANDS, runtime::register_world_commands)
        .add(PIN_SYSTEM, pin_system);
    for &(name, register) in extra {
        builder.add(name, register);
    }
    builder.build()
}

/// A probe player and what its client believes.
#[derive(Debug)]
pub struct Client {
    /// Its role in the probe world (`standing`, `walker`, ...).
    pub role: &'static str,
    /// Its session now (a new one after a channel move).
    pub session: SessionId,
    /// Its character.
    pub character: CharacterId,
    /// Its name.
    pub name: String,
    /// Its class.
    pub class: Class,
    /// Its channel now.
    pub channel: ChannelId,
    /// What its client believes.
    pub model: ClientModel,
}

/// The simulator, the version it runs on, the focus and the probe clients.
pub struct ProbeWorld {
    /// The simulator.
    pub sim: Simulator,
    /// Its registry.
    pub registry: Arc<Registry>,
    /// The version every shard runs on.
    pub current: Arc<Content>,
    /// Where the mutations act.
    pub focus: Focus,
    /// The probe clients, in the order they entered.
    pub clients: Vec<Client>,
    /// The other base map the probe puts players on (and the map-removal case removes).
    pub away: MapId,
    next_character: u64,
}

/// The first walkable cell of a map, row after row, that no portal of it stands on.
fn open_cell(view: View<'_, ProbeReads>, map: MapId) -> Option<CellPos> {
    let grid = view.grid(map)?;
    (0..grid.height())
        .flat_map(|y| (0..grid.width()).map(move |x| CellPos::new(x, y)))
        .find(|&cell| grid.is_walkable(cell) && !view.portals_on(map).any(|portal| portal.cell() == cell))
}

impl ProbeWorld {
    /// The probe world on `content` with the systems of [`registry`]`(extra)`, seeded with `seed`: on channel 1 a player standing on the focus square, one
    /// walking across it, an invisible game master on it, one on the cell of the focus map's first portal, one on
    /// the focus map's link partner (its linked map, or the one the attributes' mutation links it to: `content::probe::link_partner`) and one on another base map; on channel 2 one on the square and
    /// one on the other map (a mage, the others are of the focus class).
    ///
    /// # Errors
    /// [`ProbeFailure`] when the content has no place for the probe, or the world refuses it.
    pub fn new(
        content: Arc<Content>,
        focus: Focus,
        seed: u64,
        extra: &[(&'static str, Register)],
    ) -> Result<Self, ProbeFailure> {
        let registry = Arc::new(registry(extra).map_err(|e| ProbeFailure::setup(format!("registry: {e}")))?);
        let config = SimConfig {
            channels: CHANNELS.to_vec(),
            shards: 2,
            seed,
            ..SimConfig::default()
        };
        let sim = Simulator::new(Arc::clone(&content), Arc::clone(&registry), &config);
        let view = View::<ProbeReads>::new(&content);
        let safe = view.world().safe().map;
        let start = view.world().start().map;
        // The focus map's linked map, or the map the attributes' mutation links it to: a player stands there.
        let linked = content::probe::link_partner(&content, &focus);
        let away = content
            .maps()
            .iter()
            .map(content::MapDef::id)
            .find(|&map| {
                map != focus.map
                    && Some(map) != linked
                    && map != safe
                    && map != start
                    && view.map(map).is_some_and(|def| def.flags().is_base())
                    && open_cell(view, map).is_some()
            })
            .ok_or_else(|| ProbeFailure::setup("no other base map to put players on".to_owned()))?;
        let away_cell = open_cell(view, away).ok_or_else(|| ProbeFailure::setup("no open cell".to_owned()))?;
        let gate = view
            .portals_on(focus.map)
            .next()
            .map(content::PortalDef::cell)
            .ok_or_else(|| ProbeFailure::setup("the focus map has no portal".to_owned()))?;
        let s = focus.square;
        let mut world = Self {
            sim,
            registry,
            current: Arc::clone(&content),
            focus,
            clients: Vec::new(),
            away,
            next_character: 1,
        };
        let one = CHANNELS[0];
        let two = CHANNELS[1];
        let class = focus.class;
        world.place("standing", one, class, Role::Player, focus.map, s)?;
        world.place(
            "walker",
            one,
            class,
            Role::Player,
            focus.map,
            CellPos::new(s.x + 2, s.y),
        )?;
        world.place(
            "master",
            one,
            class,
            Role::GameMaster,
            focus.map,
            CellPos::new(s.x, s.y + 2),
        )?;
        world.place("gate", one, class, Role::Player, focus.map, gate)?;
        if let Some(linked) = linked {
            let same_grid = view.client_map(linked) == view.client_map(focus.map);
            let cell = if same_grid {
                Some(CellPos::new(s.x + 1, s.y + 1))
            } else {
                open_cell(view, linked)
            };
            if let Some(cell) = cell {
                world.place("linked", one, class, Role::Player, linked, cell)?;
            }
        }
        world.place("away", one, class, Role::Player, away, away_cell)?;
        world.place(
            "second",
            two,
            class,
            Role::Player,
            focus.map,
            CellPos::new(s.x + 1, s.y + 1),
        )?;
        let other = if class == Class::Mage {
            Class::Archer
        } else {
            Class::Mage
        };
        world.place("faraway", two, other, Role::Player, away, away_cell)?;

        // The walker is mid-walk (its target is on the square), the master invisible.
        let walker = world.client("walker")?;
        let target = CellPos::new(s.x + 2, s.y + 2);
        world.walk(walker, target)?;
        let master = world.client("master")?;
        let master = world.clients.get(master).map(|c| c.name.clone()).unwrap_or_default();
        world
            .command(one, "player.invisible", &format!("state=on player={master}"))
            .map_err(|e| ProbeFailure::setup(format!("player.invisible: {e}")))?;
        world.pump()?;
        Ok(world)
    }

    /// The index of the client of `role`.
    fn client(&self, role: &str) -> Result<usize, ProbeFailure> {
        self.clients
            .iter()
            .position(|client| client.role == role)
            .ok_or_else(|| ProbeFailure::setup(format!("no {role} player")))
    }

    /// Stores a character saved on `cell` of `map` (or never saved, when `cell` is `None`) and enters it.
    fn enter(
        &mut self,
        role: &'static str,
        channel: ChannelId,
        class: Class,
        account_role: Role,
        place: Option<(MapId, CellPos)>,
    ) -> Result<(), ProbeFailure> {
        let n = self.next_character;
        self.next_character += 1;
        let (map, cell) = place.unwrap_or((self.focus.map, self.focus.square));
        let name = format!("Probe{n}");
        self.sim.store_mut().insert(CharacterRecord {
            id: CharacterId::new(n),
            name: name.clone().into(),
            class,
            gender: Gender::Female,
            hair_style: HairStyle::new(0),
            hair_color: HairColor::new(0),
            level: 1,
            job_level: 1,
            hero_level: 0,
            hp: 221,
            mp: 60,
            map,
            cell,
            items: Box::new(if role == "standing" {
                partner_gear(&self.current, gear(&self.current, n), n)
            } else {
                gear(&self.current, n)
            }),
            progress: Box::new(game_api::ProgressRecord {
                companions: if role == "standing" {
                    team(&self.current)
                } else {
                    Vec::new()
                },
                ..Default::default()
            }),
            save_version: u64::from(place.is_some()),
        });
        let login = Login {
            account: AccountId::new(n),
            role: account_role,
            character: CharacterId::new(n),
            channel,
            region: Region::English,
        };
        let session = self.sim.enter(login).map_err(|e| ProbeFailure::sim("entering", &e))?;
        self.clients.push(Client {
            role,
            session,
            character: CharacterId::new(n),
            name,
            class,
            channel,
            model: ClientModel::new(n),
        });
        self.pump().map(drop)
    }

    fn place(
        &mut self,
        role: &'static str,
        channel: ChannelId,
        class: Class,
        account_role: Role,
        map: MapId,
        cell: CellPos,
    ) -> Result<(), ProbeFailure> {
        self.enter(role, channel, class, account_role, Some((map, cell)))
    }

    /// Runs a command as the operator on the shard of `channel`.
    fn command(&mut self, channel: ChannelId, name: &str, args: &str) -> Result<String, String> {
        match self.sim.command(channel, name, args, CommandCaller::Operator) {
            Ok(Ok(answer)) => Ok(answer),
            Ok(Err(error)) => Err(format!("{error:?}")),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Reads what every client received into its model. The lines of the pin system are handed back, per client.
    pub fn pump(&mut self) -> Result<Vec<(usize, String)>, ProbeFailure> {
        let mut pins = Vec::new();
        for (index, client) in self.clients.iter_mut().enumerate() {
            if self.sim.is_closed(client.session) {
                continue;
            }
            let lines = self
                .sim
                .received(client.session)
                .map_err(|e| ProbeFailure::sim("reading", &e))?;
            for line in lines {
                if line.starts_with("probe_") {
                    pins.push((index, line));
                } else {
                    client.model.read(&line);
                }
            }
        }
        Ok(pins)
    }

    fn send(&mut self, index: usize, lines: &[&str]) -> Result<(), ProbeFailure> {
        let session = self.clients.get(index).map(|client| client.session);
        let session = session.ok_or_else(|| ProbeFailure::setup("no such client".to_owned()))?;
        self.sim
            .send(session, lines)
            .map_err(|e| ProbeFailure::sim("sending", &e))
    }

    /// Client `index` walks to `cell` at its speed.
    fn walk(&mut self, index: usize, cell: CellPos) -> Result<(), ProbeFailure> {
        self.pump()?;
        let speed = self.clients.get(index).and_then(|c| c.model.speed).unwrap_or(0);
        self.send(index, &[&format!("walk {} {} 0 {speed}", cell.x, cell.y)])?;
        if let Some(client) = self.clients.get_mut(index) {
            client.model.walked(cell);
        }
        Ok(())
    }

    /// Pins the version every shard runs on for the first open client: its key, and the client.
    pub fn pin(&mut self) -> Result<(usize, u64), ProbeFailure> {
        let index = (0..self.clients.len())
            .find(|&i| self.clients.get(i).is_some_and(|c| !self.sim.is_closed(c.session)))
            .ok_or_else(|| ProbeFailure::setup("no client to pin with".to_owned()))?;
        self.pump()?;
        self.send(index, &["probe_pin"])?;
        let key = self
            .pump()?
            .into_iter()
            .find_map(|(i, line)| {
                (i == index)
                    .then(|| line.strip_prefix("probe_key ")?.parse().ok())
                    .flatten()
            })
            .ok_or_else(|| ProbeFailure::setup("the pin system did not answer".to_owned()))?;
        Ok((index, key))
    }

    /// Reads every part through the pin `key` of client `index` and lets it go: the version it read.
    pub fn read_pin(&mut self, index: usize, key: u64) -> Result<Option<u64>, ProbeFailure> {
        self.pump()?;
        self.send(index, &[&format!("probe_read {key}"), &format!("probe_unpin {key}")])?;
        Ok(self.pump()?.into_iter().find_map(|(i, line)| {
            (i == index)
                .then(|| line.strip_prefix("probe_read ")?.parse().ok())
                .flatten()
        }))
    }

    /// The standard activity (`reload.md` §7): every client walks to a walkable cell next to it, turns, sits down and
    /// stands up; is teleported onto an open portal of the focus map and takes it once the cooldown is over; moves to
    /// the other channel; then a new character enters, and time advances past a periodic save and an idle map's
    /// wind-down.
    ///
    /// # Errors
    /// [`ProbeFailure`] when the simulator refuses a step.
    pub fn activity(&mut self) -> Result<(), ProbeFailure> {
        let content = Arc::clone(&self.current);
        let view = View::<ProbeReads>::new(&content);
        let open: Vec<usize> = (0..self.clients.len())
            .filter(|&i| self.clients.get(i).is_some_and(|c| !self.sim.is_closed(c.session)))
            .collect();

        for &index in &open {
            let Some((map, cell, character)) = self.located(index) else {
                continue;
            };
            let next = view.grid(map).and_then(|grid| {
                [(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().find_map(|(dx, dy)| {
                    let x = u16::try_from(i32::from(cell.x) + dx).ok()?;
                    let y = u16::try_from(i32::from(cell.y) + dy).ok()?;
                    let to = CellPos::new(x, y);
                    grid.is_walkable(to).then_some(to)
                })
            });
            if let Some(next) = next {
                self.walk(index, next)?;
            }
            let character = character.get();
            self.send(
                index,
                &[
                    &format!("dir 1 1 {character}"),
                    &format!("rest 1 1 {character}"),
                    &format!("rest 1 1 {character}"),
                ],
            )?;
            // The information window of the worn probe item: its stats, price and rune lines (the inventory).
            if let Some(slot) = worn_probe_slot(&content) {
                self.send(index, &[&format!("eqinfo 0 {}", slot.code())])?;
            }
            // The worn specialist card: its window (its skills) and its bar (its definition and look); the partner's
            // card bar (task 6.5) and the partner's `wear` of the pocket's first item (its rules: the partner's monster
            // and the companion tables).
            self.send(
                index,
                &[
                    &format!("eqinfo 0 {}", EquipSlot::Specialist.code()),
                    "sl 0",
                    "psl 0",
                    "wear 0 1",
                ],
            )?;
            // A line of map chat (task 8.3: the chat's lengths and the chat links of the maps) and a line of friend
            // chat to nobody's friend (the friends' lengths; the realm answers it is no friend).
            self.send(index, &["say probe", "btk 999999 probe"])?;
            // A note to nobody (task 8.6: the notes' rules; the store answers that nobody has the name).
            self.send(index, &["pst 1 1 0 0 0 Nobody probe"])?;
        }
        // The bar over, every client transforms (task 6.3): the sheet reads the card's tables, combat its skills, the
        // rewards its level (`lev`); the rest of the activity runs transformed, and the channel change ends it.
        // The partner's bar over too, the standing player's partner transforms with its card (its look: the item
        // attributes).
        if view.specialists().is_present() {
            self.advance(u64::from(view.specialists().transform().bar_ms) + 100)?;
            for &index in &open {
                self.send(index, &["sl 1"])?;
            }
        }
        let partner_bar = u64::from(content.companions().doc().partner_cards.bar_ms);
        if content.companions().is_present() {
            self.advance(partner_bar + 100)?;
            for &index in &open {
                self.send(index, &["psl 1"])?;
            }
        }

        // The game masters' commands and the stats API on the first client: what the item commands read (shells,
        // cellons, tattoos: each line set again as it is), and what `stats.get`, `stats.show` and `monster.inspect`
        // read (texts, card names, monsters).
        if let Some(&index) = open.first() {
            self.commands_on(index)?;
        }
        // The game master sends itself a parcel and claims it (task 8.6).
        if let Ok(master) = self.client("master")
            && open.contains(&master)
        {
            self.parcel_on(master, &content)?;
        }

        // The first client lists one of the content's first potion with a NosMerchant Medal and claims it back (task
        // 8.8: the bazaar's reads of its rules, the map's base flag, the item's definition and its name's text).
        if let Some(&index) = open.first() {
            self.bazaar(index)?;
        }

        // The walker invites the first client into a group, which accepts (task 8.4: the groups' reads of the social
        // rules, and of the team's monsters and their texts in the party list); the first client's kills below are
        // then shared with the walker (the rewards' reads of a shared drop's item name, the inventory's of a grouped
        // owner's time on the ground).
        let partner = match (open.first(), self.client("walker")) {
            (Some(&first), Ok(walker)) if open.contains(&walker) && walker != first => {
                self.party(walker, first)?;
                Some(walker)
            }
            _ => None,
        };

        // The walker and the first client trade (task 8.7): an empty trade both confirm (the trade's reads of the
        // base maps and the most gold), then an offer of the first client's first pocket item, cancelled (its read of
        // the item's attributes).
        if let Some((walker, &first)) = partner.zip(open.first()) {
            self.trade(walker, first)?;
        }

        // The standing client's team fights (task 6.6), before the encounter below can fell it: its mates attack a
        // monster put next to them (`suctl`: the companions' read of the pet's monster skills, combat's mate hits),
        // then its pet falls (`mate.kill`: the companions' read of the delayed saver's name, the kennel).
        if let Ok(index) = self.client("standing")
            && open.contains(&index)
        {
            self.mates_fight(index)?;
        }

        // A monster engages the first client: one of the weakest hostile kind with skills and drops is put next to it
        // and time passes, so the AI notices it and draws its skills (the monsters' reads of `Progression` and
        // `Skills`) and combat answers its attacks; then the client dies and revives at its save point.
        if let Some(&index) = open.first() {
            self.encounter(index, partner)?;
        }

        // The first client talks to an NPC with a dialog (task 7.3): next to it, `npc_req` and the dialog's first run
        // (the engine's reads of its placement and dialog), then `npc.inspect` (the npcs system's reads).
        if let Some(&index) = open.first() {
            self.talk(index)?;
        }

        // A family (task 8.5): three founders found one at the family NPC, buy the warehouse from its manager and put
        // an item in and take it out (the families system's reads of every part it declares).
        self.families()?;

        // Onto an open portal of the focus map, then through it once the cooldown is over.
        let portal = view
            .portals_on(self.focus.map)
            .find(|portal| {
                !portal.is_disabled() && view.grid(self.focus.map).is_some_and(|g| g.is_walkable(portal.cell()))
            })
            .map(content::PortalDef::cell);
        if let Some(gate) = portal {
            for &index in &open {
                let Some(client) = self.clients.get(index) else {
                    continue;
                };
                let (channel, name) = (client.channel, client.name.clone());
                let args = format!("player={name} map={} x={} y={}", self.focus.map, gate.x, gate.y);
                self.command(channel, "player.teleport", &args)
                    .map_err(|e| ProbeFailure::setup(format!("player.teleport {args}: {e}")))?;
            }
            self.advance(u64::from(view.world().portal_cooldown_ms()) + 100)?;
            for &index in &open {
                self.send(index, &["preq"])?;
            }
        }
        self.pump()?;

        // Every client to the other channel, entering there with a new session.
        for &index in &open {
            let Some(client) = self.clients.get(index) else {
                continue;
            };
            let (from, name, session) = (client.channel, client.name.clone(), client.session);
            let to = if from == CHANNELS[0] { CHANNELS[1] } else { CHANNELS[0] };
            self.command(from, "channel.move", &format!("channel={to} player={name}"))
                .map_err(|e| ProbeFailure::setup(format!("channel.move: {e}")))?;
            if self.sim.claim_move(session) != Some(to) {
                return Err(ProbeFailure::setup(format!("{name} was not moved to channel {to}")));
            }
            let Some(client) = self.clients.get(index) else {
                continue;
            };
            let login = Login {
                account: AccountId::new(client.character.get()),
                role: Role::Player,
                character: client.character,
                channel: to,
                region: Region::English,
            };
            let session = self
                .sim
                .enter_from(login, CharacterSlot::new(0))
                .map_err(|e| ProbeFailure::sim("entering after a channel move", &e))?;
            if let Some(client) = self.clients.get_mut(index) {
                client.session = session;
                client.channel = to;
                client.model = ClientModel::new(client.character.get());
            }
            self.pump()?;
        }

        // A new character, never saved: it appears at the start.
        self.enter("newcomer", CHANNELS[0], self.focus.class, Role::Player, None)?;
        let world = view.world();
        let later = u64::from(world.save_interval_seconds().max(world.map_idle_seconds())) * 1000 + 1000;
        self.advance(later)?;
        self.pump().map(drop)
    }

    /// The activity's commands on client `index` (see [`ProbeWorld::activity`]): each worn item's shell and cellon
    /// lines and its first tattoo set again as they are, then `stats.get`, `stats.show` and `monster.inspect`.
    ///
    /// # Errors
    /// [`ProbeFailure`] when a command is refused.
    /// A parcel to oneself, then claimed (task 8.6): what `mail.parcel` reads of the item (its definition and stack)
    /// and what its listing and claim read (its pocket). Run as the game master's own `$` line: the item's events are
    /// its own.
    fn parcel_on(&mut self, index: usize, content: &Content) -> Result<(), ProbeFailure> {
        let (Some(client), Some(vnum)) = (self.clients.get(index), content::probe::probe_item(content)) else {
            return Ok(());
        };
        let (channel, session, name) = (client.channel, client.session, client.name.clone());
        let args = format!("player={name} vnum={}", vnum.get());
        // Refused (a full pocket, an item without a definition) is part of what is probed, not a failure.
        let _ = self
            .sim
            .command(channel, "mail.parcel", &args, CommandCaller::Session(session));
        self.pump()?;
        self.send(index, &["pcl 2 1"])?;
        Ok(())
    }

    fn commands_on(&mut self, index: usize) -> Result<(), ProbeFailure> {
        let Some(player) = self.player(index) else {
            return Ok(());
        };
        let Some(client) = self.clients.get(index) else {
            return Ok(());
        };
        let (channel, name) = (client.channel, client.name.clone());
        let content = Arc::clone(&self.current);
        let mut calls: Vec<(&str, String)> = Vec::new();
        for (slot, item) in player.items().worn() {
            let Some(lines) = item.lines.as_deref() else {
                continue;
            };
            if let Some(shell) = &lines.shell {
                let set: Vec<String> = shell
                    .lines
                    .iter()
                    .map(|line| format!("{}:{}", line.option.get(), line.value))
                    .collect();
                // One grade for every line when they share one; else each line's lowest fitting grade.
                let first = shell.lines.first().map(|line| line.grade);
                let grade = match first.filter(|&g| shell.lines.iter().all(|line| line.grade == g)) {
                    Some(content::ShellGrade::C) => " grade=c",
                    Some(content::ShellGrade::B) => " grade=b",
                    Some(content::ShellGrade::A) => " grade=a",
                    Some(content::ShellGrade::S) => " grade=s",
                    Some(content::ShellGrade::Pvp) => " grade=pvp",
                    None => "",
                };
                calls.push((
                    "item.shell",
                    format!(
                        "slot={} action=set{grade} level={} lines={} player={name}",
                        slot.name(),
                        shell.level,
                        set.join(",")
                    ),
                ));
            }
            if !lines.cellons.is_empty() {
                calls.push((
                    "item.cellon",
                    format!("slot={} option=clear player={name}", slot.name()),
                ));
                for line in &lines.cellons {
                    calls.push((
                        "item.cellon",
                        format!(
                            "slot={} option={} value={} player={name}",
                            slot.name(),
                            line.option.get(),
                            line.value
                        ),
                    ));
                }
            }
        }
        if let Some(tattoo) = player.items().tattoos().iter().flatten().next() {
            calls.push((
                "player.tattoo",
                format!("skill={} level={} player={name}", tattoo.skill.get(), tattoo.level),
            ));
        }
        // The card the player is transformed with, its wings' design set again as it is: its `ItemChanged` (the
        // buffs system reads the design's buffs, the look, `lev`).
        if let Some(t) = player.specialist.as_deref()
            && let Some(card) = player
                .items()
                .worn_in(ids::EquipSlot::Specialist)
                .filter(|card| card.id == t.card)
        {
            calls.push((
                "sp.set",
                format!("what=wings value={} player={name}", card.specialist().wings),
            ));
        }
        calls.push(("stats.get", format!("player={name}")));
        calls.push(("stats.show", format!("player={name}")));
        if let Some(monster) = content.monsters().iter().next() {
            calls.push(("monster.inspect", format!("vnum={}", monster.id.get())));
        }
        for (command, args) in calls {
            self.command(channel, command, &args)
                .map_err(|e| ProbeFailure::setup(format!("{command} {args}: {e}")))?;
        }
        self.pump().map(drop)
    }

    /// Client `index` talks to the first NPC placement with a dialog `dialogs.toml` has (D131), then to the first one
    /// with each of: a skill shop, an item shop, a recipe it makes (and a crafting button), the upgrade window (a
    /// button or its sign's service), the rarity window; each once, in that order: put on its cell by
    /// `player.teleport`, then `npc_req 2 <id>`, the dialog's first `n_run` button, its shop sign's first service
    /// window, a potion drunk, and `npc.inspect`; with gold given (`player.gold`), each tab of its shop listed and the
    /// tab's first row bought (an item, or a skill: the shops system's reads, task 7.4), and its crafting list opened
    /// with its first recipe's materials asked when the dialog has the button. Each kind is looked for on its own, so
    /// content whose first NPCs have none of them (the full game data's) is probed as the synthetic content is. Nothing
    /// when the content has none, or its NPC is not standing there.
    fn talk(&mut self, index: usize) -> Result<(), ProbeFailure> {
        let content = Arc::clone(&self.current);
        let dialog = |npc: &content::SpawnDef| npc.npc.dialog.and_then(|id| content.dialogs().get(id));
        let shop = |npc: &content::SpawnDef| {
            content
                .shops()
                .get(ids::SpawnId::npc(npc.id.get()))
                .map(|(_, shop)| shop)
        };
        let offers = |npc: &content::SpawnDef, kind: i32, arg: i32| {
            dialog(npc).is_some_and(|d| d.offers_run(kind, arg))
                || shop(npc)
                    .and_then(|shop| content.dialogs().sign(shop.sign))
                    .is_some_and(|sign| sign.offers_run(kind, arg))
        };
        let wanted: [&dyn Fn(&content::SpawnDef) -> bool; 6] = [
            &|_| true,
            &|npc| shop(npc).is_some_and(content::ShopDef::is_skill_shop),
            &|npc| shop(npc).is_some_and(|shop| !shop.items.is_empty()),
            &|npc| {
                dialog(npc).is_some_and(|d| d.offers_run_kind(14))
                    && content
                        .recipes()
                        .of(content::Producer::Npc(ids::SpawnId::npc(npc.id.get())))
                        .next()
                        .is_some()
            },
            &|npc| offers(npc, 2, 0),
            &|npc| offers(npc, 12, 7),
        ];
        let mut chosen: Vec<(MapId, &content::SpawnDef)> = Vec::new();
        for wants in wanted {
            let found = content.spawns().iter().find_map(|file| {
                file.npcs()
                    .iter()
                    .find(|npc| dialog(npc).is_some() && wants(npc))
                    .map(|npc| (file.map(), npc))
            });
            if let Some(found) = found
                && !chosen.iter().any(|(_, npc)| npc.id == found.1.id)
            {
                chosen.push(found);
            }
        }
        for (map, npc) in chosen {
            let (spawn, cell) = (ids::SpawnId::npc(npc.id.get()), npc.cell);
            let Some(dialog) = npc.npc.dialog else {
                continue;
            };
            self.talk_to(index, (map, spawn, cell, dialog))?;
        }
        Ok(())
    }

    /// The first NPC placement whose dialog offers `n_run <kind> 0`: its map, placement and cell.
    fn offering(content: &Content, kind: i32) -> Option<(MapId, ids::SpawnId, CellPos)> {
        content.spawns().iter().find_map(|file| {
            file.npcs().iter().find_map(|npc| {
                let dialog = content.dialogs().get(npc.npc.dialog?)?;
                dialog
                    .offers_run(kind, 0)
                    .then(|| (file.map(), ids::SpawnId::npc(npc.id.get()), npc.cell))
            })
        })
    }

    /// Client `index` put on `cell` of `map` (`player.teleport`); the client ID of the NPC of placement `spawn` there.
    fn beside(
        &mut self,
        index: usize,
        (map, spawn, cell): (MapId, ids::SpawnId, CellPos),
    ) -> Result<Option<i64>, ProbeFailure> {
        let Some(client) = self.clients.get(index) else {
            return Ok(None);
        };
        let (channel, name) = (client.channel, client.name.clone());
        let args = format!("player={name} map={map} x={} y={}", cell.x, cell.y);
        self.command(channel, "player.teleport", &args)
            .map_err(|e| ProbeFailure::setup(format!("player.teleport {args}: {e}")))?;
        self.pump()?;
        Ok(self
            .player(index)
            .and_then(game_api::Player::instance)
            .and_then(|instance| {
                let world = self.shard_of(index)?.world();
                world
                    .npcs(instance)
                    .find(|(_, npc)| npc.spawn() == Some(spawn))
                    .map(|(_, npc)| i64::from(npc.client_id().get()))
            }))
    }

    /// Task 8.5: three founders of a profession (entered once, beside the content's family NPC: the placement offering
    /// `n_run 23 0`) form a party and found a family; the head is given family experience to the last level
    /// (`family.xp`), buys the warehouse's first level from the family manager (the placement offering `n_run 1600 0`:
    /// `n_run 1602`), opens the warehouse, puts in one of an item of the content that may go there and takes it out;
    /// then a family line (`:`) and the quote of the day's request. Run again (the rollback's activity), the family
    /// is there already: the founding is refused and the rest runs again. Nothing when the content has neither NPC.
    fn families(&mut self) -> Result<(), ProbeFailure> {
        let content = Arc::clone(&self.current);
        let (Some(mentor), Some(manager)) = (Self::offering(&content, 23), Self::offering(&content, 1600)) else {
            return Ok(());
        };
        if self.client("founder").is_err() {
            for role in ["founder", "deputy", "second_deputy"] {
                self.place(role, CHANNELS[0], Class::Swordsman, Role::Player, mentor.0, mentor.2)?;
            }
            let (head, a, b) = (
                self.client("founder")?,
                self.client("deputy")?,
                self.client("second_deputy")?,
            );
            self.party(head, a)?;
            self.party(head, b)?;
        }
        let head = self.client("founder")?;
        let Some(client) = self.clients.get(head) else {
            return Ok(());
        };
        let (channel, name) = (client.channel, client.name.clone());
        let args = format!("amount=10000000 player={name}");
        self.command(channel, "player.gold", &args)
            .map_err(|e| ProbeFailure::setup(format!("player.gold {args}: {e}")))?;
        if let Some(id) = self.beside(head, mentor)? {
            self.send(head, &[&format!("n_run 23 0 2 {id}"), "glmk ProbeKin"])?;
        }
        self.pump()?;
        // To the last level, so every upgrade's level is reached (a family only: refused otherwise).
        let top = content
            .family_rules()
            .experience()
            .levels
            .last()
            .copied()
            .unwrap_or(0)
            .clamp(1, 200_000_000);
        let _ = self.command(channel, "family.xp", &format!("player={name} amount={top}"));
        self.pump()?;
        let Some(id) = self.beside(head, manager)? else {
            return Ok(());
        };
        self.send(head, &[&format!("n_run 1602 0 2 {id}")])?;
        self.pump()?;
        self.send(head, &[&format!("n_run 1600 0 2 {id}")])?;
        let storable = content.items().iter().find(|item| {
            let attributes = item.attributes();
            matches!(attributes.pocket, Pocket::Main | Pocket::Etc)
                && !attributes.flags.contains(&content::ItemFlag::CannotTrade)
                && !attributes.flags.contains(&content::ItemFlag::CannotSell)
                && !matches!(
                    item.stats().kind,
                    ids::ItemKind::Specialist | ids::ItemKind::Quest1 | ids::ItemKind::Quest2
                )
        });
        if let Some(item) = storable {
            let vnum = item.id();
            let args = format!("vnum={} player={name}", vnum.get());
            self.command(channel, "item.create", &args)
                .map_err(|e| ProbeFailure::setup(format!("item.create {args}: {e}")))?;
            self.pump()?;
            let place = self.player(head).and_then(|p| {
                p.items()
                    .items()
                    .find(|(_, held)| held.vnum == vnum)
                    .map(|(place, _)| place)
            });
            if let Some(game_api::items::ItemPlace::Pocket(pocket, slot)) = place {
                self.send(head, &[&format!("f_deposit {} {slot} 1 0", pocket.code())])?;
                self.pump()?;
                self.send(head, &["f_withdraw 0 1", "f_stash_end"])?;
            }
        }
        self.send(head, &[":probe", "today_cts"])?;
        self.pump().map(drop)
    }

    /// Client `index` is given the content's first potion (`item.create`) and drinks it: the inventory's reads of the
    /// potion and the full potions (`world.toml` `[[full_potion]]`, council P7A N8).
    fn drink(&mut self, index: usize) -> Result<(), ProbeFailure> {
        let content = Arc::clone(&self.current);
        let potion = content
            .items()
            .iter()
            .find(|item| item.stats().kind == ids::ItemKind::Potion)
            .map(content::ItemDef::id);
        let (Some(vnum), Some(client)) = (potion, self.clients.get(index)) else {
            return Ok(());
        };
        let (channel, name) = (client.channel, client.name.clone());
        let args = format!("vnum={} player={name}", vnum.get());
        self.command(channel, "item.create", &args)
            .map_err(|e| ProbeFailure::setup(format!("item.create {args}: {e}")))?;
        self.pump()?;
        let held = self.player(index).and_then(|p| {
            let place = p.items().items().find(|(_, item)| item.vnum == vnum)?.0;
            Some((p.character(), place))
        });
        if let Some((character, game_api::items::ItemPlace::Pocket(pocket, slot))) = held {
            let line = format!("u_i 1 {} {} {slot}", character.get(), pocket.code());
            self.send(index, &[&line])?;
        }
        Ok(())
    }

    /// Client `index` is given a gold NosMerchant Medal (`bazaar.medal`), gold and the content's first potion, opens
    /// NosBazaar with the medal where it stands (`c_skill`: a base map, the focus's), lists the potion at the fee the
    /// rules compute (`c_reg`), and once the listing is stored claims it back (`c_scalc`). Nothing listed off a base
    /// map (the window stays shut); the bazaar's reads happen either way as far as they get.
    fn bazaar(&mut self, index: usize) -> Result<(), ProbeFailure> {
        let content = Arc::clone(&self.current);
        let potion = content
            .items()
            .iter()
            .find(|item| item.stats().kind == ids::ItemKind::Potion)
            .map(|item| (item.id(), item.attributes().pocket));
        let (Some((vnum, pocket)), Some(client)) = (potion, self.clients.get(index)) else {
            return Ok(());
        };
        let (channel, name) = (client.channel, client.name.clone());
        for (command, args) in [
            ("bazaar.medal", format!("player={name} days=1")),
            ("player.gold", format!("amount=1000000 player={name}")),
        ] {
            self.command(channel, command, &args)
                .map_err(|e| ProbeFailure::setup(format!("{command} {args}: {e}")))?;
        }
        let Some(slot) = self.create(channel, &format!("vnum={} player={name}", vnum.get()))? else {
            return Ok(());
        };
        let rules = content.bazaar_rules();
        let days = rules.duration_days(true, 1).unwrap_or(1);
        let (price, fee) = (1, rules.listing_fee(true, 1, days));
        self.pump()?;
        let line = format!("c_reg 0 {} {slot} 0 0 1 0 1 {price} {fee} 0", pocket.code());
        self.send(index, &["c_skill", &line])?;
        self.advance(1000)?;
        let Some(character) = self.player(index).map(game_api::Player::character) else {
            return Ok(());
        };
        let listing = self
            .sim
            .store_mut()
            .listings()
            .find(|listing| listing.seller == character && listing.vnum == vnum.get())
            .map(|listing| listing.id);
        if let Some(listing) = listing {
            let claim = format!("c_scalc {listing} {} 1 1 {price}", vnum.get());
            self.send(index, &[&claim])?;
            self.advance(1000)?;
        }
        Ok(())
    }

    /// [`Self::talk`] to one placement.
    fn talk_to(
        &mut self,
        index: usize,
        (map, spawn, cell, dialog): (ids::MapId, ids::SpawnId, content::CellPos, u32),
    ) -> Result<(), ProbeFailure> {
        let content = Arc::clone(&self.current);
        let Some(client) = self.clients.get(index) else {
            return Ok(());
        };
        let (channel, name) = (client.channel, client.name.clone());
        let args = format!("player={name} map={map} x={} y={}", cell.x, cell.y);
        self.command(channel, "player.teleport", &args)
            .map_err(|e| ProbeFailure::setup(format!("player.teleport {args}: {e}")))?;
        let args = format!("amount=1000000 player={name}");
        self.command(channel, "player.gold", &args)
            .map_err(|e| ProbeFailure::setup(format!("player.gold {args}: {e}")))?;
        self.pump()?;
        let npc = self
            .player(index)
            .and_then(game_api::Player::instance)
            .and_then(|instance| {
                let world = self.shard_of(index)?.world();
                world
                    .npcs(instance)
                    .find(|(_, npc)| npc.spawn() == Some(spawn))
                    .map(|(_, npc)| npc.client_id().get())
            });
        let Some(id) = npc else {
            return Ok(());
        };
        let mut lines = vec![format!("npc_req 2 {id}")];
        let buttons = content.dialogs().get(dialog);
        if let Some(&(kind, arg)) = buttons.and_then(|d| d.runs.first()) {
            lines.push(format!("n_run {kind} {arg} 2 {id}"));
        }
        let shop = content.shops().get(spawn).map(|(_, shop)| shop);
        // The first service window of its shop's sign (the engine's read of the shop and its sign, council P7A N1).
        let service = shop
            .and_then(|shop| content.dialogs().sign(shop.sign))
            .and_then(|sign| {
                content::SERVICE_RUNS
                    .iter()
                    .find(|&&(service, _, _)| sign.services.contains(&service))
            });
        if let Some(&(_, kind, arg)) = service {
            lines.push(format!("n_run {kind} {} 2 {id}", arg.unwrap_or(0)));
        }
        // Each tab of its shop (a dialog's `shopping` names the sign, the window sends the shop's tabs).
        let mut tabs: Vec<u8> = shop.map_or_else(Vec::new, |shop| {
            shop.items
                .iter()
                .map(|row| row.tab)
                .chain(shop.skills.iter().map(|row| row.tab))
                .collect()
        });
        tabs.sort_unstable();
        tabs.dedup();
        for &tab in &tabs {
            lines.push(format!("shopping {tab} 0 2 {id}"));
            // An item row's slot (one bought), or a skill (the purchase checked: the reads of the skill shop).
            let first = shop.and_then(|shop| {
                shop.items_on(tab)
                    .next()
                    .map(|row| format!("buy 2 {id} {} 1", row.slot))
                    .or_else(|| {
                        shop.skills_on(tab)
                            .next()
                            .map(|row| format!("buy 2 {id} {} 0", row.skill.get()))
                    })
            });
            lines.extend(first);
        }
        if let Some(&(kind, arg)) = buttons.and_then(|d| d.runs.iter().find(|&&(kind, _)| kind == 14)) {
            lines.push(format!("n_run {kind} {arg} 2 {id}"));
            let recipes = content.recipes();
            let made = recipes
                .of(content::Producer::Npc(spawn))
                .next()
                .map(|recipe| recipe.item.get());
            if let Some(item) = made {
                lines.push(format!("pdtse 1 {item}"));
            }
        }
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        self.send(index, &lines)?;
        self.drink(index)?;
        let args = format!("npc={}", spawn.get());
        self.command(channel, "npc.inspect", &args)
            .map_err(|e| ProbeFailure::setup(format!("npc.inspect {args}: {e}")))?;
        self.pump()?;
        // The upgrade window (`n_run 2`) when the NPC offers it, by a button of its dialog or a service of its shop's
        // sign (as `Ctx::npc_offers_run`): an attempt in it (task 7.5), and in the rarity window (`n_run 12 7`).
        let sign = shop.and_then(|shop| content.dialogs().sign(shop.sign));
        let offers = |kind: i32, arg: i32| {
            buttons.is_some_and(|d| d.offers_run(kind, arg)) || sign.is_some_and(|s| s.offers_run(kind, arg))
        };
        if offers(2, 0) {
            let rarity = offers(12, 7).then(|| format!("n_run 12 7 2 {id}"));
            self.upgrade(index, &format!("n_run 2 0 2 {id}"), rarity.as_deref())?;
        }
        Ok(())
    }

    /// Client `index` opens its NPC's upgrade window again (`open`: the crafting list replaced it), then tries an
    /// equipment upgrade on a new weapon of the first kind the table upgrades, without its materials (the upgrades
    /// system's reads: the table, the item's definition, its name for the missing material), and uses the cellon eraser
    /// with nothing to point at (the upgrade items' table: the perfume and the eraser). Then, when the dialog opens the
    /// rarity window (`rarity`) and the content has a shell amulet, it wears one and gambles a new weapon of rarity −1
    /// of the amulet's kind with the rarity table's materials: a rarity below 0 always succeeds, so the amulet's shell is
    /// drawn (the shell tables). It tries rune carving and learning a tattoo without their materials (task 7.6), and
    /// uses the first free card scroll (its window: the card tables, task 7.7). Nothing for what the content has not.
    fn upgrade(&mut self, index: usize, open: &str, rarity: Option<&str>) -> Result<(), ProbeFailure> {
        let content = Arc::clone(&self.current);
        let Some(client) = self.clients.get(index) else {
            return Ok(());
        };
        let (channel, name, character) = (client.channel, client.name.clone(), client.character.get());
        let rules = content.upgrade_rules();
        let weapon = |heroic: Option<bool>| {
            content.items().iter().find(|item| {
                let stats = item.stats();
                stats.slot == Some(EquipSlot::MainWeapon)
                    && heroic.is_none_or(|heroic| stats.heroic == heroic)
                    && rules.upgrade(stats.heroic, 0).is_some()
            })
        };
        let mut lines = vec![open.to_owned()];
        if let Some(weapon) = weapon(None)
            && let Some(slot) = self.create(channel, &format!("vnum={} player={name}", weapon.id().get()))?
        {
            lines.push(format!("up_gr 1 0 {slot}"));
        }
        let eraser = content.cellons().costs().eraser;
        if eraser != 0
            && let Some(slot) = self.create(channel, &format!("vnum={eraser} player={name}"))?
        {
            lines.push(format!("u_i 1 {character} 1 {slot}"));
        }
        // Rune carving on a new main weapon and learning a tattoo from the first design's book, both without their
        // materials (task 7.6: the carving table, the designs and their skills are read before the refusal).
        if let Some(weapon) = weapon(None)
            && let Some(slot) = self.create(channel, &format!("vnum={} player={name}", weapon.id().get()))?
        {
            lines.push(format!("up_gr 83 1 0 {slot}"));
        }
        if let Some(design) = content.tattoos().designs().first()
            && let Some(book) = content.item(design.item)
            && let Some(slot) = self.create(channel, &format!("vnum={} player={name}", design.item.get()))?
        {
            lines.push(format!("up_gr 81 {} {slot}", book.attributes().pocket.code()));
        }
        let amulet = rules.rarity().amulet.iter().find(|row| row.shell);
        if let (Some(rarity), Some(amulet)) = (rarity, amulet)
            && let Some(weapon) = weapon(Some(amulet.heroic))
            && let Some(worn) = self.create(channel, &format!("vnum={} player={name}", amulet.item))?
        {
            for material in &rules.rarity().materials {
                let args = format!("vnum={} amount={} player={name}", material.item, material.amount);
                self.create(channel, &args)?;
            }
            let args = format!("vnum={} rarity=-1 player={name}", weapon.id().get());
            if let Some(slot) = self.create(channel, &args)? {
                lines.push(format!("wear {worn} 0"));
                lines.push(rarity.to_owned());
                lines.push(format!("up_gr 7 0 {slot}"));
            }
        }
        // A free card scroll's use, last (it opens its own window): the card tables are read (task 7.7).
        if let Some(scroll) = content.specialists().cards().free_scroll.first()
            && let Some(item) = content.item(ids::ItemVnum::new(scroll.item))
            && let Some(slot) = self.create(channel, &format!("vnum={} player={name}", scroll.item))?
        {
            let pocket = item.attributes().pocket.code();
            lines.push(format!("u_i 1 {character} {pocket} {slot}"));
        }
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        self.send(index, &lines)?;
        self.pump().map(drop)
    }

    /// `item.create` with `args`: the pocket slot the item went to, if the answer names one.
    fn create(&mut self, channel: ChannelId, args: &str) -> Result<Option<u8>, ProbeFailure> {
        let made = self
            .command(channel, "item.create", args)
            .map_err(|e| ProbeFailure::setup(format!("item.create {args}: {e}")))?;
        Ok(made
            .split_once("\"slot\":")
            .and_then(|(_, rest)| rest.split(|c: char| !c.is_ascii_digit()).next()?.parse::<u8>().ok()))
    }

    /// A monster of the content's weakest hostile kind with skills and drops (`ai.hostility` 1) put next to client
    /// `index` by `monster.spawn`, then three seconds for the AI to notice it and attack (`docs/spec/monsters/ai.md`).
    /// Nothing when the content has no such kind.
    fn encounter(&mut self, index: usize, partner: Option<usize>) -> Result<(), ProbeFailure> {
        let content = Arc::clone(&self.current);
        // The weakest such kind with a drop list (the first of the lowest level): the kills below need its drops, and
        // a weak one leaves the players standing for the rest of the activity.
        let hostile = content
            .monsters()
            .iter()
            .filter(|monster| {
                !monster.skills.is_empty()
                    && content.drops().contains(monster.id)
                    && monster
                        .ai
                        .iter()
                        .any(|(row, value)| &**row == "hostility" && *value == 1)
            })
            .min_by_key(|monster| monster.level);
        let (Some(monster), Some(client)) = (hostile, self.clients.get(index)) else {
            return Ok(());
        };
        let (channel, name) = (client.channel, client.name.clone());
        let args = format!("vnum={} player={name}", monster.id.get());
        let spawned = self
            .command(channel, "monster.spawn", &args)
            .map_err(|e| ProbeFailure::setup(format!("monster.spawn {args}: {e}")))?;
        // A card on the client and on the monster (the buffs system's reads of the cards and the monsters).
        if let Some(card) = content.cards().iter().next() {
            let mut calls = vec![format!("card={} player={name}", card.id.get())];
            if let Some(id) = first_id(&spawned) {
                calls.push(format!("card={} monster={id} player={name}", card.id.get()));
            }
            for args in calls {
                self.command(channel, "buff.apply", &args)
                    .map_err(|e| ProbeFailure::setup(format!("buff.apply {args}: {e}")))?;
            }
        }
        self.advance(3_000)?;
        // The client learns a skill (combat's read of the skills, whatever the monster did) ...
        if let Some(skill) = content.skills().iter().next() {
            let args = format!("skill={} player={name}", skill.id.get());
            self.command(channel, "skill.learn", &args)
                .map_err(|e| ProbeFailure::setup(format!("skill.learn {args}: {e}")))?;
            // ... and explains a hit of it on the monster, every modifier with its source and text (combat's reads of
            // the texts and of the card names in them) ...
            if let Some(id) = first_id(&spawned) {
                let args = format!("attacker={name} target={id} skill={}", skill.id.get());
                self.command(channel, "combat.explain", &args)
                    .map_err(|e| ProbeFailure::setup(format!("combat.explain {args}: {e}")))?;
            }
        }
        // ... kills monsters of that kind until an item lies on the ground (the rewards' reads of the monsters, the
        // drop lists, the maps and the grids), and picks it up (the inventory's reads of the ground's rules and the
        // item's name) ...
        self.loot(index, monster.id.get(), partner)?;
        // ... then dies and, without an answer, revives at its map's save point (combat's reads of the save points
        // and the grids).
        let args = format!("player={name}");
        self.command(channel, "player.kill", &args)
            .map_err(|e| ProbeFailure::setup(format!("player.kill {args}: {e}")))?;
        let forced = content.progression().revive().forced_delay_ms;
        self.advance(u64::from(forced) + 500)
    }

    /// Client `index`'s team members on its map attack a hostile monster put next to it, then its pet falls (see
    /// [`ProbeWorld::activity`]). Nothing when the content has no hostile kind or the client no team on its map.
    fn mates_fight(&mut self, index: usize) -> Result<(), ProbeFailure> {
        let content = Arc::clone(&self.current);
        // The weakest hostile kind (the first of the lowest level), so the mates' hits and skills land before it fells
        // them.
        let hostile = content
            .monsters()
            .iter()
            .filter(|monster| {
                monster
                    .ai
                    .iter()
                    .any(|(row, value)| &**row == "hostility" && *value == 1)
            })
            .min_by_key(|monster| monster.level);
        let (Some(monster), Some(client)) = (hostile, self.clients.get(index)) else {
            return Ok(());
        };
        let (channel, name, session) = (client.channel, client.name.clone(), client.session);
        let spawn = format!("vnum={} moves=no player={name}", monster.id.get());
        let spawned = self
            .command(channel, "monster.spawn", &spawn)
            .map_err(|e| ProbeFailure::setup(format!("monster.spawn {spawn}: {e}")))?;
        let mates: Vec<u32> = self
            .shard_of(index)
            .and_then(|shard| {
                let world = shard.world();
                let player = world.player(world.player_by_session(session)?)?;
                Some(
                    player
                        .companions()?
                        .team_members()
                        .filter_map(game_api::Companion::mate)
                        .filter_map(|mate| world.mate(mate).map(|m| m.client_id().get()))
                        .collect(),
                )
            })
            .unwrap_or_default();
        let (map, owner_cell) = self
            .shard_of(index)
            .and_then(|shard| {
                let world = shard.world();
                let at = world.player(world.player_by_session(session)?)?.location()?;
                Some((at.map.get(), Some(at.cell)))
            })
            .unwrap_or((0, None));
        if let Some(target) = first_id(&spawned) {
            // The partner's card skill first (its first slot, `partner_gear`): a ranked debuff (combat's read of the
            // companion rules), cast from its owner's cell (`ptctl`: the monster stands within 3 of it) before the
            // mates' hits can kill the monster.
            if let Some(partner) = mates.first() {
                if let Some(cell) = owner_cell {
                    self.send(index, &[&format!("ptctl {map} 1 {partner} {} {}", cell.x, cell.y)])?;
                }
                self.send(index, &[&format!("u_ps {partner} 3 {target} 0 0 0")])?;
            }
            for mate in &mates {
                self.send(index, &[&format!("suctl 0 1 {mate} 3 {target}")])?;
            }
        }
        self.pump()?;
        if !mates.is_empty() {
            let args = format!("kind=pet player={name}");
            // Refused when the pet fell already (the monster's hits): its death ran anyway.
            let _ = self.command(channel, "mate.kill", &args);
        }
        let kill = format!("radius=3 player={name}");
        let _ = self.command(channel, "monster.kill", &kill);
        self.pump().map(drop)
    }

    /// Client `inviter` invites client `invited` into a group (`pjoin 1`), which accepts (`pjoin 3`).
    fn party(&mut self, inviter: usize, invited: usize) -> Result<(), ProbeFailure> {
        let (Some(a), Some(b)) = (self.clients.get(inviter), self.clients.get(invited)) else {
            return Ok(());
        };
        let (a, b) = (a.character.get(), b.character.get());
        self.send(inviter, &[&format!("pjoin 1 {b}")])?;
        self.send(invited, &[&format!("pjoin 3 {a}")])?;
        self.pump().map(drop)
    }

    /// Client `asker` asks client `asked` to trade (`req_exc 1`), which accepts (`req_exc 2`); `asked` offers its first
    /// item of the equipment, main or etc pocket and `asker` cancels (`req_exc 4`). Then a second trade, where both
    /// offer nothing and confirm (`exc_list 0 0`, `req_exc 3`), which ends in a joint save.
    fn trade(&mut self, asker: usize, asked: usize) -> Result<(), ProbeFailure> {
        let (Some(a), Some(b)) = (self.clients.get(asker), self.clients.get(asked)) else {
            return Ok(());
        };
        let (a, b) = (a.character.get(), b.character.get());
        let open = |world: &mut Self| -> Result<(), ProbeFailure> {
            world.send(asker, &[&format!("req_exc 1 {b}")])?;
            world.send(asked, &[&format!("req_exc 2 {a}")])
        };
        let first = self.player(asked).and_then(|player| {
            [ids::Pocket::Equipment, ids::Pocket::Main, ids::Pocket::Etc]
                .into_iter()
                .find_map(|pocket| player.items().pocket(pocket).next().map(|(slot, _)| (pocket, slot)))
        });
        if let Some((pocket, slot)) = first {
            open(self)?;
            self.send(asked, &[&format!("exc_list 0 0 {} {slot} 1", pocket.code())])?;
            self.send(asker, &["req_exc 4"])?;
        }
        open(self)?;
        self.send(asker, &["exc_list 0 0"])?;
        self.send(asked, &["exc_list 0 0"])?;
        self.send(asker, &["req_exc 3"])?;
        self.send(asked, &["req_exc 3"])?;
        self.pump().map(drop)
    }

    /// Client `index` kills monsters of `vnum` spawned next to it (at most [`LOOT_KILLS`]) until an item other than
    /// gold lies within its reach, then picks it up (`get`). Nothing more when none dropped. With a group `partner`,
    /// the drops are shared: whichever of the two does not own the item tries first (refused, by the grouped owner's
    /// time), then the client.
    fn loot(&mut self, index: usize, vnum: u32, partner: Option<usize>) -> Result<(), ProbeFailure> {
        let content = Arc::clone(&self.current);
        let gold = content.progression().gold().item;
        let Some(client) = self.clients.get(index) else {
            return Ok(());
        };
        let (channel, name) = (client.channel, client.name.clone());
        for _ in 0..LOOT_KILLS {
            // The hero is healed when alive (a dead one is refused, and picks nothing up anyway).
            let _ = self.command(channel, "player.heal", &format!("player={name}"));
            let spawn = format!("vnum={vnum} moves=no player={name}");
            self.command(channel, "monster.spawn", &spawn)
                .map_err(|e| ProbeFailure::setup(format!("monster.spawn {spawn}: {e}")))?;
            let kill = format!("radius=3 player={name}");
            self.command(channel, "monster.kill", &kill)
                .map_err(|e| ProbeFailure::setup(format!("monster.kill {kill}: {e}")))?;
            self.pump()?;
            let found = self.shard_of(index).and_then(|shard| {
                let world = shard.world();
                let player = world.player(world.player_by_session(self.clients.get(index)?.session)?)?;
                let at = player.location()?;
                world
                    .ground_items(at.instance)
                    .find(|(_, item)| {
                        item.vnum.get() != gold
                            && item.cell().x.abs_diff(at.cell.x) <= 2
                            && item.cell().y.abs_diff(at.cell.y) <= 2
                    })
                    .map(|(_, item)| (player.character(), item.client_id().get(), item.owner))
            });
            if let Some((character, id, owner)) = found {
                if let Some(other) = partner.and_then(|p| self.clients.get(p).map(|c| (p, c.character)))
                    && owner == Some(character)
                {
                    self.send(other.0, &[&format!("get 1 {} {id}", other.1.get())])?;
                }
                self.send(index, &[&format!("get 1 {} {id}", character.get())])?;
                return self.pump().map(drop);
            }
        }
        Ok(())
    }

    /// Moves the clock, then reads what the clients got.
    pub fn advance(&mut self, ms: u64) -> Result<(), ProbeFailure> {
        self.sim.advance(ms).map_err(|e| ProbeFailure::sim("advancing", &e))?;
        self.pump().map(drop)
    }

    /// Where client `index` stands on the server: its map, its cell and its character.
    pub fn located(&self, index: usize) -> Option<(MapId, CellPos, CharacterId)> {
        let player = self.player(index)?;
        let at = player.location()?;
        Some((at.map, at.cell, player.character()))
    }

    /// The shard of the client `index`'s channel now.
    #[must_use]
    pub fn shard_of(&self, index: usize) -> Option<&shard::Shard> {
        self.sim.shard_of(self.clients.get(index)?.channel)
    }

    /// The character of the client `index`.
    #[must_use]
    pub fn character(&self, index: usize) -> Option<CharacterId> {
        self.clients.get(index).map(|client| client.character)
    }

    /// The player of the client `index`, on the shard of its channel now.
    #[must_use]
    pub fn player(&self, index: usize) -> Option<&game_api::Player> {
        let client = self.clients.get(index)?;
        let shard = self.sim.shard_of(client.channel)?;
        let world = shard.world();
        world.player(world.player_by_session(client.session)?)
    }
}

impl ProbeFailure {
    fn sim(what: &str, error: &SimError) -> Self {
        Self::setup(format!("{what}: {error}"))
    }
}

/// The most monsters [`ProbeWorld::loot`] kills waiting for a drop.
pub const LOOT_KILLS: usize = 40;

/// The slot the probe players wear the probe item in (`content::probe::probe_item`), if it is worn at all.
/// The standing player's team: a partner of the content's first monster, whose level the `Monsters` mutation changes
/// (a companion's definition changed while it stands on the map, plan phase 6), and a pet of the first monster with
/// skills (the companions' read of a pet's monster skills when it attacks), the first monster when none has any.
fn team(content: &Content) -> Vec<game_api::Companion> {
    let Some(first) = content.monsters().iter().next() else {
        return Vec::new();
    };
    let pet = content
        .monsters()
        .iter()
        .find(|monster| !monster.skills.is_empty())
        .unwrap_or(first);
    [
        (game_api::CompanionRef::partner(0), first.id),
        (game_api::CompanionRef::pet(0), pet.id),
    ]
    .into_iter()
    .map(|(at, monster)| game_api::Companion::new(at, monster, 1, 0, 1000, (1, 1), None, true, 0))
    .collect()
}

/// The standing player's partner wears a copy of its owner's armour with the same shell and rune lines and the
/// content's first partner card, and a second copy of the armour waits in the equipment pocket's first slot: a
/// partner's sheet reads the item, shell and rune parts, its card's look the item attributes, and the partner's
/// `wear` the monsters and the companion tables (`docs/spec/companions/stats.md`). Their numbers are the armour's
/// plus 13 to 15.
fn partner_gear(content: &Content, mut items: ItemsSnapshot, character: u64) -> ItemsSnapshot {
    let id = |k: u64| ItemInstanceId::new(1_000_000 + character * 16 + k);
    let armour = items
        .items
        .iter()
        .find(|(place, _)| *place == ItemPlace::Worn(EquipSlot::Armor))
        .map(|(_, item)| item.clone());
    if let Some(armour) = armour {
        let mut worn = armour.clone();
        worn.id = id(15);
        let place = ItemPlace::Partner {
            mate: 0,
            part: ids::PartnerPart::Armor,
        };
        items.items.push((place, worn));
        let mut spare = armour;
        spare.id = id(14);
        let pocket = ItemPlace::Pocket(ids::Pocket::Equipment, 0);
        if items.items.iter().all(|(place, _)| *place != pocket) {
            items.items.push((pocket, spare));
        }
    }
    // The partner card whose ranked debuff costs the least MP (the first on a tie: a partner has little MP at level 1),
    // else the first partner card.
    let partner_card = |item: &&content::ItemDef| {
        item.stats().slot == Some(EquipSlot::Specialist) && item.stats().specialist.is_some_and(|card| card.partner)
    };
    let debuff_of =
        |item: &content::ItemDef| ranked_debuff(content, item.stats().specialist.map_or(0, |card| card.morph));
    let card = content
        .items()
        .iter()
        .filter(partner_card)
        .filter_map(|item| Some((item, debuff_of(item)?.mp_cost)))
        .min_by_key(|&(_, mp)| mp)
        .map(|(item, _)| item)
        .or_else(|| content.items().iter().find(partner_card));
    if let Some(card) = card {
        let place = ItemPlace::Partner {
            mate: 0,
            part: ids::PartnerPart::Specialist,
        };
        let mut instance = ItemInstance::new(id(13), card.id(), 1);
        if let Some(skill) = debuff_of(card) {
            instance.set_partner(PartnerProgress {
                agility: 0,
                skills: [
                    Some(PartnerSkill {
                        skill: skill.id,
                        rank: 1,
                    }),
                    None,
                    None,
                ],
            });
        }
        items.items.push((place, instance));
    }
    items.items.sort_by_key(|(place, _)| *place);
    items
}

/// The content's cheapest partner skill (in MP, the first on a tie) of the card skills `upgrade_type` that debuffs its
/// enemies: the card learns it
/// in its first slot at rank 1, and the partner casts it at the monster of [`ProbeWorld::mates_fight`], so combat
/// reads the ranked card its debuff lands as (`CompanionRules`, council P6B T6).
fn ranked_debuff(content: &Content, upgrade_type: u16) -> Option<&content::SkillDef> {
    content
        .skills()
        .iter()
        .filter(|skill| {
            skill.kind == content::SkillKind::Partner
                && skill.upgrade_type == upgrade_type
                && skill.affects == content::SkillAffects::DebuffForEnemies
        })
        .min_by_key(|skill| skill.mp_cost)
}

fn worn_probe_slot(content: &Content) -> Option<EquipSlot> {
    let item = content::probe::probe_item(content)?;
    content.item(item)?.stats().slot
}

/// What every probe player wears, so the readers of the item parts are exercised (plan, "The probe": both weapons,
/// armour, a jewel with cellons, shells and runes, a fairy, two tattoos): the probe item in its slot with a shell line
/// and a rune line; the content's first item of each other slot of a secondary weapon, armour, jewel (with cellon
/// slots) and fairy; the armour with a shell line and a rune line, the jewel with a cellon line per slot (two at
/// most); the first skill of each of the first two tattoo designs at level 1. Lines take their option's least value
/// at the lowest grade or level. Item numbers are a million plus the character's number times 16 plus a few: unique in
/// the probe world, and above the simulator's first blocks.
pub fn gear(content: &Content, character: u64) -> ItemsSnapshot {
    let id = |k: u64| ItemInstanceId::new(1_000_000 + character * 16 + k);
    let shell = |armor: bool| -> Option<ShellLines> {
        let option = content.shells().options().iter().find(|option| option.armor == armor)?;
        let (grade, [least, _]) = *option.ranges.first()?;
        // Ranges are a level-100 shell's (`docs/spec/content/format.md` §2): at level 100 the least value is drawn as is.
        Some(ShellLines::new(
            100,
            Box::new([ShellLine {
                grade,
                option: option.id,
                value: least.max(1),
                weight: 0,
            }]),
        ))
    };
    let rune = |armor: bool| -> Option<RuneLines> {
        let rune = content.runes().runes().iter().find(|rune| rune.armor == armor)?;
        Some(RuneLines::new(1, Box::new([RuneLine { rune: rune.id, tier: 1 }])))
    };
    let mut items: Vec<(ItemPlace, ItemInstance)> = Vec::new();
    let mut put = |slot: EquipSlot, vnum: ItemVnum, lines: Lines| {
        if items.iter().any(|(place, _)| *place == ItemPlace::Worn(slot)) {
            return;
        }
        let mut item = ItemInstance::new(id(items.len() as u64 + 1), vnum, 1);
        item.lines = (!lines.is_empty()).then(|| Box::new(lines));
        items.push((ItemPlace::Worn(slot), item));
    };
    if let (Some(vnum), Some(slot)) = (content::probe::probe_item(content), worn_probe_slot(content)) {
        let weapon = content
            .item(vnum)
            .is_some_and(|item| item.stats().kind == ItemKind::Weapon);
        let lines = Lines {
            shell: shell(false).filter(|_| weapon),
            runes: rune(false).or_else(|| {
                content
                    .runes()
                    .runes()
                    .first()
                    .map(|r| RuneLines::new(1, Box::new([RuneLine { rune: r.id, tier: 1 }])))
            }),
            ..Lines::default()
        };
        put(slot, vnum, lines);
    }
    let first = |slots: &[EquipSlot]| {
        content
            .items()
            .iter()
            .find(|item| {
                item.stats().slot.is_some_and(|slot| slots.contains(&slot))
                    && (!slots.contains(&EquipSlot::Ring) || item.stats().cellons.is_some())
            })
            .and_then(|item| Some((item.stats().slot?, item.id(), item.stats().cellons)))
    };
    if let Some((slot, vnum, _)) = first(&[EquipSlot::SecondaryWeapon]) {
        put(slot, vnum, Lines::default());
    }
    if let Some((slot, vnum, _)) = first(&[EquipSlot::Armor]) {
        let lines = Lines {
            shell: shell(true),
            runes: rune(true),
            ..Lines::default()
        };
        put(slot, vnum, lines);
    }
    if let Some((slot, vnum, cellons)) = first(&[EquipSlot::Ring, EquipSlot::Necklace, EquipSlot::Bracelet]) {
        let slots = usize::from(cellons.map_or(0, |c| c.slots)).min(2);
        let lines: Vec<CellonLine> = content
            .cellons()
            .options()
            .iter()
            .take(slots)
            .filter_map(|option| {
                Some(CellonLine {
                    option: option.id,
                    value: option.ranges.first()?[0].max(1),
                })
            })
            .collect();
        put(
            slot,
            vnum,
            Lines {
                cellons: lines.into_boxed_slice(),
                ..Lines::default()
            },
        );
    }
    if let Some((slot, vnum, _)) = first(&[EquipSlot::Fairy]) {
        put(slot, vnum, Lines::default());
    }
    // A player's specialist card: the specialists system reads its definition at `sl`, the inventory its skills at
    // `slinfo`; its perfection values (one point each) make the transformed sheet read `[perfection_effects]` (D139).
    let card = content.items().iter().find(|item| {
        item.stats().slot == Some(EquipSlot::Specialist) && item.stats().specialist.is_some_and(|card| !card.partner)
    });
    if let Some(card) = card {
        let progress = game_api::items::SpecialistProgress {
            perfection: game_api::items::Perfection {
                count: 8,
                values: [1; 8],
            },
            ..game_api::items::SpecialistProgress::NEW
        };
        put(
            EquipSlot::Specialist,
            card.id(),
            Lines {
                specialist: Some(progress),
                ..Lines::default()
            },
        );
    }
    let mut tattoos = [None; 2];
    let skills = content
        .tattoos()
        .designs()
        .iter()
        .filter_map(|design| design.skills.first().copied())
        .filter(|&skill| content.skill(skill).is_some());
    for (slot, skill) in tattoos.iter_mut().zip(skills) {
        *slot = Some(Tattoo { skill, level: 1 });
    }
    items.sort_by_key(|(place, _)| *place);
    ItemsSnapshot {
        items,
        tattoos,
        ..ItemsSnapshot::default()
    }
}

//! [`Population`]: what stands on one map instance besides its players' rows — its monsters, NPCs, ground items and
//! the players' mates, the client ID counter and its index, the respawns due, and the spatial index of everything on
//! it, players included (`docs/spec/monsters/entities.md`). The instance owns it, so a dropped instance takes all of it along (plan §6).

use crate::attackers::{Attacker, Attackers};
use crate::effects::Effects;
use crate::entity::{ClientId, Entity, EntityKind, Local};
use crate::ground::{GroundItem, NewGroundItem};
use crate::mates::{Mate, NewMate};
use crate::monsters::{Monster, NewMonster};
use crate::npcs::{NewNpc, Npc};
use crate::slab::{Slab, SlabKey, SlabLayoutError};
use crate::spatial::SpatialIndex;
use crate::time::GameTime;
use content::CellPos;
use ids::SpawnId;

/// A monster slot without a list in the pool.
const NO_PLACE: u32 = u32::MAX;

/// A monster's placement waiting to come back: due at `due` (the map tick checks, D82).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Respawn {
    /// When it is due.
    pub due: GameTime,
    /// The placement.
    pub spawn: SpawnId,
}

/// The entities of one map instance (see the module documentation).
#[derive(Debug)]
pub(crate) struct Population {
    pub(crate) monsters: Slab<Monster>,
    pub(crate) npcs: Slab<Npc>,
    pub(crate) ground: Slab<GroundItem>,
    pub(crate) mates: Slab<Mate>,
    /// The client ID the next entity gets; 0 once the last (`u32::MAX`) was given: the instance has none left.
    next_client_id: u32,
    /// Whether a spawn was refused for want of a client ID already (reported once: [`Population::first_refusal`]).
    refused: bool,
    /// Every monster, NPC, ground item and mate by client ID. IDs only grow, so a new one goes at the end.
    by_client_id: Vec<(ClientId, Local)>,
    /// The respawns due, by due time then placement.
    respawns: Vec<Respawn>,
    /// The attacker lists of the monsters that remember any, and the free places: the pool grows to the most monsters
    /// engaged at once and keeps its capacity.
    engaged: Vec<Attackers>,
    free_engaged: Vec<u32>,
    /// Each monster slot's place in the pool ([`NO_PLACE`]: none), by slot index.
    places: Vec<u32>,
    /// The running buffs of the monsters that have any, by slot (`docs/spec/combat/buffs.md` §1): off the monster's
    /// row, which stays within its budget.
    buffed: Vec<(SlabKey, Box<Effects>)>,
    pub(crate) spatial: SpatialIndex,
}

impl Default for Population {
    fn default() -> Self {
        Self {
            monsters: Slab::new(),
            npcs: Slab::new(),
            ground: Slab::new(),
            mates: Slab::new(),
            next_client_id: 1,
            refused: false,
            by_client_id: Vec::new(),
            respawns: Vec::new(),
            engaged: Vec::new(),
            free_engaged: Vec::new(),
            places: Vec::new(),
            buffed: Vec::new(),
            spatial: SpatialIndex::default(),
        }
    }
}

impl Population {
    /// A new client ID; `None` once the counter gave its last (`u32::MAX`): an instance would need billions of spawns
    /// to get there, and then refuses every further one rather than give a number twice (`entities.md` §1).
    fn take_client_id(&mut self) -> Option<ClientId> {
        if self.next_client_id == 0 {
            return None;
        }
        let id = ClientId::new(self.next_client_id);
        // `u32::MAX + 1` wraps to 0: no number left.
        self.next_client_id = self.next_client_id.wrapping_add(1);
        Some(id)
    }

    /// After a refused spawn: whether it is the instance's first, so the host hears of it once.
    pub(crate) fn first_refusal(&mut self) -> bool {
        !core::mem::replace(&mut self.refused, true)
    }

    pub(crate) const fn next_client_id(&self) -> u32 {
        self.next_client_id
    }

    /// Lists `local` under `id`: at the end, unless a restore lists them out of order.
    fn index(&mut self, id: ClientId, local: Local) {
        match self.by_client_id.last() {
            Some(&(last, _)) if last >= id => {
                let at = self.by_client_id.partition_point(|&(other, _)| other < id);
                self.by_client_id.insert(at, (id, local));
            }
            _ => self.by_client_id.push((id, local)),
        }
    }

    fn unindex(&mut self, id: ClientId) {
        if let Ok(at) = self.by_client_id.binary_search_by_key(&id, |&(other, _)| other) {
            self.by_client_id.remove(at);
        }
    }

    pub(crate) fn by_client_id(&self, kind: EntityKind, id: ClientId) -> Option<Local> {
        let at = self.by_client_id.binary_search_by_key(&id, |&(other, _)| other).ok()?;
        let &(_, local) = self.by_client_id.get(at)?;
        (local.kind() == kind).then_some(local)
    }

    pub(crate) fn add_monster(&mut self, new: NewMonster, now: GameTime) -> Option<SlabKey> {
        let id = self.take_client_id()?;
        Some(self.insert_monster(Monster::new(new, id, now)))
    }

    pub(crate) fn insert_monster(&mut self, monster: Monster) -> SlabKey {
        let (id, cell) = (monster.client_id(), monster.cell());
        let slot = self.monsters.insert(monster);
        self.index(id, Local::Monster(slot));
        self.spatial.insert(Local::Monster(slot), cell);
        slot
    }

    pub(crate) fn remove_monster(&mut self, slot: SlabKey) -> Option<Monster> {
        self.forget_attackers(slot);
        self.take_effects(slot);
        let monster = self.monsters.remove(slot)?;
        self.unindex(monster.client_id());
        self.spatial.remove(Local::Monster(slot), monster.cell());
        Some(monster)
    }

    pub(crate) fn move_monster(&mut self, slot: SlabKey, cell: CellPos) -> bool {
        let Some(monster) = self.monsters.get_mut(slot) else {
            return false;
        };
        let from = monster.cell();
        monster.set_cell(cell);
        self.spatial.moved(Local::Monster(slot), from, cell);
        true
    }

    pub(crate) fn add_npc(&mut self, new: NewNpc) -> Option<SlabKey> {
        let id = self.take_client_id()?;
        Some(self.insert_npc(Npc::new(new, id)))
    }

    pub(crate) fn insert_npc(&mut self, npc: Npc) -> SlabKey {
        let (id, cell) = (npc.client_id(), npc.cell());
        let slot = self.npcs.insert(npc);
        self.index(id, Local::Npc(slot));
        self.spatial.insert(Local::Npc(slot), cell);
        slot
    }

    pub(crate) fn remove_npc(&mut self, slot: SlabKey) -> Option<Npc> {
        let npc = self.npcs.remove(slot)?;
        self.unindex(npc.client_id());
        self.spatial.remove(Local::Npc(slot), npc.cell());
        Some(npc)
    }

    pub(crate) fn move_npc(&mut self, slot: SlabKey, cell: CellPos) -> bool {
        let Some(npc) = self.npcs.get_mut(slot) else {
            return false;
        };
        let from = npc.cell();
        npc.set_cell(cell);
        self.spatial.moved(Local::Npc(slot), from, cell);
        true
    }

    pub(crate) fn add_ground(&mut self, new: NewGroundItem, now: GameTime) -> Option<SlabKey> {
        let id = self.take_client_id()?;
        Some(self.insert_ground(GroundItem::new(new, id, now)))
    }

    pub(crate) fn insert_ground(&mut self, item: GroundItem) -> SlabKey {
        let (id, cell) = (item.client_id(), item.cell());
        let slot = self.ground.insert(item);
        self.index(id, Local::Ground(slot));
        self.spatial.insert(Local::Ground(slot), cell);
        slot
    }

    pub(crate) fn remove_ground(&mut self, slot: SlabKey) -> Option<GroundItem> {
        let item = self.ground.remove(slot)?;
        self.unindex(item.client_id());
        self.spatial.remove(Local::Ground(slot), item.cell());
        Some(item)
    }

    pub(crate) fn add_mate(&mut self, new: NewMate) -> Option<SlabKey> {
        let id = self.take_client_id()?;
        Some(self.insert_mate(Mate::new(new, id)))
    }

    pub(crate) fn insert_mate(&mut self, mate: Mate) -> SlabKey {
        let (id, cell) = (mate.client_id(), mate.cell());
        let slot = self.mates.insert(mate);
        self.index(id, Local::Mate(slot));
        self.spatial.insert(Local::Mate(slot), cell);
        slot
    }

    pub(crate) fn remove_mate(&mut self, slot: SlabKey) -> Option<Mate> {
        let mate = self.mates.remove(slot)?;
        self.unindex(mate.client_id());
        self.spatial.remove(Local::Mate(slot), mate.cell());
        Some(mate)
    }

    pub(crate) fn move_mate(&mut self, slot: SlabKey, cell: CellPos) -> bool {
        let Some(mate) = self.mates.get_mut(slot) else {
            return false;
        };
        let from = mate.cell();
        mate.set_cell(cell);
        self.spatial.moved(Local::Mate(slot), from, cell);
        true
    }

    // Attackers (`ai.md` §3).

    /// The place in the pool of a monster's list, if it has one.
    fn place(&self, slot: SlabKey) -> Option<u32> {
        self.monsters.get(slot)?;
        self.places
            .get(slot.index() as usize)
            .copied()
            .filter(|&place| place != NO_PLACE)
    }

    /// A monster's attackers (none for a monster that is gone).
    pub(crate) fn attackers(&self, slot: SlabKey) -> &[Attacker] {
        self.place(slot)
            .and_then(|place| self.engaged.get(place as usize))
            .map_or(&[], Attackers::as_slice)
    }

    /// Notes an attacker of a monster at `at` ([`Attackers::note`]), giving the monster a place in the pool if it has
    /// none. Whether the monster exists.
    pub(crate) fn note_attacker(&mut self, slot: SlabKey, entity: Entity, at: GameTime) -> bool {
        self.note_damage(slot, entity, at, 0)
    }

    /// [`Population::note_attacker`], adding `damage` to what `entity` dealt ([`Attackers::note_damage`]).
    pub(crate) fn note_damage(&mut self, slot: SlabKey, entity: Entity, at: GameTime, damage: u64) -> bool {
        if self.monsters.get(slot).is_none() {
            return false;
        }
        let place = match self.place(slot) {
            Some(place) => place,
            None => {
                let place = self.free_engaged.pop().unwrap_or_else(|| {
                    self.engaged.push(Attackers::default());
                    u32::try_from(self.engaged.len() - 1).unwrap_or(NO_PLACE)
                });
                let index = slot.index() as usize;
                if self.places.len() <= index {
                    self.places.resize(index + 1, NO_PLACE);
                }
                if let Some(at) = self.places.get_mut(index) {
                    *at = place;
                }
                place
            }
        };
        if let Some(list) = self.engaged.get_mut(place as usize) {
            list.note_damage(entity, at, damage);
        }
        true
    }

    /// Keeps the attackers of a monster that `keep` accepts; a monster left with none gives its place back.
    pub(crate) fn retain_attackers(&mut self, slot: SlabKey, keep: impl FnMut(&Attacker) -> bool) {
        let Some(place) = self.place(slot) else {
            return;
        };
        let empty = self.engaged.get_mut(place as usize).is_none_or(|list| {
            list.retain(keep);
            list.is_empty()
        });
        if empty {
            self.forget_attackers(slot);
        }
    }

    /// Forgets every attacker of a monster and gives its place back.
    pub(crate) fn forget_attackers(&mut self, slot: SlabKey) {
        let Some(place) = self.place(slot) else {
            return;
        };
        if let Some(at) = self.places.get_mut(slot.index() as usize) {
            *at = NO_PLACE;
        }
        if let Some(list) = self.engaged.get_mut(place as usize) {
            *list = Attackers::default();
            self.free_engaged.push(place);
        }
    }

    // Respawns.

    /// A monster's running buffs.
    pub(crate) fn effects(&self, slot: SlabKey) -> Option<&Effects> {
        let at = self.buffed.binary_search_by_key(&slot, |&(key, _)| key).ok()?;
        self.buffed.get(at).map(|(_, effects)| &**effects)
    }

    /// A monster's running buffs to change, made empty when it has none (`None` for a monster not on the instance).
    pub(crate) fn effects_mut(&mut self, slot: SlabKey) -> Option<&mut Effects> {
        let at = match self.buffed.binary_search_by_key(&slot, |&(key, _)| key) {
            Ok(at) => at,
            Err(at) => {
                self.monsters.get(slot)?;
                self.buffed.insert(at, (slot, Box::default()));
                at
            }
        };
        self.buffed.get_mut(at).map(|(_, effects)| &mut **effects)
    }

    /// Takes a monster's running buffs away (none left: the entry goes).
    pub(crate) fn take_effects(&mut self, slot: SlabKey) -> Option<Box<Effects>> {
        let at = self.buffed.binary_search_by_key(&slot, |&(key, _)| key).ok()?;
        Some(self.buffed.remove(at).1)
    }

    /// The monsters with running buffs, by slot.
    pub(crate) fn buffed(&self) -> &[(SlabKey, Box<Effects>)] {
        &self.buffed
    }

    pub(crate) fn schedule_respawn(&mut self, respawn: Respawn) {
        let at = self.respawns.partition_point(|other| *other <= respawn);
        self.respawns.insert(at, respawn);
    }

    /// The first respawn due at `now`, taken off the list.
    pub(crate) fn due_respawn(&mut self, now: GameTime) -> Option<Respawn> {
        let first = *self.respawns.first()?;
        (first.due <= now).then(|| self.respawns.remove(0))
    }

    /// Takes every respawn of `spawn` off the list; how many.
    pub(crate) fn cancel_respawn(&mut self, spawn: SpawnId) -> usize {
        let before = self.respawns.len();
        self.respawns.retain(|respawn| respawn.spawn != spawn);
        before - self.respawns.len()
    }

    pub(crate) fn respawns(&self) -> &[Respawn] {
        &self.respawns
    }

    // Recordings.

    /// Lays out the empty tables as a recorded instance's were, with its counter ([`Slab::prepare_layout`]).
    pub(crate) fn prepare_layout(&mut self, layout: &PopulationLayout<'_>) -> Result<(), SlabLayoutError> {
        if self.spatial.len() > 0 || !self.by_client_id.is_empty() {
            return Err(SlabLayoutError::NotEmpty);
        }
        self.monsters.prepare_layout(layout.monsters, layout.free_monsters)?;
        self.npcs.prepare_layout(layout.npcs, layout.free_npcs)?;
        self.ground.prepare_layout(layout.ground, layout.free_ground)?;
        self.mates.prepare_layout(layout.mates, layout.free_mates)?;
        self.next_client_id = layout.next_client_id;
        Ok(())
    }

    /// The bytes it holds on the heap (its rows are inline in the tables: monsters and NPCs own nothing else; a
    /// mate's buffs and sheet are its own).
    pub(crate) fn heap_bytes(&self) -> usize {
        self.monsters.heap_bytes()
            + self.npcs.heap_bytes()
            + self.ground.heap_bytes()
            + self.mates.heap_bytes()
            + self.mates.iter().map(|(_, mate)| mate.heap_bytes()).sum::<usize>()
            + self.by_client_id.capacity() * size_of::<(ClientId, Local)>()
            + self.respawns.capacity() * size_of::<Respawn>()
            + self.engaged.capacity() * size_of::<Attackers>()
            + self.free_engaged.capacity() * size_of::<u32>()
            + self.places.capacity() * size_of::<u32>()
            + self.buffed.capacity() * size_of::<(SlabKey, Box<Effects>)>()
            + self
                .buffed
                .iter()
                .map(|(_, effects)| size_of::<Effects>() + effects.heap_bytes())
                .sum::<usize>()
            + self.spatial.heap_bytes()
    }
}

/// How a recorded instance's entity tables were laid out ([`crate::World::prepare_population`]): each table's
/// occupied slots in slot order and free slots in free-list order, and the client ID counter.
#[derive(Clone, Copy, Debug)]
pub struct PopulationLayout<'a> {
    /// The monsters' slots.
    pub monsters: &'a [SlabKey],
    /// The monsters table's free slots.
    pub free_monsters: &'a [SlabKey],
    /// The NPCs' slots.
    pub npcs: &'a [SlabKey],
    /// The NPCs table's free slots.
    pub free_npcs: &'a [SlabKey],
    /// The ground items' slots.
    pub ground: &'a [SlabKey],
    /// The ground table's free slots.
    pub free_ground: &'a [SlabKey],
    /// The mates' slots.
    pub mates: &'a [SlabKey],
    /// The mates table's free slots.
    pub free_mates: &'a [SlabKey],
    /// The client ID the next entity gets.
    pub next_client_id: u32,
}

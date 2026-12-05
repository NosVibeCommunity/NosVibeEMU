//! [`Population`]: what stands on one map instance besides its players' rows — its monsters, NPCs and ground items,
//! the client ID counter and its index, the respawns due, and the spatial index of everything on it, players included
//! (`docs/spec/monsters/entities.md`). The instance owns it, so a dropped instance takes all of it along (plan §6).

use crate::entity::{ClientId, EntityKind, Local};
use crate::ground::{GroundItem, NewGroundItem};
use crate::monsters::{Monster, NewMonster};
use crate::npcs::{NewNpc, Npc};
use crate::slab::{Slab, SlabKey, SlabLayoutError};
use crate::spatial::SpatialIndex;
use crate::time::GameTime;
use content::CellPos;
use ids::SpawnId;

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
    /// The client ID the next entity gets; 0 once the last (`u32::MAX`) was given: the instance has none left.
    next_client_id: u32,
    /// Whether a spawn was refused for want of a client ID already (reported once: [`Population::first_refusal`]).
    refused: bool,
    /// Every monster, NPC and ground item by client ID. IDs only grow, so a new one goes at the end.
    by_client_id: Vec<(ClientId, Local)>,
    /// The respawns due, by due time then placement.
    respawns: Vec<Respawn>,
    pub(crate) spatial: SpatialIndex,
}

impl Default for Population {
    fn default() -> Self {
        Self {
            monsters: Slab::new(),
            npcs: Slab::new(),
            ground: Slab::new(),
            next_client_id: 1,
            refused: false,
            by_client_id: Vec::new(),
            respawns: Vec::new(),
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

    // Respawns.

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
        self.next_client_id = layout.next_client_id;
        Ok(())
    }

    /// The bytes it holds on the heap (its rows are inline in the tables: monsters and NPCs own nothing else).
    pub(crate) fn heap_bytes(&self) -> usize {
        self.monsters.heap_bytes()
            + self.npcs.heap_bytes()
            + self.ground.heap_bytes()
            + self.by_client_id.capacity() * size_of::<(ClientId, Local)>()
            + self.respawns.capacity() * size_of::<Respawn>()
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
    /// The client ID the next entity gets.
    pub next_client_id: u32,
}

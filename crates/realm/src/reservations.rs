//! The reservation ledger of durable operations (D156, `docs/spec/realm/coordinator.md` §5): an operation the realm
//! decided holds what it locks from its reservation until the character's save that writes it is stored (or given up);
//! a second operation on the same key meanwhile is refused, so concurrent buyers, claims and warehouse moves settle in
//! arrival order.

use crate::msg::{RealmOp, RealmOpId, Refusal, ReservationKey, ShardIndex, Tick, WriteResult};
use ids::CharacterId;
use std::collections::BTreeMap;

/// An operation reserved and not final yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reservation {
    /// The shard of the character it is for.
    pub shard: ShardIndex,
    /// The character.
    pub character: CharacterId,
    /// The operation.
    pub op: RealmOp,
    /// How many of its saves failed so far (each is sent again).
    pub attempts: u32,
    /// When it was reserved.
    pub since: Tick,
}

/// What became of a reservation when its write was answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Settled {
    /// Stored: final.
    Final(Reservation),
    /// Given up: released.
    Released(Reservation),
    /// The attempt failed: still held.
    Kept,
    /// No such reservation (answered twice, or released by a fault).
    Unknown,
}

/// The ledger (see the module documentation).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reservations {
    by_op: BTreeMap<RealmOpId, Reservation>,
    by_key: BTreeMap<ReservationKey, RealmOpId>,
    next: u64,
    finalized: u64,
}

impl Reservations {
    /// Reserves `op` for `character` of `shard` at `now`: its number, or [`Refusal::Taken`] while another holds its key.
    ///
    /// # Errors
    /// [`Refusal::Taken`].
    pub fn reserve(
        &mut self,
        shard: ShardIndex,
        character: CharacterId,
        op: RealmOp,
        now: Tick,
    ) -> Result<RealmOpId, Refusal> {
        let key = op.key();
        if self.by_key.contains_key(&key) {
            return Err(Refusal::Taken);
        }
        self.next += 1;
        let id = RealmOpId(self.next);
        self.by_key.insert(key, id);
        self.by_op.insert(
            id,
            Reservation {
                shard,
                character,
                op,
                attempts: 0,
                since: now,
            },
        );
        Ok(id)
    }

    /// The save that writes `op` was answered.
    pub fn settle(&mut self, op: RealmOpId, result: WriteResult) -> Settled {
        match result {
            WriteResult::Failed => match self.by_op.get_mut(&op) {
                Some(reservation) => {
                    reservation.attempts += 1;
                    Settled::Kept
                }
                None => Settled::Unknown,
            },
            WriteResult::Stored => match self.remove(op) {
                Some(reservation) => {
                    self.finalized += 1;
                    Settled::Final(reservation)
                }
                None => Settled::Unknown,
            },
            WriteResult::Abandoned => self.remove(op).map_or(Settled::Unknown, Settled::Released),
        }
    }

    /// Releases a reservation (a fault); what it was.
    pub fn remove(&mut self, op: RealmOpId) -> Option<Reservation> {
        let reservation = self.by_op.remove(&op)?;
        self.by_key.remove(&reservation.op.key());
        Some(reservation)
    }

    /// The number the next reservation takes is above this one (a fault releases every reservation made since).
    #[must_use]
    pub const fn mark(&self) -> u64 {
        self.next
    }

    /// Releases every reservation made after `mark` ([`Reservations::mark`]); their numbers.
    pub fn release_since(&mut self, mark: u64) -> Vec<RealmOpId> {
        let made: Vec<RealmOpId> = self.by_op.range(RealmOpId(mark + 1)..).map(|(&id, _)| id).collect();
        for &id in &made {
            self.remove(id);
        }
        made
    }

    /// A reservation.
    #[must_use]
    pub fn get(&self, op: RealmOpId) -> Option<&Reservation> {
        self.by_op.get(&op)
    }

    /// Every reservation held, by number.
    pub fn iter(&self) -> impl Iterator<Item = (RealmOpId, &Reservation)> {
        self.by_op.iter().map(|(&id, reservation)| (id, reservation))
    }

    /// Every reservation, by number, to change what its operation carries (never its key).
    pub(crate) fn ops_mut(&mut self) -> impl Iterator<Item = &mut RealmOp> {
        self.by_op.values_mut().map(|reservation| &mut reservation.op)
    }

    /// How many are held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_op.len()
    }

    /// Whether none is held.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_op.is_empty()
    }

    /// How many became final since the realm started.
    #[must_use]
    pub const fn finalized(&self) -> u64 {
        self.finalized
    }

    /// Puts back a reservation as a recording holds it, and the numbering after it.
    pub fn restore(&mut self, id: RealmOpId, reservation: Reservation, next: u64) {
        self.by_key.insert(reservation.op.key(), id);
        self.by_op.insert(id, reservation);
        self.next = self.next.max(next).max(id.0);
    }

    /// Moves the numbering on: the next reservation takes a number above `last` (a recording's restore).
    pub fn set_last(&mut self, last: u64) {
        self.next = self.next.max(last);
    }

    /// The last number given.
    #[must_use]
    pub const fn last(&self) -> u64 {
        self.next
    }
}

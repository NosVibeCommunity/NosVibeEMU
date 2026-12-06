//! The builder and the sources of this phase, one file each (plan §8.2): [`base`] (class and level), [`item`] (a worn
//! instance: its definition's numbers and effects, rarity, upgrade), [`shell`], [`rune`], [`cellon`] (its lines),
//! [`fairy`] (element and rate), [`tattoo`], (task 5.6) [`passive`]: the learned passive skills, and (task 5.7)
//! [`buff`]: the running buffs, (task 6.3) [`specialist`]: a transformed player's card. Companions add their own
//! base source: each a new file here and a new [`Source`](super::Source) variant.

mod base;
mod buff;
mod cellon;
mod fairy;
mod item;
mod passive;
mod rune;
mod shell;
pub mod specialist;
mod tattoo;

use super::input::{Gear, Holder, StatsContent};
use super::sheet::StatSheet;

/// How many tattoos a character has (`world::items::TATTOO_SLOTS`).
pub const TATTOOS: usize = 2;

impl StatSheet {
    /// Rebuilds the sheet from its sources, in a fixed order: the base, the worn slots by slot code, the tattoos, the
    /// learned passive skills, the running buffs, each in the gear's order, then the transformed player's card (it
    /// reads the totals of the others' `sp_points.*`) (`docs/spec/stats/sheet.md` §3). Clears and refills the sheet's own buffers: once they have grown to the
    /// character's gear, a rebuild allocates nothing.
    ///
    /// Call it when a source changes (entering the world, equipping or taking off, a command changing a worn item or a
    /// tattoo, a level change, a reconciler's call), never per hit or per packet.
    pub fn rebuild(&mut self, holder: Holder, gear: &dyn Gear, content: &dyn StatsContent) {
        self.clear(holder);
        base::add(self, content);
        gear.visit_worn(&mut |slot, worn, lines| {
            item::add(self, slot, worn, lines, content);
        });
        for index in 0..TATTOOS {
            tattoo::add(self, index, gear, content);
        }
        passive::add(self, gear, content);
        buff::add(self, gear);
        if let Some(card) = gear.transformed() {
            specialist::add(self, card, content);
        }
        self.finish();
    }

    /// Rebuilds a monster's overlay (D88, `docs/spec/combat/buffs.md` §3): only the running buffs of `buffs`, for a
    /// holder of `level`. The pipeline adds it to the monster's shared sheet as its first layer. Keeps its buffers.
    pub fn rebuild_overlay(&mut self, level: u8, buffs: &dyn Gear) {
        self.clear(Holder {
            class: ids::Class::Adventurer,
            level,
        });
        buff::add(self, buffs);
        self.finish();
    }
}

//! The builder and the sources of this phase, one file each (plan §8.2): [`base`] (class and level), [`item`] (a worn
//! instance: its definition's numbers and effects, rarity, upgrade), [`shell`], [`rune`], [`cellon`] (its lines),
//! [`fairy`] (element and rate), [`tattoo`], and (task 5.6) [`passive`]: the learned passive skills. Phase 5 adds
//! buffs, Phase 7 specialists and companions: each a new file here and a new [`Source`](super::Source) variant.

mod base;
mod cellon;
mod fairy;
mod item;
mod passive;
mod rune;
mod shell;
mod tattoo;

use ids::EquipSlot;

use super::input::{Gear, Holder, StatsContent};
use super::sheet::StatSheet;

/// How many tattoos a character has (`world::items::TATTOO_SLOTS`).
pub const TATTOOS: usize = 2;

impl StatSheet {
    /// Rebuilds the sheet from its sources, in a fixed order: the base, the worn slots by slot code, the tattoos, the
    /// learned passive skills in the gear's order (`docs/spec/stats/sheet.md` §3). Clears and refills the sheet's own buffers: once they have grown to the
    /// character's gear, a rebuild allocates nothing.
    ///
    /// Call it when a source changes (entering the world, equipping or taking off, a command changing a worn item or a
    /// tattoo, a level change, a reconciler's call), never per hit or per packet.
    pub fn rebuild(&mut self, holder: Holder, gear: &dyn Gear, content: &dyn StatsContent) {
        self.clear(holder);
        base::add(self, content);
        for &slot in EquipSlot::ALL {
            if let Some(worn) = gear.worn(slot) {
                item::add(self, slot, worn, gear, content);
            }
        }
        for index in 0..TATTOOS {
            tattoo::add(self, index, gear, content);
        }
        passive::add(self, gear, content);
        self.finish();
    }
}

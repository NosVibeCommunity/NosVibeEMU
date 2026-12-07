//! The builder and the sources of this phase, one file each (plan §8.2): [`base`] (class and level), [`item`] (a worn
//! instance: its definition's numbers and effects, rarity, upgrade), [`shell`], [`rune`], [`cellon`] (its lines),
//! [`fairy`] (element and rate), [`tattoo`], (task 5.6) [`passive`]: the learned passive skills, and (task 5.7)
//! [`buff`]: the running buffs, (task 6.3) [`specialist`]: a transformed player's card, and (task 6.5) [`companion`]: a
//! companion's base and its transformed partner's card.

mod base;
mod buff;
mod cellon;
pub(super) mod companion;
mod fairy;
mod family;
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
        family::add(self, gear);
        if let Some(card) = gear.transformed() {
            specialist::add(self, card, content);
        }
        self.finish();
    }

    /// Rebuilds a companion's sheet (task 6.5, D119, `docs/spec/companions/stats.md`): its base from its monster at its
    /// level ([`companion`]), a partner's worn items by slot code (its gear's: [`crate::stats::Gear`] over its places;
    /// a pet's has none), a transformed partner's card, its running buffs. Its one attack is its monster's kind
    /// ([`companion::companion_kinds`]). Keeps its buffers, as [`StatSheet::rebuild`].
    ///
    /// Call it when a source changes (a mate placed on a map, its level, its equipment, its card's transformation, its
    /// buffs, a reconciler), never per hit.
    pub fn rebuild_companion(
        &mut self,
        companion: &companion::CompanionHolder<'_>,
        gear: &dyn Gear,
        content: &dyn StatsContent,
    ) {
        self.clear(Holder {
            class: ids::Class::Adventurer,
            level: companion.level,
        });
        self.kinds = companion::companion_kinds(companion.def.attack.kind);
        companion::add(self, companion, gear, content);
        if companion.partner {
            gear.visit_worn(&mut |slot, worn, lines| {
                item::add(self, slot, worn, lines, content);
            });
        }
        buff::add(self, gear);
        family::add_percent(self, companion.family);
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

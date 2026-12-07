//! What the stat sheet reads of an inventory: [`rules::stats::Gear`] for [`Inventory`]
//! (`docs/spec/stats/sheet.md` §1). Lookups only: nothing allocates.

use ids::{CellonOptionId, EquipSlot, RuneId, ShellOptionId, SkillVnum};
use rules::stats::{Bonus, Gear, WornItem, WornLines};

use crate::items::instance::{ItemInstance, Lines};
use crate::items::inventory::Inventory;

fn worn_of(item: &ItemInstance) -> WornItem {
    let bonus = item.bonus;
    WornItem {
        instance: item.id,
        // A converted partner item's numbers are its original's (council P7B U10).
        vnum: item.stats_vnum(),
        upgrade: item.upgrade,
        bonus: Bonus {
            min_damage: bonus.min_damage,
            max_damage: bonus.max_damage,
            hit_rate: bonus.hit_rate,
            melee_defence: bonus.melee_defence,
            ranged_defence: bonus.ranged_defence,
            magic_defence: bonus.magic_defence,
            dodge: bonus.dodge,
        },
        fairy_rate: item.lines.as_deref().and_then(|lines| lines.fairy_rate),
        resistances: item.lines.as_deref().map_or([0; 4], |lines| lines.resistances),
    }
}

struct DirectLines<'a>(Option<&'a Lines>);

impl WornLines for DirectLines<'_> {
    fn has_lines(&self) -> bool {
        self.0.is_some()
    }

    fn shell_line(&self, index: usize) -> Option<(ShellOptionId, i32, u8)> {
        let line = self.0?.shell.as_ref()?.lines.get(index)?;
        Some((line.option, line.value, line.weight))
    }

    fn rune_line(&self, index: usize) -> Option<(RuneId, u8)> {
        let line = self.0?.runes.as_ref()?.lines.get(index)?;
        Some((line.rune, line.tier))
    }

    fn cellon_line(&self, index: usize) -> Option<(CellonOptionId, i32)> {
        let line = self.0?.cellons.get(index)?;
        Some((line.option, line.value))
    }
}

impl Inventory {
    fn lines_of(&self, slot: EquipSlot) -> Option<&Lines> {
        self.worn_in(slot)?.lines.as_deref()
    }
}

impl Gear for Inventory {
    fn worn(&self, slot: EquipSlot) -> Option<WornItem> {
        Some(worn_of(self.worn_in(slot)?))
    }

    fn visit_worn(&self, visit: &mut dyn FnMut(EquipSlot, WornItem, &dyn WornLines)) {
        for (slot, item) in Inventory::worn(self) {
            let lines = DirectLines(item.lines.as_deref());
            visit(slot, worn_of(item), &lines);
        }
    }

    fn shell_line(&self, slot: EquipSlot, index: usize) -> Option<(ShellOptionId, i32, u8)> {
        let line = self.lines_of(slot)?.shell.as_ref()?.lines.get(index)?;
        Some((line.option, line.value, line.weight))
    }

    fn rune_line(&self, slot: EquipSlot, index: usize) -> Option<(RuneId, u8)> {
        let line = self.lines_of(slot)?.runes.as_ref()?.lines.get(index)?;
        Some((line.rune, line.tier))
    }

    fn cellon_line(&self, slot: EquipSlot, index: usize) -> Option<(CellonOptionId, i32)> {
        let line = self.lines_of(slot)?.cellons.get(index)?;
        Some((line.option, line.value))
    }

    fn tattoo(&self, index: usize) -> Option<(SkillVnum, u8)> {
        let tattoo = self.tattoos().get(index).copied().flatten()?;
        Some((tattoo.skill, tattoo.level))
    }
}

/// What a companion's sheet reads (task 6.5): a partner's worn items (its places in its owner's inventory, each part
/// under the slot the client names it by: `ids::PartnerPart::slot`) and its running buffs. A pet wears nothing.
pub struct MateGear<'a> {
    /// The owner's inventory and the partner's slot, for a partner.
    pub partner: Option<(&'a Inventory, u8)>,
    /// Its running buffs.
    pub buffs: Option<&'a crate::Effects>,
}

impl MateGear<'_> {
    fn item(&self, slot: EquipSlot) -> Option<&ItemInstance> {
        let (items, mate) = self.partner?;
        let part = ids::PartnerPart::of_slot(slot).filter(|part| part.slot() == slot)?;
        items.get(crate::items::ItemPlace::Partner { mate, part })
    }

    fn lines(&self, slot: EquipSlot) -> Option<&Lines> {
        self.item(slot)?.lines.as_deref()
    }
}

impl Gear for MateGear<'_> {
    fn worn(&self, slot: EquipSlot) -> Option<WornItem> {
        self.item(slot).map(worn_of)
    }

    fn visit_worn(&self, visit: &mut dyn FnMut(EquipSlot, WornItem, &dyn WornLines)) {
        let Some((items, mate)) = self.partner else {
            return;
        };
        for (part, item) in items.partner(mate) {
            let lines = DirectLines(item.lines.as_deref());
            visit(part.slot(), worn_of(item), &lines);
        }
    }

    fn shell_line(&self, slot: EquipSlot, index: usize) -> Option<(ShellOptionId, i32, u8)> {
        let line = self.lines(slot)?.shell.as_ref()?.lines.get(index)?;
        Some((line.option, line.value, line.weight))
    }

    fn rune_line(&self, slot: EquipSlot, index: usize) -> Option<(RuneId, u8)> {
        let line = self.lines(slot)?.runes.as_ref()?.lines.get(index)?;
        Some((line.rune, line.tier))
    }

    fn cellon_line(&self, slot: EquipSlot, index: usize) -> Option<(CellonOptionId, i32)> {
        let line = self.lines(slot)?.cellons.get(index)?;
        Some((line.option, line.value))
    }

    fn tattoo(&self, _: usize) -> Option<(SkillVnum, u8)> {
        None
    }

    fn buff(&self, index: usize) -> Option<rules::stats::BuffSlot> {
        self.buffs.and_then(|buffs| Gear::buff(buffs, index))
    }
}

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
        vnum: item.vnum,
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
    }
}

struct DirectLines<'a>(Option<&'a Lines>);

impl WornLines for DirectLines<'_> {
    fn has_lines(&self) -> bool {
        self.0.is_some()
    }

    fn shell_line(&self, index: usize) -> Option<(ShellOptionId, i32)> {
        let line = self.0?.shell.as_ref()?.lines.get(index)?;
        Some((line.option, line.value))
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

    fn shell_line(&self, slot: EquipSlot, index: usize) -> Option<(ShellOptionId, i32)> {
        let line = self.lines_of(slot)?.shell.as_ref()?.lines.get(index)?;
        Some((line.option, line.value))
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

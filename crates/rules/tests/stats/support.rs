//! The synthetic content, content with extra files on top of it, and gear written in code.

use content::{ChangeSet, Content};
use ids::{CellonOptionId, Class, EquipSlot, ItemInstanceId, ItemVnum, RuneId, ShellOptionId, SkillVnum};
use rules::stats::{Bonus, Gear, Holder, StatSheet, Transformed, WornItem};
use std::path::Path;
use std::sync::OnceLock;

/// The synthetic content set (`synthetic-content/`).
pub fn synthetic() -> &'static Content {
    static CONTENT: OnceLock<Content> = OnceLock::new();
    CONTENT.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content");
        content::load(&root).unwrap_or_else(|e| panic!("the synthetic content: {e}"))
    })
}

/// The synthetic content with `files` written over it (`items/02.toml` holds items 2000–2999).
pub fn with(files: &[(&str, &str)]) -> Content {
    let mut changes = ChangeSet::new();
    for &(path, text) in files {
        changes.write(path, text.as_bytes().to_vec());
    }
    content::prepare(synthetic(), changes)
        .unwrap_or_else(|e| panic!("the test content: {e}"))
        .into_content()
}

/// Items 2000 and up, one `[[item]]` per worn test item, each a ring (jewellery) unless `slot` says otherwise.
pub fn items(entries: &[(u32, &str, &str)]) -> String {
    let mut out = String::new();
    for &(id, slot, effects) in entries {
        let kind = match slot {
            "main_weapon" | "secondary_weapon" => "weapon",
            "armor" => "armor",
            "hat" | "gloves" | "boots" | "mask" | "costume_suit" | "costume_hat" | "weapon_skin" | "wings" => "fashion",
            _ => "jewelry",
        };
        out.push_str(&format!(
            "[[item]]\nid = {id}\nname = 6\npocket = \"equipment\"\nkind = \"{kind}\"\nslot = \"{slot}\"\neffects = [{effects}]\n\n"
        ));
    }
    out
}

/// One worn item and its lines.
#[derive(Clone, Debug)]
pub struct Worn {
    pub slot: EquipSlot,
    pub item: WornItem,
    pub shells: Vec<(ShellOptionId, i32, u8)>,
    pub runes: Vec<(RuneId, u8)>,
    pub cellons: Vec<(CellonOptionId, i32)>,
}

impl Worn {
    pub fn new(slot: EquipSlot, vnum: u32) -> Self {
        Self {
            slot,
            item: WornItem {
                instance: ItemInstanceId::new(u64::from(vnum) * 10 + u64::from(slot.code())),
                vnum: ItemVnum::new(vnum),
                upgrade: 0,
                bonus: Bonus::default(),
                fairy_rate: None,
                resistances: [0; 4],
            },
            shells: Vec::new(),
            runes: Vec::new(),
            cellons: Vec::new(),
        }
    }

    pub fn upgrade(mut self, upgrade: u8) -> Self {
        self.item.upgrade = upgrade;
        self
    }

    pub fn bonus(mut self, bonus: Bonus) -> Self {
        self.item.bonus = bonus;
        self
    }

    pub fn fairy_rate(mut self, rate: u16) -> Self {
        self.item.fairy_rate = Some(rate);
        self
    }

    pub fn shell(mut self, option: u8, value: i32) -> Self {
        self.shells.push((ShellOptionId::new(option), value, 0));
        self
    }

    /// A shell line raised by the shell upgrade to `weight`.
    pub fn weighted_shell(mut self, option: u8, value: i32, weight: u8) -> Self {
        self.shells.push((ShellOptionId::new(option), value, weight));
        self
    }

    pub fn rune(mut self, rune: u16, tier: u8) -> Self {
        self.runes.push((RuneId::new(rune), tier));
        self
    }

    pub fn cellon(mut self, option: u8, value: i32) -> Self {
        self.cellons.push((CellonOptionId::new(option), value));
        self
    }
}

/// Gear written in code.
#[derive(Clone, Debug, Default)]
pub struct TestGear {
    pub worn: Vec<Worn>,
    pub tattoos: [Option<(SkillVnum, u8)>; 2],
    /// The worn card, transformed with (D110).
    pub transformed: Option<Transformed>,
    /// The family's attack and defence percent (task 8.5).
    pub family: u8,
}

impl TestGear {
    pub fn wearing(worn: impl IntoIterator<Item = Worn>) -> Self {
        Self {
            worn: worn.into_iter().collect(),
            tattoos: [None, None],
            transformed: None,
            family: 0,
        }
    }

    /// Transformed with the worn card of the specialist slot, at card `level` with `points` spent.
    pub fn transformed(mut self, level: u8, points: [u16; 4]) -> Self {
        let card = self.find(EquipSlot::Specialist).expect("a card worn").item;
        self.transformed = Some(Transformed {
            instance: card.instance,
            vnum: card.vnum,
            upgrade: card.upgrade,
            level,
            points,
            perfection: [0; 8],
        });
        self
    }

    /// The transformation's card with perfection `values` (D139).
    pub fn perfected(mut self, values: [u8; 8]) -> Self {
        self.transformed.as_mut().expect("transformed").perfection = values;
        self
    }

    pub fn tattoo(mut self, index: usize, skill: u16, level: u8) -> Self {
        self.tattoos[index] = Some((SkillVnum::new(skill), level));
        self
    }

    fn find(&self, slot: EquipSlot) -> Option<&Worn> {
        self.worn.iter().find(|worn| worn.slot == slot)
    }
}

impl Gear for TestGear {
    fn worn(&self, slot: EquipSlot) -> Option<WornItem> {
        self.find(slot).map(|worn| worn.item)
    }

    fn shell_line(&self, slot: EquipSlot, index: usize) -> Option<(ShellOptionId, i32, u8)> {
        self.find(slot)?.shells.get(index).copied()
    }

    fn rune_line(&self, slot: EquipSlot, index: usize) -> Option<(RuneId, u8)> {
        self.find(slot)?.runes.get(index).copied()
    }

    fn cellon_line(&self, slot: EquipSlot, index: usize) -> Option<(CellonOptionId, i32)> {
        self.find(slot)?.cellons.get(index).copied()
    }

    fn tattoo(&self, index: usize) -> Option<(SkillVnum, u8)> {
        self.tattoos.get(index).copied().flatten()
    }

    fn transformed(&self) -> Option<Transformed> {
        self.transformed
    }

    fn family(&self) -> u8 {
        self.family
    }
}

/// A sheet of `class` at `level` wearing `gear`, on `content`.
pub fn sheet_on(content: &Content, class: Class, level: u8, gear: &TestGear) -> StatSheet {
    let mut sheet = StatSheet::new();
    sheet.rebuild(Holder { class, level }, gear, content);
    sheet
}

/// A sheet on the synthetic content.
pub fn sheet(class: Class, level: u8, gear: &TestGear) -> StatSheet {
    sheet_on(synthetic(), class, level, gear)
}

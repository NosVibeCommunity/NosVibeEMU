//! What the sheet reads: the [`Holder`], its [`Gear`] (implemented by `world::items::Inventory`, so `rules` does not
//! depend on `world`) and the content ([`StatsContent`], implemented by a reader's [`View`] and by [`Content`]).

use content::parts::{
    BaseSpeed, BaseStats, Cellons, ItemStats as ItemStatsPart, Runes, Shells, Skills, SpecialistRules, Tattoos,
};
use content::{
    CellonOptionDef, ClassStats, Content, ItemStats, ReadsNow, RuneDef, ShellOptionDef, SkillKind, Slot, Specialists,
    View,
};
use effects::Effect;
use ids::{CardId, CellonOptionId, Class, EquipSlot, ItemInstanceId, ItemVnum, RuneId, ShellOptionId, SkillVnum};

/// Whose sheet it is: what the base and the level-scaled values read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Holder {
    /// The class.
    pub class: Class,
    /// The level: the base's, and the one level-scaled values of items, runes and tattoos resolve with (the holder's
    /// own, catalogue §0).
    pub level: u8,
}

/// What an item's rarity added when it was made (`world::items::RarityBonus`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Bonus {
    /// Least damage added.
    pub min_damage: i32,
    /// Most damage added.
    pub max_damage: i32,
    /// Hit rate added.
    pub hit_rate: i32,
    /// Melee defence added.
    pub melee_defence: i32,
    /// Ranged defence added.
    pub ranged_defence: i32,
    /// Magic defence added.
    pub magic_defence: i32,
    /// Dodge added.
    pub dodge: i32,
}

/// A worn item as the sheet reads it; its lines come through [`Gear`]'s line accessors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WornItem {
    /// The instance.
    pub instance: ItemInstanceId,
    /// Its definition.
    pub vnum: ItemVnum,
    /// Its upgrade.
    pub upgrade: u8,
    /// Its rarity bonus.
    pub bonus: Bonus,
    /// A fairy's element rate beyond its definition's.
    pub fairy_rate: Option<u16>,
    /// The resistances a sum fused into it: fire, water, light, shadow (D146).
    pub resistances: [i16; 4],
}

/// One effect of a running buff, as the sheet reads it (`docs/spec/combat/buffs.md` §3): the card, the level its values
/// resolve with (its caster's, not the holder's: catalogue §0, plan §8.4), the slot it came from and the effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BuffSlot {
    /// The card.
    pub card: CardId,
    /// The level its values resolve with.
    pub level: u8,
    /// Its slot in the card (the effects, then the side effects), from 0.
    pub slot: u8,
    /// The effect.
    pub effect: Effect,
}

/// The worn specialist card of a transformed player, as the sheet reads it (`docs/spec/stats/sheet.md` §3.7, D110):
/// the card, its upgrade, its level and the points spent on each kind (attack, defence, element, HP and MP).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Transformed {
    /// The card's instance.
    pub instance: ItemInstanceId,
    /// Its definition.
    pub vnum: ItemVnum,
    /// Its upgrade (+0 to +20).
    pub upgrade: u8,
    /// Its level (1 to 99).
    pub level: u8,
    /// The points spent, by kind in the client's order (`content::PointKind::ALL`).
    pub points: [u16; 4],
    /// Its perfection values (attack, defence, element, HP/MP, fire, water, light, shadow; D139).
    pub perfection: [u8; 8],
}

/// Lines (shell, rune, cellon) of one worn item, read directly without per-line slot lookups.
pub trait WornLines {
    /// Whether this item has any shell, rune, or cellon lines at all.
    fn has_lines(&self) -> bool {
        true
    }
    /// Shell line `index`: its option, value and shell upgrade weight.
    fn shell_line(&self, index: usize) -> Option<(ShellOptionId, i32, u8)>;
    /// Carved rune line `index`: the rune and its tier.
    fn rune_line(&self, index: usize) -> Option<(RuneId, u8)>;
    /// Cellon line `index`: its option and value.
    fn cellon_line(&self, index: usize) -> Option<(CellonOptionId, i32)>;
}

/// Default [`WornLines`] adapter forwarding to [`Gear`]'s per-slot methods.
struct SlotLines<'a, G: Gear + ?Sized> {
    gear: &'a G,
    slot: EquipSlot,
}

impl<G: Gear + ?Sized> WornLines for SlotLines<'_, G> {
    fn shell_line(&self, index: usize) -> Option<(ShellOptionId, i32, u8)> {
        self.gear.shell_line(self.slot, index)
    }

    fn rune_line(&self, index: usize) -> Option<(RuneId, u8)> {
        self.gear.rune_line(self.slot, index)
    }

    fn cellon_line(&self, index: usize) -> Option<(CellonOptionId, i32)> {
        self.gear.cellon_line(self.slot, index)
    }
}

/// A character's worn items and tattoos, as the sheet reads them. Every accessor is a lookup; none allocates.
pub trait Gear {
    /// The item worn in a slot.
    fn worn(&self, slot: EquipSlot) -> Option<WornItem>;
    /// Shell line `index` of the item worn in `slot`: its option, value and shell upgrade weight.
    fn shell_line(&self, slot: EquipSlot, index: usize) -> Option<(ShellOptionId, i32, u8)>;
    /// Carved rune line `index` of the item worn in `slot`: the rune and its tier.
    fn rune_line(&self, slot: EquipSlot, index: usize) -> Option<(RuneId, u8)>;
    /// Cellon line `index` of the item worn in `slot`: its option and value.
    fn cellon_line(&self, slot: EquipSlot, index: usize) -> Option<(CellonOptionId, i32)>;
    /// Visits every worn item in [`EquipSlot::ALL`] order together with its lines.
    fn visit_worn(&self, visit: &mut dyn FnMut(EquipSlot, WornItem, &dyn WornLines)) {
        for &slot in EquipSlot::ALL {
            if let Some(worn) = self.worn(slot) {
                visit(slot, worn, &SlotLines { gear: self, slot });
            }
        }
    }
    /// Tattoo `index` (0 or 1): its skill and level.
    fn tattoo(&self, index: usize) -> Option<(SkillVnum, u8)>;
    /// Learned skill `index` (from 0, in a fixed order); the passive ones enter the sheet. None by default: gear
    /// alone knows no skills.
    fn skill(&self, index: usize) -> Option<SkillVnum> {
        let _ = index;
        None
    }
    /// Active effect `index` (from 0, in a fixed order) of the running buffs. None by default: gear alone runs no
    /// buff.
    fn buff(&self, index: usize) -> Option<BuffSlot> {
        let _ = index;
        None
    }
    /// The worn specialist card while its holder is transformed with it (D110); `None` untransformed: a worn card
    /// adds nothing then (D76). None by default: gear alone is never transformed.
    fn transformed(&self) -> Option<Transformed> {
        None
    }
    /// The holder's family attack and defence percent (task 8.5); 0 outside a family or without the upgrade. None by
    /// default: gear alone has no family.
    fn family(&self) -> u8 {
        0
    }
}

/// The content the sheet reads (`docs/spec/content/reload.md`, the stats reader's parts: `ItemStats`, `Shells`,
/// `Runes`, `Cellons`, `Skills`, `Tattoos`, `BaseStats`, `BaseSpeed`).
pub trait StatsContent {
    /// An item's stats part.
    fn item(&self, vnum: ItemVnum) -> Option<&ItemStats>;
    /// A shell option.
    fn shell_option(&self, id: ShellOptionId) -> Option<&ShellOptionDef>;
    /// A carved rune.
    fn rune(&self, id: RuneId) -> Option<&RuneDef>;
    /// A cellon option.
    fn cellon_option(&self, id: CellonOptionId) -> Option<&CellonOptionDef>;
    /// A tattoo skill's effect slots decoded as a tattoo (`View::tattoo_effects`), when a tattoo design names it.
    fn tattoo_effects(&self, skill: SkillVnum) -> Option<&[Slot]>;
    /// A class's base-stat constants.
    fn class_stats(&self, class: Class) -> Option<&ClassStats>;
    /// A class's base speed.
    fn base_speed(&self, class: Class) -> u8;
    /// A passive skill's effect slots (as a skill decodes them); `None` for a skill that is not passive, or that the
    /// content lacks.
    fn passive_skill(&self, skill: SkillVnum) -> Option<&[Slot]>;
    /// The specialist rules and tables (`specialists.toml`): the free points, the cost and effect tables, the bonuses.
    fn specialists(&self) -> &Specialists;
}

impl<R> StatsContent for View<'_, R>
where
    R: ReadsNow<ItemStatsPart>
        + ReadsNow<Shells>
        + ReadsNow<Runes>
        + ReadsNow<Cellons>
        + ReadsNow<Skills>
        + ReadsNow<Tattoos>
        + ReadsNow<BaseStats>
        + ReadsNow<BaseSpeed>
        + ReadsNow<SpecialistRules>,
{
    fn item(&self, vnum: ItemVnum) -> Option<&ItemStats> {
        View::item(self, vnum)
    }

    fn shell_option(&self, id: ShellOptionId) -> Option<&ShellOptionDef> {
        View::shell_option(self, id)
    }

    fn rune(&self, id: RuneId) -> Option<&RuneDef> {
        View::rune(self, id)
    }

    fn cellon_option(&self, id: CellonOptionId) -> Option<&CellonOptionDef> {
        View::cellon_option(self, id)
    }

    fn tattoo_effects(&self, skill: SkillVnum) -> Option<&[Slot]> {
        View::tattoo_effects(self, skill)
    }

    fn class_stats(&self, class: Class) -> Option<&ClassStats> {
        View::class_stats(self, class)
    }

    fn base_speed(&self, class: Class) -> u8 {
        View::base_speed(self, class)
    }

    fn passive_skill(&self, skill: SkillVnum) -> Option<&[Slot]> {
        View::skill(self, skill)
            .filter(|def| def.kind == SkillKind::Passive)
            .map(|def| &*def.effects)
    }

    fn specialists(&self) -> &Specialists {
        View::specialists(self)
    }
}

content::declare_reads!(
    /// Every part the sheet reads, for [`Content`]'s implementation.
    struct Whole {
        ItemStats: ReadAtUse,
        Shells: ReadAtUse,
        Runes: ReadAtUse,
        Cellons: ReadAtUse,
        Skills: ReadAtUse,
        Tattoos: ReadAtUse,
        BaseStats: ReadAtUse,
        BaseSpeed: ReadAtUse,
        SpecialistRules: ReadAtUse,
    }
);

/// The whole version, for tests, tools and dry runs: a view that reads every part the sheet reads.
impl StatsContent for Content {
    fn item(&self, vnum: ItemVnum) -> Option<&ItemStats> {
        View::<Whole>::new(self).item(vnum)
    }

    fn shell_option(&self, id: ShellOptionId) -> Option<&ShellOptionDef> {
        View::<Whole>::new(self).shell_option(id)
    }

    fn rune(&self, id: RuneId) -> Option<&RuneDef> {
        View::<Whole>::new(self).rune(id)
    }

    fn cellon_option(&self, id: CellonOptionId) -> Option<&CellonOptionDef> {
        View::<Whole>::new(self).cellon_option(id)
    }

    fn tattoo_effects(&self, skill: SkillVnum) -> Option<&[Slot]> {
        View::<Whole>::new(self).tattoo_effects(skill)
    }

    fn class_stats(&self, class: Class) -> Option<&ClassStats> {
        View::<Whole>::new(self).class_stats(class)
    }

    fn base_speed(&self, class: Class) -> u8 {
        View::<Whole>::new(self).base_speed(class)
    }

    fn passive_skill(&self, skill: SkillVnum) -> Option<&[Slot]> {
        self.skill(skill)
            .filter(|def| def.kind == SkillKind::Passive)
            .map(|def| &*def.effects)
    }

    fn specialists(&self) -> &Specialists {
        Content::specialists(self)
    }
}

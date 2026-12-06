//! [`MateContent`]: what a companion's stat sheet reads of the content (task 6.5, D119).

use content::parts::{ItemStats as ItemStatsPart, Runes, Shells};
use content::{
    CellonOptionDef, ClassStats, Declared, ItemStats, ReadsNow, RuneDef, ShellOptionDef, Slot, Specialists, View,
};
use ids::{CellonOptionId, Class, ItemVnum, RuneId, ShellOptionId, SkillVnum};
use rules::stats::StatsContent;
use std::sync::LazyLock;

/// No specialist tables: a companion's sheet has no specialist source (a partner's card is its own, D123).
static NO_SPECIALISTS: LazyLock<Specialists> = LazyLock::new(Specialists::default);

/// The parts a companion's sheet reads, as [`StatsContent`]: a partner's worn items and their lines through the
/// system's view. A companion has no class, tattoo, learned passive skill or specialist points: those answer nothing
/// and read no part, so a system that keeps mates' sheets declares only what they read.
pub struct MateContent<'v, R>(pub View<'v, R>);

impl<R> StatsContent for MateContent<'_, R>
where
    R: Declared + ReadsNow<ItemStatsPart> + ReadsNow<Shells> + ReadsNow<Runes>,
{
    fn item(&self, vnum: ItemVnum) -> Option<&ItemStats> {
        self.0.item(vnum)
    }

    fn shell_option(&self, id: ShellOptionId) -> Option<&ShellOptionDef> {
        self.0.shell_option(id)
    }

    fn rune(&self, id: RuneId) -> Option<&RuneDef> {
        self.0.rune(id)
    }

    /// Cellons sit on jewellery, which a partner never wears.
    fn cellon_option(&self, _: CellonOptionId) -> Option<&CellonOptionDef> {
        None
    }

    fn tattoo_effects(&self, _: SkillVnum) -> Option<&[Slot]> {
        None
    }

    fn class_stats(&self, _: Class) -> Option<&ClassStats> {
        None
    }

    fn base_speed(&self, _: Class) -> u8 {
        0
    }

    fn passive_skill(&self, _: SkillVnum) -> Option<&[Slot]> {
        None
    }

    fn specialists(&self) -> &Specialists {
        &NO_SPECIALISTS
    }
}

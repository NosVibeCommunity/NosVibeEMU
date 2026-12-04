//! The class and level base: [`crate::stats::base`] of the class's constants, and the class's base speed.

use effects::StatId;

use crate::stats::base::base;
use crate::stats::input::StatsContent;
use crate::stats::sheet::{ProfileField, Source, StatSheet, Target};

/// Adds the base. Without the class's constants (content without `classes.toml`) only the speed is added.
pub(super) fn add(sheet: &mut StatSheet, content: &dyn StatsContent) {
    let holder = sheet.holder;
    let source = Source::Base {
        class: holder.class,
        level: holder.level,
    };
    if let Some(constants) = content.class_stats(holder.class) {
        let stats = base(holder.level, constants);
        let [melee, ranged, magic] = stats.attack;
        let [hit_melee, hit_ranged] = stats.hit;
        let [defence_melee, defence_ranged, defence_magic] = stats.defence;
        let [dodge_melee, dodge_ranged] = stats.dodge;
        for (stat, value) in [
            (StatId::AttackFlatMelee, melee),
            (StatId::AttackFlatRanged, ranged),
            (StatId::AttackFlatMagic, magic),
            (StatId::HitFlatMelee, hit_melee),
            (StatId::HitFlatRanged, hit_ranged),
            (StatId::DefenceFlatMelee, defence_melee),
            (StatId::DefenceFlatRanged, defence_ranged),
            (StatId::DefenceFlatMagic, defence_magic),
            (StatId::DodgeFlatMelee, dodge_melee),
            (StatId::DodgeFlatRanged, dodge_ranged),
        ] {
            sheet.number(source, Target::Stat(stat), value);
        }
        sheet.number(source, Target::Profile(ProfileField::HpBase), stats.hp);
        sheet.number(source, Target::Profile(ProfileField::MpBase), stats.mp);
    }
    let speed = i32::from(content.base_speed(holder.class));
    sheet.number(source, Target::Profile(ProfileField::SpeedBase), speed);
}

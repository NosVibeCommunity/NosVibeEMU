//! A companion's base (task 6.5, D119, `docs/spec/companions/stats.md`): its monster's numbers at the companion's
//! level, one branch for pets and one for partners, and a transformed partner's card.
//!
//! Source: the reference server's battle entity algorithm as its mates call it (basic HP and MP with the monster's
//! growth factors kept, attack, hit rate, dodge and defence "not wild": the companion's level, the weapon and armour
//! levels taken relative to it, the partner branches) and its mate statistics (critical values: a pet's from its
//! monster, a partner's 0). The per-race constants are content (`companions.toml` `[[stats]]`); the constants the
//! algorithm writes for every race (7.2, 3.2, 4.8, 0.08, 0.36, 0.04, 70) are here. Evaluated as the reference server
//! does, in binary floating point in its order of operations (as [`crate::stats::MonsterSheet`]); the one decimal
//! division (the growth of the HP and MP curves) is emulated exactly ([`curve_growth`]).

use content::{AddedDefence, AttackKind, Companions, Element, MonsterDef, RaceStats};
use effects::StatId;
use ids::{EquipSlot, MonsterVnum};

use crate::stats::base::{ClassKinds, HitKind};
use crate::stats::input::{Gear, StatsContent};
use crate::stats::sheet::{ItemPart, ProfileField as P, Source, StatSheet, Target, TextRef};

/// Whose sheet a companion's is: what its base reads ([`StatSheet::rebuild_companion`]).
#[derive(Clone, Copy, Debug)]
pub struct CompanionHolder<'a> {
    /// Its monster.
    pub vnum: MonsterVnum,
    /// Its monster's definition.
    pub def: &'a MonsterDef,
    /// The companion tables.
    pub rules: &'a Companions,
    /// A partner (else a pet).
    pub partner: bool,
    /// Its level.
    pub level: u8,
    /// A partner transformed with its card (the card is the gear's [`EquipSlot::Specialist`]).
    pub transformed: bool,
    /// Its owner's family attack and defence percent (task 8.5: "for family members and their NosMates").
    pub family: u8,
}

/// A companion's base numbers at its level.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CompanionBase {
    /// Most HP.
    pub hp: i32,
    /// Most MP.
    pub mp: i32,
    /// Least and most damage.
    pub damage: [i32; 2],
    /// Hit rate of its attack.
    pub hit_rate: i32,
    /// Critical chance and damage.
    pub crit: [i32; 2],
    /// Defence against melee, ranged and magic attacks.
    pub defence: [i32; 3],
    /// Dodge (melee and ranged alike).
    pub dodge: i32,
}

/// A monster's growth factors (`PETINFO`, the importer's `hp_factor`, `ranged_dodge_factor`, `mp_factor`): how much a
/// companion of it grows per level in melee and HP, ranged and dodge, magic and MP.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Growth {
    /// Melee attack, melee defence, HP.
    pub melee_hp: i32,
    /// Ranged attack, hit rate, dodge, ranged defence.
    pub ranged_dodge: i32,
    /// Magic attack, magic defence, MP.
    pub magic_mp: i32,
}

impl Growth {
    /// The factors of a definition (0 when absent).
    #[must_use]
    pub fn of(def: &MonsterDef) -> Self {
        let value = |name: &str| {
            def.ai
                .iter()
                .find(|(key, _)| &**key == name)
                .map_or(0, |&(_, value)| i32::try_from(value).unwrap_or(0))
        };
        Self {
            melee_hp: value("hp_factor"),
            ranged_dodge: value("ranged_dodge_factor"),
            magic_mp: value("mp_factor"),
        }
    }

    /// The factor of an attack kind (the reference server's mate modifier: none for a monster without one).
    #[must_use]
    pub const fn of_kind(self, kind: Option<AttackKind>) -> i32 {
        match kind {
            Some(AttackKind::Melee) => self.melee_hp,
            Some(AttackKind::Ranged) => self.ranged_dodge,
            Some(AttackKind::Magic) => self.magic_mp,
            None => 0,
        }
    }
}

/// What the formulas read of a companion's monster (`monster.dat`, imported).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CompanionMonster {
    /// Its level.
    pub level: u8,
    /// Its attack kind.
    pub kind: Option<AttackKind>,
    /// Its weapon level.
    pub weapon_level: u8,
    /// Its weapon info (`WINFO`).
    pub weapon_info: i32,
    /// The damage it adds, least and most.
    pub damage: [i32; 2],
    /// The hit rate it adds.
    pub hit_rate: i32,
    /// Its critical chance and damage as written.
    pub crit: [i32; 2],
    /// Its armour level.
    pub armour_level: u8,
    /// The defences and dodge it adds.
    pub defence: AddedDefence,
    /// The HP it adds.
    pub hp: i32,
    /// The MP it adds.
    pub mp: i32,
    /// Its growth factors.
    pub growth: Growth,
}

impl CompanionMonster {
    /// The numbers of a definition.
    #[must_use]
    pub fn of(def: &MonsterDef) -> Self {
        let weapon_info = def
            .ai
            .iter()
            .find(|(key, _)| &**key == "weapon_info")
            .map_or(0, |&(_, value)| i32::try_from(value).unwrap_or(0));
        Self {
            level: def.level,
            kind: def.attack.kind,
            weapon_level: def.attack.level,
            weapon_info,
            damage: def.attack.damage,
            hit_rate: def.attack.hit_rate,
            crit: [i32::from(def.attack.crit.chance), i32::from(def.attack.crit.damage)],
            armour_level: def.defence.level,
            defence: def.defence.added,
            hp: def.hp,
            mp: def.mp,
            growth: Growth::of(def),
        }
    }
}

/// A companion's two attacks: its monster's one kind twice; magic aims with concentration. The codes are the kind's
/// (`sc_p`, `sc_n`: melee 0, ranged 1, magic 2). A monster without an attack kind attacks in melee.
#[must_use]
pub const fn companion_kinds(kind: Option<AttackKind>) -> ClassKinds {
    let (kind, hit, code) = match kind {
        Some(AttackKind::Ranged) => (AttackKind::Ranged, HitKind::Ranged, 1),
        Some(AttackKind::Magic) => (AttackKind::Magic, HitKind::Concentration, 2),
        Some(AttackKind::Melee) | None => (AttackKind::Melee, HitKind::Melee, 0),
    };
    ClassKinds {
        main: kind,
        main_hit: hit,
        main_code: code,
        secondary: kind,
        secondary_hit: hit,
        secondary_code: code,
    }
}

/// The floor of an `f64` as an `i32`, saturated.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the value is floored and clamped into i32 first"
)]
fn floor(value: f64) -> i32 {
    value.floor().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

/// `⌊(level − 1) / (decimal)(10.0 / k)⌋`, as the reference server computes the growth of the HP and MP curves.
///
/// It divides in binary (`10.0 / k`), converts the quotient to a decimal (15 significant digits, rounded), then
/// divides `level − 1` by that decimal and floors. For `k` whose `10 / k` has more than 15 digits the decimal is not
/// `10 / k`: with `k = 6` it is `1.66666666666667`, so `(level − 1) = 5` gives `2.99…`, floored to 2, not 3. This
/// evaluates the decimal exactly: `10 / k` rounded to 15 significant digits (half away from zero) as `m / 10^e`, then
/// `⌊(level − 1) × 10^e / m⌋`. The second division's own rounding (28 digits) cannot reach the next whole number: a
/// quotient that is not whole is at least `1 / m` (about 10⁻¹⁵) away from it.
#[must_use]
pub fn curve_growth(level: u8, k: i32) -> i32 {
    if k == 0 {
        return 0;
    }
    let steps = i128::from(level) - 1;
    let divisor = i128::from(k.unsigned_abs());
    // 10 / |k| = m / 10^e with m of 15 digits: the smallest scale 10^e with 10 × 10^e / |k| ≥ 10^14, then rounded.
    let mut scaled: i128 = 10;
    let mut scale: i128 = 1;
    while scaled / divisor < 100_000_000_000_000 {
        scaled *= 10;
        scale *= 10;
    }
    let m = (2 * scaled + divisor).div_euclid(2 * divisor);
    let dividend = steps * scale;
    let quotient = if k > 0 {
        dividend.div_euclid(m)
    } else {
        // A negative divisor: ⌊−a / m⌋ = −⌈a / m⌉.
        -(dividend + m - 1).div_euclid(m)
    };
    i32::try_from(quotient).unwrap_or(0)
}

/// A companion's most HP: the race's curve `x² / 2 + (15.5 + b) x + c` of `x = level + ` [`curve_growth`]`(level,
/// melee_hp + a)` (no level bands: those are the wild monsters'), or the race's fixed HP, then the definition's own
/// `hp`, floored.
///
/// Source: reference server, battle entity algorithm, basic HP with `isMonster` false (the mate's).
#[must_use]
pub fn hp(race: &RaceStats, level: u8, growth: Growth, added: i32) -> i32 {
    let curve = race.hp;
    let hp = curve.fixed.map_or_else(
        || {
            let x = f64::from(i32::from(level) + curve_growth(level, growth.melee_hp + i32::from(curve.a)));
            0.5 * (x * x) + (15.5 + f64::from(curve.b)) * x + f64::from(curve.c)
        },
        f64::from,
    );
    floor(hp + f64::from(added))
}

/// A companion's most MP: `⌊(5.25 + g) x + d⌋ + (k + 1) × 2 × (m + 1 + 2k)` of `x = level + ` [`curve_growth`]`(level,
/// magic_mp + a) + z` (`z` only when the growth is not 0), `k = ⌊(x − 6) / 4⌋`, `m` the reference server's remainder of
/// `x − 2` by 4; or the race's fixed MP; then the definition's own `mp`, floored.
///
/// Source: reference server, battle entity algorithm, basic MP with `isMonster` false.
#[must_use]
pub fn mp(race: &RaceStats, level: u8, growth: Growth, added: i32) -> i32 {
    let curve = race.mp;
    if let Some(fixed) = curve.fixed {
        return floor(f64::from(fixed) + f64::from(added));
    }
    let k_growth = growth.magic_mp + i32::from(curve.a);
    let x = if k_growth == 0 {
        i32::from(level)
    } else {
        i32::from(level) + curve_growth(level, k_growth) + i32::from(curve.z)
    };
    let d = decimal(curve.d);
    let k = f64::from((x - 6).div_euclid(4));
    let m = if x - 2 >= 0 { (x - 2) % 4 } else { ((x - 4) % 4).abs() };
    let mp =
        ((5.25 + f64::from(curve.g)) * f64::from(x) + d).floor() + (k + 1.0) * 2.0 * (f64::from(m) + 1.0 + k * 2.0);
    floor(mp + f64::from(added))
}

/// A content decimal as the reference server's `double` constant (the nearest binary number).
#[expect(
    clippy::cast_precision_loss,
    reason = "four decimal places of small numbers are exact enough"
)]
fn decimal(value: content::Decimal) -> f64 {
    value.ten_thousandths() as f64 / content::Decimal::ONE as f64
}

/// `⌊(level − 1) × (factor / 10.0)⌋` in binary, as the reference server's attack, hit rate, dodge and partner curves
/// grow.
fn growth_term(level: i32, factor: i32) -> f64 {
    (f64::from(level - 1) * (f64::from(factor) / 10.0)).floor()
}

/// The player-like curve of a partner: `level + 9 + ⌊(level − 1) × factor / 10⌋`.
fn partner_curve(level: i32, factor: i32) -> i32 {
    floor(f64::from(level + 9) + growth_term(level, factor))
}

/// A companion's attack, hit rate, critical values, defences and dodge at `level` (its HP and MP: [`hp`], [`mp`]).
///
/// - A pet: its weapon level is `level + monster level − weapon level`, its armour level `level + monster level −
///   armour level` (the reference server's; open question 2 of the spec); least damage `⌊L + (a − 7.2) + 3.2 w +
///   ⌊(L − 1)(f + b) / 10⌋ + added + c⌋`, most `⌊L + a + 4.8 w + … + added − c⌋` with `f` the factor of its attack
///   kind, `c = ⌊(L + 2) / (info − 1)⌋ + 1` for a weapon info above 1; hit rate melee `L + 4 w + a + ⌊(L − 1)(r + b) /
///   10⌋ + added`, ranged `2 L + 4 w + a + 2 ⌊…⌋ + added`, magic `70 + added` (`r` the ranged-dodge factor);
///   dodge `L + 4 v + a + ⌊(L − 1)(r + b) / 10⌋ + added`; defence `⌊2 v + base + ⌊(v + 5) × t⌋ + (L − 1) ×
///   (10 f + growth − 5 f) ÷ 100 + added⌋` with `t` 0.08, 0.36, 0.04 and `f` the kind's factor (melee: HP,
///   ranged: ranged-dodge, magic: MP); critical chance and damage its monster's plus 4 and 70.
/// - A partner: `g(f) = L + 9 + ⌊(L − 1) f / 10⌋`; damage `g` of its attack kind's factor (least and most alike, no
///   added damage); hit rate melee `g(r)`, ranged `2 g(r)`, magic 0; dodge `g(r)`; defence `⌊g(f) / 2⌋` with the kind's
///   factor; no critical hits.
///
/// Source: reference server, battle entity algorithm (attack, hit rate, dodge, defence, "not wild") and the mate's
/// statistics refresh (the factors each call passes; critical values).
#[must_use]
pub fn fighting(monster: &CompanionMonster, race: &RaceStats, partner: bool, level: u8) -> CompanionBase {
    let growth = monster.growth;
    let kind = monster.kind;
    let l = i32::from(level);
    let base_level = i32::from(monster.level);
    let attack_factor = growth.of_kind(kind);
    let defence_factors = [growth.melee_hp, growth.ranged_dodge, growth.magic_mp];
    if partner {
        let damage = partner_curve(l, attack_factor);
        let hit = match kind {
            Some(AttackKind::Melee) => partner_curve(l, growth.ranged_dodge),
            Some(AttackKind::Ranged) => partner_curve(l, growth.ranged_dodge).saturating_mul(2),
            Some(AttackKind::Magic) | None => 0,
        };
        // `(int)(0.5 × g)`: cut toward zero.
        let defence = defence_factors.map(|factor| floor(0.5 * f64::from(partner_curve(l, factor))));
        return CompanionBase {
            hp: 0,
            mp: 0,
            damage: [damage, damage],
            hit_rate: hit,
            crit: [0, 0],
            defence,
            dodge: partner_curve(l, growth.ranged_dodge),
        };
    }
    let weapon = l + base_level - i32::from(monster.weapon_level);
    let armour = l + base_level - i32::from(monster.armour_level);
    let [a, b] = match kind {
        Some(AttackKind::Melee) => race.attack.melee,
        Some(AttackKind::Ranged) => race.attack.ranged,
        Some(AttackKind::Magic) => race.attack.magic,
        None => [0, 0],
    }
    .map(i32::from);
    let info = monster.weapon_info;
    let c = if info > 1 { (l + 2).div_euclid(info - 1) + 1 } else { 0 };
    let grown = growth_term(l, attack_factor + b);
    let [least, most] = monster.damage;
    let (lf, wf) = (f64::from(l), f64::from(weapon));
    let damage = [
        floor(lf + (f64::from(a) - 7.2) + 3.2 * wf + grown + f64::from(least) + f64::from(c)),
        floor(lf + f64::from(a) + 4.8 * wf + grown + f64::from(most) - f64::from(c)),
    ];
    let hit_rate = {
        let added = monster.hit_rate;
        let row = |[a, b]: [i16; 2]| (i32::from(a), growth_term(l, growth.ranged_dodge + i32::from(b)));
        match kind {
            Some(AttackKind::Melee) => {
                let (a, grown) = row(race.hit_rate.melee);
                floor(f64::from(l + 4 * weapon + a) + grown + f64::from(added))
            }
            Some(AttackKind::Ranged) => {
                let (a, grown) = row(race.hit_rate.ranged);
                floor(f64::from(2 * l + 4 * weapon + a) + grown * 2.0 + f64::from(added))
            }
            Some(AttackKind::Magic) => 70_i32.saturating_add(added),
            None => 0,
        }
    };
    let dodge = {
        let [a, b] = race.dodge.map(i32::from);
        floor(
            f64::from(l + 4 * armour + a) + growth_term(l, growth.ranged_dodge + b) + f64::from(monster.defence.dodge),
        )
    };
    let added = monster.defence;
    let bases = [
        race.defence_base.melee,
        race.defence_base.ranged,
        race.defence_base.magic,
    ];
    let growths = [
        race.defence_growth.melee,
        race.defence_growth.ranged,
        race.defence_growth.magic,
    ];
    let adds = [added.melee, added.ranged, added.magic];
    let steps = [0.08, 0.36, 0.04];
    let mut defence = [0; 3];
    for (at, value) in defence.iter_mut().enumerate() {
        let (Some(&base), Some(&grows), Some(&add), Some(&step), Some(&factor)) = (
            bases.get(at),
            growths.get(at),
            adds.get(at),
            steps.get(at),
            defence_factors.get(at),
        ) else {
            continue;
        };
        let armour = f64::from(armour);
        let per_level = (f64::from(factor * 10) + (decimal(grows) - f64::from(5 * factor))) / 100.0;
        *value = floor(
            2.0 * armour
                + decimal(base)
                + ((armour + 5.0) * step).floor()
                + f64::from(l - 1) * per_level
                + f64::from(add),
        );
    }
    CompanionBase {
        hp: 0,
        mp: 0,
        damage,
        hit_rate,
        crit: [monster.crit[0] + 4, monster.crit[1] + 70],
        defence,
        dodge,
    }
}

/// A companion's whole base: [`fighting`] with [`hp`] and [`mp`].
#[must_use]
pub fn base(monster: &CompanionMonster, race: &RaceStats, partner: bool, level: u8) -> CompanionBase {
    CompanionBase {
        hp: hp(race, level, monster.growth, monster.hp),
        mp: mp(race, level, monster.growth, monster.mp),
        ..fighting(monster, race, partner, level)
    }
}

/// Adds a companion's base: its numbers ([`base`]) as `companion.*`, its defences, dodge and resistances, HP and MP,
/// speed and element; a pet's attack and defence upgrades (a partner's are its weapon's and armour's). A transformed
/// partner's card ([`card`]) gives the element instead of the monster.
pub(super) fn add(sheet: &mut StatSheet, companion: &CompanionHolder<'_>, gear: &dyn Gear, content: &dyn StatsContent) {
    let def = companion.def;
    let source = Source::CompanionBase {
        vnum: companion.vnum,
        level: companion.level,
    };
    // A race without a `[[stats]]` row has every constant 0.
    let none = RaceStats::default();
    let race = companion.rules.race(def.race.race).unwrap_or(&none);
    let numbers = base(&CompanionMonster::of(def), race, companion.partner, companion.level);
    for (field, value) in [
        (P::CompanionMin, numbers.damage[0]),
        (P::CompanionMax, numbers.damage[1]),
        (P::CompanionHit, numbers.hit_rate),
        (P::CompanionCritChance, numbers.crit[0]),
        (P::CompanionCritDamage, numbers.crit[1]),
        (P::HpBase, numbers.hp),
        (P::MpBase, numbers.mp),
        (P::SpeedBase, i32::from(def.speed)),
    ] {
        sheet.number(source, Target::Profile(field), value);
    }
    if !companion.partner {
        sheet.number(source, Target::Profile(P::MainUpgrade), i32::from(def.attack.upgrade));
        sheet.number(source, Target::Profile(P::ArmorUpgrade), i32::from(def.defence.upgrade));
    }
    let [melee, ranged, magic] = numbers.defence;
    let resistances = def.resistances;
    for (stat, value) in [
        (StatId::DefenceFlatMelee, melee),
        (StatId::DefenceFlatRanged, ranged),
        (StatId::DefenceFlatMagic, magic),
        (StatId::DodgeFlatMelee, numbers.dodge),
        (StatId::DodgeFlatRanged, numbers.dodge),
        (StatId::ResistanceFire, i32::from(resistances.fire)),
        (StatId::ResistanceWater, i32::from(resistances.water)),
        (StatId::ResistanceLight, i32::from(resistances.light)),
        (StatId::ResistanceShadow, i32::from(resistances.dark)),
    ] {
        sheet.number(source, Target::Stat(stat), value);
    }
    if companion.partner && companion.transformed && card(sheet, gear, content) {
        return;
    }
    // The element of its attacks sits where a character's fairy's does.
    let (element, rate) = def
        .element
        .map_or((Element::Neutral, 0), |element| (element.element, element.rate));
    sheet.fairy = Some(element);
    sheet.number(source, Target::Stat(StatId::ElementFairy), i32::from(rate));
}

/// Adds a transformed partner's card: its element and rate (instead of the monster's), its resistances and speed, and
/// its definition's effects. Whether the partner wears a partner card whose definition the content has. The skills' ranks scale the skills'
/// effects where they are resolved, not here (D123).
///
/// Source: reference server, the mate's statistics (the card counts only while the partner uses it: its resistances
/// with the worn items', its speed with the mate's), the partner card's element; plan D119.
fn card(sheet: &mut StatSheet, gear: &dyn Gear, content: &dyn StatsContent) -> bool {
    let Some(worn) = gear.worn(EquipSlot::Specialist) else {
        return false;
    };
    let Some(def) = content.item(worn.vnum) else {
        return false;
    };
    let Some(card) = def.specialist.filter(|card| card.partner) else {
        return false;
    };
    let source = |part| Source::Item {
        slot: EquipSlot::Specialist,
        instance: worn.instance,
        vnum: worn.vnum,
        part,
    };
    sheet.fairy = Some(card.element);
    let definition = source(ItemPart::Definition);
    let resistances = def.resistances;
    for (stat, value) in [
        (StatId::ElementFairy, i32::from(card.element_rate)),
        (StatId::ResistanceFire, i32::from(resistances.fire)),
        (StatId::ResistanceWater, i32::from(resistances.water)),
        (StatId::ResistanceLight, i32::from(resistances.light)),
        (StatId::ResistanceShadow, i32::from(resistances.dark)),
        (StatId::MoveSpeedFlat, i32::from(card.speed)),
    ] {
        sheet.number(definition, Target::Stat(stat), value);
    }
    let level = sheet.holder.level;
    for (index, slot) in (0u8..).zip(def.effects.iter()) {
        let text = TextRef::BCard { raw: slot.raw, level };
        for effect in slot.decoded.effects() {
            sheet.effect(source(ItemPart::Effect { index }), effect, text);
        }
    }
    true
}

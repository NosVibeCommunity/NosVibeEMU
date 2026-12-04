//! Damage buckets: where a modifier enters the damage pipeline (Phase 5).
//!
//! Source: the owner's BCard catalogue §3 (stages and type-A kinds) with the owner's decisions of 2026-12-04 (shell
//! S-% and race shells before defence; kinds of "all attacks +X %" multiply, values within a kind add; hidden defence
//! right after the crit). Which bucket a BCard feeds is one line of the decode table, so moving it is one line.

use core::fmt;

use crate::named::named;

named! {
    /// A damage bucket. Within a bucket values add; the pipeline combines buckets by their [`Stage`].
    pub enum Bucket {
        /// Flat attack from hiding (B0).
        BaseFlatAmbush = "dmg.base.flat.ambush",
        /// Flat attack against a hidden target (B0).
        BaseFlatVsHidden = "dmg.base.flat.vs_hidden",
        /// Flat attack per buff or debuff on the target, up to a maximum (B0).
        BaseFlatPerBuff = "dmg.base.flat.per_buff",
        /// Attack plus a percent of the holder's own magic defence (B0).
        BaseFlatFromMagicDefence = "dmg.base.flat.from_magic_defence",
        /// Attack plus a percent of a weapon's attack (B0).
        BaseFlatFromWeaponPct = "dmg.base.flat.from_weapon_pct",
        /// Shell S-% and race shells: on the base attack, before the +15 and defence, rounded up (owner).
        BaseSPct = "dmg.base.s_pct",
        /// Attack % of every kind before defence (tattoo, weapon skins, wings, runes; owner: before defence).
        BaseAttackPctAll = "dmg.base.attack_pct.all",
        /// Melee attack % before defence.
        BaseAttackPctMelee = "dmg.base.attack_pct.melee",
        /// Ranged attack % before defence.
        BaseAttackPctRanged = "dmg.base.attack_pct.ranged",
        /// Magic attack % before defence.
        BaseAttackPctMagic = "dmg.base.attack_pct.magic",
        /// Attack multiplied (position guessed).
        BaseFactorAll = "dmg.base.factor.all",
        /// Melee attack multiplied.
        BaseFactorMelee = "dmg.base.factor.melee",
        /// Ranged attack multiplied.
        BaseFactorRanged = "dmg.base.factor.ranged",
        /// Magic attack multiplied.
        BaseFactorMagic = "dmg.base.factor.magic",
        /// Soft damage ("bon"): a rolled attack bonus before defence (type C).
        BaseSoft = "dmg.base.soft",
        /// Soft damage of attackers against the holder.
        BaseSoftReceived = "dmg.base.soft_received",
        /// Defence % (buff group).
        DefencePct = "dmg.defence.pct",
        /// Melee defence %.
        DefencePctMelee = "dmg.defence.pct.melee",
        /// Ranged defence %.
        DefencePctRanged = "dmg.defence.pct.ranged",
        /// Magic defence %.
        DefencePctMagic = "dmg.defence.pct.magic",
        /// Defence % of shells (its own group, multiplied with the buff group).
        DefenceShellPct = "dmg.defence.shell_pct",
        /// Defence multiplied.
        DefenceFactorAll = "dmg.defence.factor.all",
        /// Melee defence multiplied.
        DefenceFactorMelee = "dmg.defence.factor.melee",
        /// Ranged defence multiplied.
        DefenceFactorRanged = "dmg.defence.factor.ranged",
        /// Magic defence multiplied.
        DefenceFactorMagic = "dmg.defence.factor.magic",
        /// Part of the target's defence ignored.
        DefenceIgnore = "dmg.defence.ignore",
        /// The holder's defence counts as 0.
        DefenceNullifyAll = "dmg.defence.nullify.all",
        /// The holder's melee defence counts as 0.
        DefenceNullifyMelee = "dmg.defence.nullify.melee",
        /// The holder's ranged defence counts as 0.
        DefenceNullifyRanged = "dmg.defence.nullify.ranged",
        /// The holder's magic defence counts as 0.
        DefenceNullifyMagic = "dmg.defence.nullify.magic",
        /// Crit damage % of the holder's crits.
        PhysicalCritDamage = "dmg.physical.crit_damage",
        /// Crit damage % of crits on the holder (subtracted from the attacker's).
        PhysicalCritDamageReceived = "dmg.physical.crit_damage_received",
        /// Damage taken from every attack, % (type B).
        PhysicalTakenAll = "dmg.physical.taken.all",
        /// Damage taken from melee attacks, % (type B).
        PhysicalTakenMelee = "dmg.physical.taken.melee",
        /// Damage taken from ranged attacks, % (type B).
        PhysicalTakenRanged = "dmg.physical.taken.ranged",
        /// Damage taken from magic attacks, % (type B).
        PhysicalTakenMagic = "dmg.physical.taken.magic",
        /// Damage taken from combo skills, % (type B).
        PhysicalComboTaken = "dmg.physical.combo_taken",
        /// Damage by distance, % (type B).
        PhysicalRange = "dmg.physical.range",
        /// Fairy element points.
        ElementFairy = "dmg.element.fairy",
        /// Fire element damage %.
        ElementPctFire = "dmg.element.pct.fire",
        /// Water element damage %.
        ElementPctWater = "dmg.element.pct.water",
        /// Light element damage %.
        ElementPctLight = "dmg.element.pct.light",
        /// Shadow element damage %.
        ElementPctShadow = "dmg.element.pct.shadow",
        /// Every element's damage %.
        ElementPctAll = "dmg.element.pct.all",
        /// Elemental damage taken, % (whole hit or element part: open).
        ElementTakenAll = "dmg.element.taken.all",
        /// Fire damage taken, %.
        ElementTakenFire = "dmg.element.taken.fire",
        /// Water damage taken, %.
        ElementTakenWater = "dmg.element.taken.water",
        /// Light damage taken, %.
        ElementTakenLight = "dmg.element.taken.light",
        /// Shadow damage taken, %.
        ElementTakenShadow = "dmg.element.taken.shadow",
        /// K1: the common "all attacks +X %" kind (attack potion, costumes, mini pets).
        TotalCommon = "dmg.total.common",
        /// K2: the family bonus (no BCard).
        TotalFamily = "dmg.total.family",
        /// K3: enhanced fairy and the Act 10 passive book (not identified among BCards).
        TotalFairyBook = "dmg.total.fairy_book",
        /// K4: the Celestial Spire Catacombs.
        TotalCatacombs = "dmg.total.catacombs",
        /// K5: against a monster type or race.
        TotalVsMonsterType = "dmg.total.vs_monster_type",
        /// PvE by area (acts, raids, instances).
        TotalPveArea = "dmg.total.pve_area",
        /// PvP attack.
        TotalPvpAttack = "dmg.total.pvp_attack",
        /// Skill damage.
        TotalSkill = "dmg.total.skill",
        /// A rolled "this hit +X %".
        TotalProcAttack = "dmg.total.proc_attack",
        /// The tattoo loa procs.
        TotalTattooProc = "dmg.total.tattoo_proc",
        /// Damage received (defender side).
        TotalReceived = "dmg.total.received",
        /// Damage received from attacks below an upgrade level.
        TotalReceivedBelowUpgradeAll = "dmg.total.received.below_upgrade.all",
        /// Damage received from melee attacks below an upgrade level.
        TotalReceivedBelowUpgradeMelee = "dmg.total.received.below_upgrade.melee",
        /// Damage received from ranged attacks below an upgrade level.
        TotalReceivedBelowUpgradeRanged = "dmg.total.received.below_upgrade.ranged",
        /// Damage received from magic attacks below an upgrade level.
        TotalReceivedBelowUpgradeMagic = "dmg.total.received.below_upgrade.magic",
        /// PvP damage received (shared cap 75 %).
        TotalPvpTaken = "dmg.total.pvp_taken",
        /// Soft defence: rolled reductions of damage taken from every attack, one additive pool.
        TotalSoftDefenceAll = "dmg.total.soft_defence.all",
        /// Soft defence against melee attacks.
        TotalSoftDefenceMelee = "dmg.total.soft_defence.melee",
        /// Soft defence against ranged attacks.
        TotalSoftDefenceRanged = "dmg.total.soft_defence.ranged",
        /// Soft defence against magic attacks.
        TotalSoftDefenceMagic = "dmg.total.soft_defence.magic",
        /// Final crit damage of the holder's crits.
        TotalFinalCrit = "dmg.total.final_crit",
        /// Final crit damage of crits on the holder.
        TotalFinalCritReceived = "dmg.total.final_crit_received",
        /// The hit deals a percent of the target's max HP.
        SetterPctMaxHp = "dmg.setter.pct_max_hp",
        /// The holder deals at most this much per hit.
        SetterCapDealt = "dmg.setter.cap_dealt",
        /// Crits on the holder deal at most this much.
        SetterCritCapReceived = "dmg.setter.crit_cap_received",
        /// Damage from ongoing debuffs, % (periodic damage only).
        DotTakenPerDebuff = "dmg.dot.taken_per_debuff",
    }
}

/// The stage of the damage pipeline a bucket belongs to, in pipeline order (catalogue §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stage {
    /// Flat attack added to the base (B0).
    BaseFlat,
    /// Shell S-% (ceil, before the +15).
    ShellPct,
    /// Attack % before defence.
    AttackPct,
    /// Attack multipliers.
    BaseFactor,
    /// Soft damage (rolled).
    Soft,
    /// Defence and its modifiers.
    Defence,
    /// Crit damage.
    Crit,
    /// Type B: damage taken by attack kind, range.
    TypeB,
    /// Element.
    Element,
    /// Type A: one multiplier per kind, values within a kind add (R8).
    TypeA,
    /// Setters and caps.
    Setter,
    /// Periodic damage only.
    Dot,
}

impl Stage {
    /// The stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::BaseFlat => "base_flat",
            Self::ShellPct => "shell_pct",
            Self::AttackPct => "attack_pct",
            Self::BaseFactor => "base_factor",
            Self::Soft => "soft",
            Self::Defence => "defence",
            Self::Crit => "crit",
            Self::TypeB => "type_b",
            Self::Element => "element",
            Self::TypeA => "type_a",
            Self::Setter => "setter",
            Self::Dot => "dot",
        }
    }
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl Bucket {
    /// The pipeline stage.
    #[must_use]
    pub const fn stage(self) -> Stage {
        use Bucket as B;
        match self {
            B::BaseFlatAmbush
            | B::BaseFlatVsHidden
            | B::BaseFlatPerBuff
            | B::BaseFlatFromMagicDefence
            | B::BaseFlatFromWeaponPct => Stage::BaseFlat,
            B::BaseSPct => Stage::ShellPct,
            B::BaseAttackPctAll | B::BaseAttackPctMelee | B::BaseAttackPctRanged | B::BaseAttackPctMagic => {
                Stage::AttackPct
            }
            B::BaseFactorAll | B::BaseFactorMelee | B::BaseFactorRanged | B::BaseFactorMagic => Stage::BaseFactor,
            B::BaseSoft | B::BaseSoftReceived => Stage::Soft,
            B::DefencePct
            | B::DefencePctMelee
            | B::DefencePctRanged
            | B::DefencePctMagic
            | B::DefenceShellPct
            | B::DefenceFactorAll
            | B::DefenceFactorMelee
            | B::DefenceFactorRanged
            | B::DefenceFactorMagic
            | B::DefenceIgnore
            | B::DefenceNullifyAll
            | B::DefenceNullifyMelee
            | B::DefenceNullifyRanged
            | B::DefenceNullifyMagic => Stage::Defence,
            B::PhysicalCritDamage | B::PhysicalCritDamageReceived => Stage::Crit,
            B::PhysicalTakenAll
            | B::PhysicalTakenMelee
            | B::PhysicalTakenRanged
            | B::PhysicalTakenMagic
            | B::PhysicalComboTaken
            | B::PhysicalRange => Stage::TypeB,
            B::ElementFairy
            | B::ElementPctFire
            | B::ElementPctWater
            | B::ElementPctLight
            | B::ElementPctShadow
            | B::ElementPctAll
            | B::ElementTakenAll
            | B::ElementTakenFire
            | B::ElementTakenWater
            | B::ElementTakenLight
            | B::ElementTakenShadow => Stage::Element,
            B::TotalCommon
            | B::TotalFamily
            | B::TotalFairyBook
            | B::TotalCatacombs
            | B::TotalVsMonsterType
            | B::TotalPveArea
            | B::TotalPvpAttack
            | B::TotalSkill
            | B::TotalProcAttack
            | B::TotalTattooProc
            | B::TotalReceived
            | B::TotalReceivedBelowUpgradeAll
            | B::TotalReceivedBelowUpgradeMelee
            | B::TotalReceivedBelowUpgradeRanged
            | B::TotalReceivedBelowUpgradeMagic
            | B::TotalPvpTaken
            | B::TotalSoftDefenceAll
            | B::TotalSoftDefenceMelee
            | B::TotalSoftDefenceRanged
            | B::TotalSoftDefenceMagic
            | B::TotalFinalCrit
            | B::TotalFinalCritReceived => Stage::TypeA,
            B::SetterPctMaxHp | B::SetterCapDealt | B::SetterCritCapReceived => Stage::Setter,
            B::DotTakenPerDebuff => Stage::Dot,
        }
    }
}

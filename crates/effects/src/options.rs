//! Shell and cellon options: not BCards, their own option codes with their own client texts.
//!
//! The content's shell and cellon option kinds (`ShellOptionId`, `CellonOptionId`, task 4.2) each name one of these
//! codes; `decode::shell` and `decode::cellon` turn a line (option, value) into effects.

use core::fmt;

macro_rules! coded {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $( $(#[$vmeta:meta])* $variant:ident = $code:literal, $text:literal; )*
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name {
            $( $(#[$vmeta])* $variant, )*
        }

        impl $name {
            /// Every option, in code order.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];
            /// The number of options.
            pub const COUNT: usize = Self::ALL.len();

            /// The game's code.
            #[must_use]
            pub const fn code(self) -> u8 {
                match self {
                    $( Self::$variant => $code, )*
                }
            }

            /// The option of a game code.
            #[must_use]
            pub const fn from_code(code: u8) -> Option<Self> {
                match code {
                    $( $code => Some(Self::$variant), )*
                    _ => None,
                }
            }

            /// The stable name (the content's option names, the stats API).
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self {
                    $( Self::$variant => $text, )*
                }
            }

            /// The option of a stable name.
            #[must_use]
            pub fn from_name(name: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|option| option.name() == name)
            }

            /// The position in [`Self::ALL`].
            #[must_use]
            pub const fn index(self) -> usize {
                self as usize
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.name())
            }
        }
    };
}

coded! {
    /// A shell option (weapon options 1–50, armour options 51–96).
    ///
    /// Source: reference server, shell effect type enum (the game's codes).
    pub enum ShellOption {
        /// Weapon: damage added to the weapon's least and most damage.
        EnhancedDamage = 1, "enhanced_damage";
        /// Weapon: S-% damage.
        DamagePct = 2, "damage_pct";
        /// Weapon: minor bleeding on hit.
        MinorBleeding = 3, "minor_bleeding";
        /// Weapon: bleeding on hit.
        Bleeding = 4, "bleeding";
        /// Weapon: heavy bleeding on hit.
        HeavyBleeding = 5, "heavy_bleeding";
        /// Weapon: blackout on hit.
        Blackout = 6, "blackout";
        /// Weapon: freeze on hit.
        Freeze = 7, "freeze";
        /// Weapon: deadly blackout on hit.
        DeadlyBlackout = 8, "deadly_blackout";
        /// Weapon: damage against plants %.
        VsPlant = 9, "vs_plant";
        /// Weapon: damage against animals %.
        VsAnimal = 10, "vs_animal";
        /// Weapon: damage against enemies %.
        VsEnemy = 11, "vs_enemy";
        /// Weapon: damage against undead %.
        VsUndead = 12, "vs_undead";
        /// Weapon: damage against small monsters %.
        VsSmallMonster = 13, "vs_small_monster";
        /// Weapon: damage against big monsters %.
        VsBigMonster = 14, "vs_big_monster";
        /// Weapon: crit chance (not on staffs).
        CritChance = 15, "crit_chance";
        /// Weapon: crit damage (not on staffs).
        CritDamage = 16, "crit_damage";
        /// Weapon: anti magic disorder (staffs only).
        AntiMagicDisorder = 17, "anti_magic_disorder";
        /// Weapon: fire energy.
        FireEnergy = 18, "fire_energy";
        /// Weapon: water energy.
        WaterEnergy = 19, "water_energy";
        /// Weapon: light energy.
        LightEnergy = 20, "light_energy";
        /// Weapon: shadow energy.
        ShadowEnergy = 21, "shadow_energy";
        /// Weapon: every element's energy.
        ElementEnergy = 22, "element_energy";
        /// Weapon: less MP used.
        ReducedMpCost = 23, "reduced_mp_cost";
        /// Weapon: HP recovered for a kill.
        HpOnKill = 24, "hp_on_kill";
        /// Weapon: MP recovered for a kill.
        MpOnKill = 25, "mp_on_kill";
        /// Weapon: specialist attack points.
        SpAttack = 26, "sp_attack";
        /// Weapon: specialist defence points.
        SpDefence = 27, "sp_defence";
        /// Weapon: specialist element points.
        SpElement = 28, "sp_element";
        /// Weapon: specialist HP and MP points.
        SpHpMp = 29, "sp_hpmp";
        /// Weapon: every specialist point kind.
        SpAll = 30, "sp_all";
        /// Weapon: more gold.
        GainGold = 31, "gain_gold";
        /// Weapon: more experience.
        GainXp = 32, "gain_xp";
        /// Weapon: more job experience.
        GainJobXp = 33, "gain_job_xp";
        /// Weapon: PvP damage %.
        PvpDamagePct = 34, "pvp_damage_pct";
        /// Weapon: the enemy's defence reduced % in PvP.
        PvpDefenceIgnore = 35, "pvp_defence_ignore";
        /// Weapon: the enemy's fire resistance reduced in PvP.
        PvpPierceFire = 36, "pvp_pierce_fire";
        /// Weapon: the enemy's water resistance reduced in PvP.
        PvpPierceWater = 37, "pvp_pierce_water";
        /// Weapon: the enemy's light resistance reduced in PvP.
        PvpPierceLight = 38, "pvp_pierce_light";
        /// Weapon: the enemy's shadow resistance reduced in PvP.
        PvpPierceShadow = 39, "pvp_pierce_shadow";
        /// Weapon: every enemy resistance reduced in PvP.
        PvpPierceAll = 40, "pvp_pierce_all";
        /// Weapon: never miss in PvP, with a chance.
        PvpNeverMiss = 41, "pvp_never_miss";
        /// Weapon: PvP damage +15 %, with a chance.
        PvpDamageAt15 = 42, "pvp_damage_at_15";
        /// Weapon: the enemy's MP reduced in PvP.
        PvpDrainMp = 43, "pvp_drain_mp";
        /// Weapon (champion): fire resistance pierced %.
        PiercePctFire = 44, "pierce_pct_fire";
        /// Weapon (champion): water resistance pierced %.
        PiercePctWater = 45, "pierce_pct_water";
        /// Weapon (champion): light resistance pierced %.
        PiercePctLight = 46, "pierce_pct_light";
        /// Weapon (champion): shadow resistance pierced %.
        PiercePctShadow = 47, "pierce_pct_shadow";
        /// Weapon (champion): specialist points for a kill.
        SpOnKill = 48, "sp_on_kill";
        /// Weapon (champion): precision (hit rate).
        Precision = 49, "precision";
        /// Weapon (champion): focus (concentration).
        Focus = 50, "focus";
        /// Armour: melee defence.
        MeleeDefence = 51, "melee_defence";
        /// Armour: ranged defence.
        RangedDefence = 52, "ranged_defence";
        /// Armour: magic defence.
        MagicDefence = 53, "magic_defence";
        /// Armour: defence %.
        DefencePct = 54, "defence_pct";
        /// Armour: lower chance of minor bleeding.
        ResistMinorBleeding = 55, "resist_minor_bleeding";
        /// Armour: lower chance of bleeding and minor bleeding.
        ResistBleeding = 56, "resist_bleeding";
        /// Armour: lower chance of every bleeding.
        ResistAllBleeding = 57, "resist_all_bleeding";
        /// Armour: lower chance of stun.
        ResistStun = 58, "resist_stun";
        /// Armour: lower chance of every stun.
        ResistAllStun = 59, "resist_all_stun";
        /// Armour: lower chance of paralysis.
        ResistParalysis = 60, "resist_paralysis";
        /// Armour: lower chance of freezing.
        ResistFreeze = 61, "resist_freeze";
        /// Armour: lower chance of blindness.
        ResistBlind = 62, "resist_blind";
        /// Armour: lower chance of slowing.
        ResistSlow = 63, "resist_slow";
        /// Armour: lower chance of armour breaking.
        ResistArmourBreak = 64, "resist_armour_break";
        /// Armour: lower chance of shock.
        ResistShock = 65, "resist_shock";
        /// Armour: lower chance of poison paralysis.
        ResistPoisonParalysis = 66, "resist_poison_paralysis";
        /// Armour: lower chance of every bad effect.
        ResistAll = 67, "resist_all";
        /// Armour: HP recovery while resting.
        HpRecoveryRest = 68, "hp_recovery_rest";
        /// Armour: natural HP recovery.
        HpRecovery = 69, "hp_recovery";
        /// Armour: MP recovery while resting.
        MpRecoveryRest = 70, "mp_recovery_rest";
        /// Armour: natural MP recovery.
        MpRecovery = 71, "mp_recovery";
        /// Armour: HP recovery while defending.
        HpRecoveryDefending = 72, "hp_recovery_defending";
        /// Armour: lower chance to receive a crit.
        ReducedCritReceived = 73, "reduced_crit_received";
        /// Armour: fire resistance.
        FireResistance = 74, "fire_resistance";
        /// Armour: water resistance.
        WaterResistance = 75, "water_resistance";
        /// Armour: light resistance.
        LightResistance = 76, "light_resistance";
        /// Armour: shadow resistance.
        ShadowResistance = 77, "shadow_resistance";
        /// Armour: every resistance.
        AllResistance = 78, "all_resistance";
        /// Armour: less dignity lost.
        ReducedDignityLoss = 79, "reduced_dignity_loss";
        /// Armour: fewer production points used.
        ReducedProductionCost = 80, "reduced_production_cost";
        /// Armour: higher production chance.
        ProductionChance = 81, "production_chance";
        /// Armour: recovery items work better.
        RecoveryItems = 82, "recovery_items";
        /// Armour: PvP defence %.
        PvpDefencePct = 83, "pvp_defence_pct";
        /// Armour: dodge melee attacks in PvP.
        PvpDodgeMelee = 84, "pvp_dodge_melee";
        /// Armour: dodge ranged attacks in PvP.
        PvpDodgeRanged = 85, "pvp_dodge_ranged";
        /// Armour: dodge magic attacks in PvP (client text 2910; the name is the reference data's).
        IgnoreMagicDamage = 86, "ignore_magic_damage";
        /// Armour: dodge every attack in PvP (client text 2911).
        DodgeAll = 87, "dodge_all";
        /// Armour: MP protected in PvP.
        PvpProtectMp = 88, "pvp_protect_mp";
        /// Armour (champion): immune to fire damage in PvP, with a chance.
        PvpImmuneFire = 89, "pvp_immune_fire";
        /// Armour (champion): immune to water damage in PvP, with a chance.
        PvpImmuneWater = 90, "pvp_immune_water";
        /// Armour (champion): immune to light damage in PvP, with a chance.
        PvpImmuneLight = 91, "pvp_immune_light";
        /// Armour (champion): immune to shadow damage in PvP, with a chance.
        PvpImmuneShadow = 92, "pvp_immune_shadow";
        /// Armour (champion): absorbs damage % (first grade).
        AbsorbA = 93, "absorb_a";
        /// Armour (champion): absorbs damage % (second grade).
        AbsorbB = 94, "absorb_b";
        /// Armour (champion): absorbs damage % (third grade).
        AbsorbC = 95, "absorb_c";
        /// Armour (champion): dodge.
        Evasion = 96, "evasion";
    }
}

coded! {
    /// A cellon option on a jewel.
    ///
    /// Source: reference server, cellon type enum (codes 0–5). Whether the official game has more is an open
    /// question (`docs/spec/combat/effects.md`).
    pub enum CellonOption {
        /// Max HP.
        Hp = 0, "hp";
        /// Max MP.
        Mp = 1, "mp";
        /// HP recovery.
        HpRecovery = 2, "hp_recovery";
        /// MP recovery.
        MpRecovery = 3, "mp_recovery";
        /// Less MP used.
        MpCost = 4, "mp_cost";
        /// Less critical damage taken.
        CritDamageReceived = 5, "crit_damage_received";
    }
}

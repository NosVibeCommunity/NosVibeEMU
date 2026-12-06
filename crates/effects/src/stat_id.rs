//! Every plain stat a character sheet sums: one variant each, with a stable name, a group and a dormant mark.
//!
//! Source: the owner's BCard catalogue §2 (the stat list), plus the stats shell and cellon options add (catalogue
//! §5, the reference server's shell option list). Damage modifiers are [`Bucket`](crate::Bucket)s, not stats.

use core::fmt;

/// The group a stat is shown under (`stats.get`, `$stats`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StatGroup {
    /// Attack, hit, crit, skills.
    Offence,
    /// Defence, dodge, received crits, resistance to bad effects.
    Defence,
    /// Element energies, fairy element, resistances.
    Element,
    /// HP, MP, recovery, movement, visibility.
    Vitals,
    /// Experience, gold, drops, reputation, and the gains of systems not built yet.
    Gains,
    /// Specialist points.
    Specialist,
    /// Summoned squads and heroes.
    Companions,
    /// Player against player.
    Pvp,
}

impl StatGroup {
    /// The stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Offence => "offence",
            Self::Defence => "defence",
            Self::Element => "element",
            Self::Vitals => "vitals",
            Self::Gains => "gains",
            Self::Specialist => "specialist",
            Self::Companions => "companions",
            Self::Pvp => "pvp",
        }
    }
}

impl fmt::Display for StatGroup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

macro_rules! stats {
    ($( $(#[doc = $doc:literal])* $variant:ident = $text:literal, $group:ident, $dormant:literal; )*) => {
        /// A plain stat of the character sheet.
        ///
        /// Names are a contract of the stats API (`docs/spec/stats/api.md`): a rename is a visible change. Values of
        /// one stat from different sources add (rule R2) unless the decode row says otherwise.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum StatId {
            $( $(#[doc = $doc])* $variant, )*
        }

        impl StatId {
            /// Every stat, in declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];
            /// The number of stats: the length of the sheet's totals array.
            pub const COUNT: usize = Self::ALL.len();

            /// The stable name.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self {
                    $( Self::$variant => $text, )*
                }
            }

            /// The group it is shown under.
            #[must_use]
            pub const fn group(self) -> StatGroup {
                match self {
                    $( Self::$variant => StatGroup::$group, )*
                }
            }

            /// Whether no planned system reads it yet (fishing, cooking, pet trainer, specialist points, raid and
            /// Miniland gains): summed and shown, read by nothing (plan phase 4, D61).
            #[must_use]
            pub const fn dormant(self) -> bool {
                match self {
                    $( Self::$variant => $dormant, )*
                }
            }

            /// What it is: its documentation (the stats schema, `docs/spec/stats/api.md`).
            #[must_use]
            pub const fn description(self) -> &'static str {
                match self {
                    $( Self::$variant => concat!($($doc),*), )*
                }
            }

            /// The stat of a stable name.
            #[must_use]
            pub fn from_name(name: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|stat| stat.name() == name)
            }

            /// The position in [`Self::ALL`], for the sheet's array.
            #[must_use]
            pub const fn index(self) -> usize {
                self as usize
            }
        }

        impl fmt::Display for StatId {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.name())
            }
        }
    };
}

stats! {
    // Offence (catalogue §2.2).
    /// Flat attack, every attack kind.
    AttackFlatAll = "attack.flat.all", Offence, false;
    /// Flat melee attack.
    AttackFlatMelee = "attack.flat.melee", Offence, false;
    /// Flat ranged attack.
    AttackFlatRanged = "attack.flat.ranged", Offence, false;
    /// Flat magic attack.
    AttackFlatMagic = "attack.flat.magic", Offence, false;
    /// Damage added to the wearing weapon's least and most damage (shell "enhanced damage").
    AttackFlatWeapon = "attack.flat.weapon", Offence, false;
    /// Weapon upgrade levels in the upgrade-difference table.
    AttackLevel = "attack.level", Offence, false;
    /// Flat hit rate, every attack kind.
    HitFlatAll = "hit.flat.all", Offence, false;
    /// Flat melee hit rate.
    HitFlatMelee = "hit.flat.melee", Offence, false;
    /// Flat ranged hit rate.
    HitFlatRanged = "hit.flat.ranged", Offence, false;
    /// Hit rate in percent.
    HitPct = "hit.pct", Offence, false;
    /// Chance in percent that a non-magic attack always hits (rolled per source, R3).
    HitGuaranteedChance = "hit.guaranteed_chance", Offence, false;
    /// Concentration while casting magic.
    ConcentrationFlat = "concentration.flat", Offence, false;
    /// Concentration in percent.
    ConcentrationPct = "concentration.pct", Offence, false;
    /// Crit chance in percentage points.
    CritChance = "crit.chance", Offence, false;
    /// A fixed crit chance that replaces the normal one (assumed, catalogue §6.1).
    CritFixedChance = "crit.fixed_chance", Offence, false;
    /// Attack range in cells.
    AttackRange = "attack.range", Offence, false;
    /// Area attack radius in cells.
    AoeRadius = "aoe.radius", Offence, false;
    /// Area attack radius in percent.
    AoeRadiusPct = "aoe.radius_pct", Offence, false;
    /// Ambush range in cells.
    AmbushRange = "ambush.range", Offence, false;
    /// Skill cooldowns in percent (negative is shorter; cap 80 %, R5).
    CooldownPct = "cooldown.pct", Offence, false;
    /// Magic skill cooldowns in percent (cap 80 %, R5).
    CooldownMagicPct = "cooldown.magic_pct", Offence, false;
    /// MP cost of skills in percent.
    MpCostPct = "mp_cost.pct", Offence, false;
    /// Duration of the holder's effects in percent.
    EffectDurationPct = "effect_duration.pct", Offence, false;
    /// "Effect duration" of melee attacks (unit open, catalogue §6.1).
    EffectDurationMelee = "effect_duration.melee", Offence, false;
    /// "Effect duration" of ranged attacks (unit open).
    EffectDurationRanged = "effect_duration.ranged", Offence, false;
    /// "Effect duration" of magic attacks (unit open).
    EffectDurationMagic = "effect_duration.magic", Offence, false;
    /// Attack speed in percent.
    AttackSpeedPct = "attack_speed.pct", Offence, false;
    /// Basic attack time in tenths of a second.
    BasicAttackCooldown = "basic_attack.cooldown", Offence, false;

    // Defence (catalogue §2.3).
    /// Flat melee, ranged and magic defence.
    DefenceFlatAll = "defence.flat.all", Defence, false;
    /// Flat melee defence.
    DefenceFlatMelee = "defence.flat.melee", Defence, false;
    /// Flat ranged defence.
    DefenceFlatRanged = "defence.flat.ranged", Defence, false;
    /// Flat magic defence.
    DefenceFlatMagic = "defence.flat.magic", Defence, false;
    /// Armour upgrade levels in the upgrade-difference table.
    DefenceLevel = "defence.level", Defence, false;
    /// Flat dodge against melee and ranged attacks.
    DodgeFlatAll = "dodge.flat.all", Defence, false;
    /// Flat dodge against melee attacks.
    DodgeFlatMelee = "dodge.flat.melee", Defence, false;
    /// Flat dodge against ranged attacks.
    DodgeFlatRanged = "dodge.flat.ranged", Defence, false;
    /// Dodge in percent.
    DodgePct = "dodge.pct", Defence, false;
    /// Chance in percent to dodge a non-magic attack, on top of normal dodge (R3).
    DodgeGuaranteedChance = "dodge.guaranteed_chance", Defence, false;
    /// Dodge chance from missing HP (missing HP % × value ÷ 100).
    DodgeChanceByMissingHp = "dodge.chance_by_missing_hp", Defence, false;
    /// Chance to receive a crit, in percentage points.
    CritReceivedChance = "crit.received_chance", Defence, false;
    /// Chance to receive a crit from a sniper attack.
    CritReceivedChanceSnipe = "crit.received_chance_snipe", Defence, false;
    /// Flat defence against critical damage.
    CritReceivedDamageFlatDefence = "crit.received_damage_flat_defence", Defence, false;
    /// Morale.
    Morale = "morale", Defence, false;
    /// Morale multiplier (doubled or halved).
    MoraleFactor = "morale.factor", Defence, false;
    /// Chance to resist being pushed or pulled.
    ForcedMoveResist = "forced_move_resist", Defence, false;
    /// Chance to resist bad effects of every kind up to a level.
    DebuffResistAll = "debuff_resist.all", Defence, false;
    /// Chance to resist general bad effects up to a level.
    DebuffResistGeneral = "debuff_resist.general", Defence, false;
    /// Chance to resist magic bad effects up to a level.
    DebuffResistMagic = "debuff_resist.magic", Defence, false;
    /// Chance to resist very toxic bad effects up to a level.
    DebuffResistPoison = "debuff_resist.poison", Defence, false;
    /// Chance to resist disease effects up to a level.
    DebuffResistDisease = "debuff_resist.disease", Defence, false;
    /// Chance to resist bad effects per own buff (cap 30 %).
    DebuffResistPerOwnBuff = "debuff_resist.per_own_buff", Defence, false;
    /// Chance to resist one card and the lower levels of its group.
    BuffResistCard = "buff_resist.card", Defence, false;
    /// Chance to block the bad effects of a card group up to a level.
    ImmuneBuffGroup = "immune.buff_group", Defence, false;
    /// Chance to reflect a bad effect to its caster.
    DebuffReflectChance = "debuff_reflect_chance", Defence, false;
    /// How much the attacker's attack-strengthening buffs are reduced (size open).
    EnemyAttackBuffsReduced = "enemy_attack_buffs.reduced", Defence, false;
    /// Shell: lower chance of minor bleeding.
    ShellResistMinorBleeding = "shell_resist.minor_bleeding", Defence, false;
    /// Shell: lower chance of bleeding and minor bleeding.
    ShellResistBleeding = "shell_resist.bleeding", Defence, false;
    /// Shell: lower chance of every bleeding.
    ShellResistAllBleeding = "shell_resist.all_bleeding", Defence, false;
    /// Shell: lower chance of stun.
    ShellResistStun = "shell_resist.stun", Defence, false;
    /// Shell: lower chance of every stun.
    ShellResistAllStun = "shell_resist.all_stun", Defence, false;
    /// Shell: lower chance of paralysis.
    ShellResistParalysis = "shell_resist.paralysis", Defence, false;
    /// Shell: lower chance of freezing.
    ShellResistFreeze = "shell_resist.freeze", Defence, false;
    /// Shell: lower chance of blindness.
    ShellResistBlind = "shell_resist.blind", Defence, false;
    /// Shell: lower chance of slowing.
    ShellResistSlow = "shell_resist.slow", Defence, false;
    /// Shell: lower chance of armour breaking.
    ShellResistArmourBreak = "shell_resist.armour_break", Defence, false;
    /// Shell: lower chance of shock.
    ShellResistShock = "shell_resist.shock", Defence, false;
    /// Shell: lower chance of poison paralysis.
    ShellResistPoisonParalysis = "shell_resist.poison_paralysis", Defence, false;
    /// Shell: lower chance of every bad effect.
    ShellResistAll = "shell_resist.all", Defence, false;

    // Elements and resistances (catalogue §2.4).
    /// Fire energy.
    ElementEnergyFire = "element.energy.fire", Element, false;
    /// Water energy.
    ElementEnergyWater = "element.energy.water", Element, false;
    /// Light energy.
    ElementEnergyLight = "element.energy.light", Element, false;
    /// Shadow energy.
    ElementEnergyShadow = "element.energy.shadow", Element, false;
    /// Energy for whatever element the holder attacks with.
    ElementEnergyAll = "element.energy.all", Element, false;
    /// The fairy's element, in percentage points.
    ElementFairy = "element.fairy", Element, false;
    /// Fire resistance.
    ResistanceFire = "resistance.fire", Element, false;
    /// Water resistance.
    ResistanceWater = "resistance.water", Element, false;
    /// Light resistance.
    ResistanceLight = "resistance.light", Element, false;
    /// Shadow resistance.
    ResistanceShadow = "resistance.shadow", Element, false;
    /// All four resistances.
    ResistanceAll = "resistance.all", Element, false;
    /// All resistances in percent (of the value or points: open, catalogue §6.1).
    ResistancePctAll = "resistance.pct.all", Element, false;
    /// Fire resistance in percent.
    ResistancePctFire = "resistance.pct.fire", Element, false;
    /// Water resistance in percent.
    ResistancePctWater = "resistance.pct.water", Element, false;
    /// Light resistance in percent.
    ResistancePctLight = "resistance.pct.light", Element, false;
    /// Shadow resistance in percent.
    ResistancePctShadow = "resistance.pct.shadow", Element, false;
    /// Points taken off the target's resistances (attacker side).
    ResistancePierceAll = "resistance.pierce.all", Element, false;
    /// Points taken off the target's fire resistance.
    ResistancePierceFire = "resistance.pierce.fire", Element, false;
    /// Points taken off the target's water resistance.
    ResistancePierceWater = "resistance.pierce.water", Element, false;
    /// Points taken off the target's light resistance.
    ResistancePierceLight = "resistance.pierce.light", Element, false;
    /// Points taken off the target's shadow resistance.
    ResistancePierceShadow = "resistance.pierce.shadow", Element, false;

    // HP, MP, recovery, movement, visibility (catalogue §2.5).
    /// Max HP.
    HpMaxFlat = "hp.max.flat", Vitals, false;
    /// Max MP.
    MpMaxFlat = "mp.max.flat", Vitals, false;
    /// Max HP in percent.
    HpMaxPct = "hp.max.pct", Vitals, false;
    /// Max MP in percent.
    MpMaxPct = "mp.max.pct", Vitals, false;
    /// Natural HP recovery per tick.
    HpRegenFlat = "hp.regen.flat", Vitals, false;
    /// Natural MP recovery per tick.
    MpRegenFlat = "mp.regen.flat", Vitals, false;
    /// HP recovery in percent.
    HpRegenPct = "hp.regen.pct", Vitals, false;
    /// MP recovery in percent.
    MpRegenPct = "mp.regen.pct", Vitals, false;
    /// HP recovery while resting (shell).
    HpRegenRest = "hp.regen.rest", Vitals, false;
    /// MP recovery while resting (shell).
    MpRegenRest = "mp.regen.rest", Vitals, false;
    /// HP recovered while defending (shell).
    HpRegenDefending = "hp.regen.defending", Vitals, false;
    /// How much recovery items restore, in percent.
    RecoveryItemPct = "recovery_item.pct", Vitals, false;
    /// Food's additional HP in percent.
    AdditionalHpPct = "additional_hp.pct", Vitals, false;
    /// Food's additional MP in percent.
    AdditionalMpPct = "additional_mp.pct", Vitals, false;
    /// Food's maximum additional HP in percent.
    AdditionalHpMaxPct = "additional_hp.max_pct", Vitals, false;
    /// Movement speed.
    MoveSpeedFlat = "move.speed.flat", Vitals, false;
    /// Movement speed in percent.
    MoveSpeedPct = "move.speed.pct", Vitals, false;
    /// Movement speed while hidden.
    MoveSpeedHidden = "move.speed.hidden", Vitals, false;
    /// Radius in cells within which hidden characters are seen.
    SeeHiddenRadius = "see_hidden.radius", Vitals, false;
    /// Sees hidden characters nearby.
    SeeHiddenNearby = "see_hidden.nearby", Vitals, false;

    // Gains and economy (catalogue §2.6).
    /// Experience in percent.
    GainXp = "gain.xp", Gains, false;
    /// Job experience in percent.
    GainJobXp = "gain.job_xp", Gains, false;
    /// Combat and job experience in percent.
    GainCombatAndJobXp = "gain.combat_and_job_xp", Gains, false;
    /// Champion experience in percent.
    GainChampionXp = "gain.champion_xp", Gains, false;
    /// Champion experience lost on death, in percent.
    LossChampionXpOnDeath = "loss.champion_xp_on_death", Gains, false;
    /// Gold earned in percent.
    GainGold = "gain.gold", Gains, false;
    /// Chance that a dropped item drops again.
    DropDoubleChance = "drop.double_chance", Gains, false;
    /// Chance of no loot at all.
    DropNoneChance = "drop.none_chance", Gains, false;
    /// Reputation gained in percent.
    GainReputation = "gain.reputation", Gains, false;
    /// Reputation lost on death, in percent.
    LossReputationOnDeath = "loss.reputation_on_death", Gains, false;
    /// Dignity lost on death, in percent (shell).
    LossDignityOnDeath = "loss.dignity_on_death", Gains, false;
    /// Fairy experience in percent.
    GainFairyXp = "gain.fairy_xp", Gains, false;
    /// Chance of an extra raid token.
    RaidExtraTokenChance = "raid.extra_token_chance", Gains, true;
    /// Chance of an extra raid box.
    RaidExtraBoxChance = "raid.extra_box_chance", Gains, true;
    /// Miniland production points used, in percent.
    MinilandProductionCostPct = "miniland.production_cost_pct", Gains, true;
    /// Miniland production chance, in percent (shell).
    MinilandProductionChancePct = "miniland.production_chance_pct", Gains, true;
    /// Chance to catch a fish.
    FishingCatch = "fishing.catch", Gains, true;
    /// Chance that the line breaks.
    FishingLineBreak = "fishing.line_break", Gains, true;
    /// Chance that bait is not used.
    FishingBaitSave = "fishing.bait_save", Gains, true;
    /// Chance of an extra fish.
    FishingExtraFish = "fishing.extra_fish", Gains, true;
    /// Chance of a rare fish.
    FishingRareFish = "fishing.rare_fish", Gains, true;
    /// Fishing experience in percent.
    GainFishingXp = "gain.fishing_xp", Gains, true;
    /// Cooking experience in percent.
    GainCookingXp = "gain.cooking_xp", Gains, true;
    /// Chance of a great success when cooking.
    CookingGreatSuccess = "cooking.great_success", Gains, true;
    /// Chance of extra ingredients.
    CookingExtraIngredients = "cooking.extra_ingredients", Gains, true;
    /// Chance of extra meals.
    CookingExtraMeal = "cooking.extra_meal", Gains, true;
    /// Chance that spices are not used (negative: extra spices used).
    CookingSpiceSave = "cooking.spice_save", Gains, true;
    /// Pet training experience in percent.
    GainPetTrainingXp = "gain.pet_training_xp", Gains, true;
    /// Chance of an extra essence from a pet.
    PetExtraEssenceChance = "pet.extra_essence_chance", Gains, true;
    /// Pet trainer specialist experience in percent.
    GainPetTrainerSpXp = "gain.pet_trainer_sp_xp", Gains, true;

    // Specialist points (catalogue §2.6): a transformed player's card reads them (task 6.3, D110).
    /// Every specialist skill point kind.
    SpPointsAll = "sp_points.all", Specialist, false;
    /// Specialist attack points.
    SpPointsAttack = "sp_points.attack", Specialist, false;
    /// Specialist defence points.
    SpPointsDefence = "sp_points.defence", Specialist, false;
    /// Specialist element points.
    SpPointsElement = "sp_points.element", Specialist, false;
    /// Specialist HP and MP points.
    SpPointsHpMp = "sp_points.hpmp", Specialist, false;

    // Companions.
    /// Summoned squads' attack (value + level × second value).
    SquadAttack = "squad.attack", Companions, false;
    /// Summoned squads' defence.
    SquadDefence = "squad.defence", Companions, false;
    /// Chance that a hero is summoned.
    HeroSummonChance = "hero_summon.chance", Companions, false;
    /// Summoned hero's attack in percent.
    HeroSummonAttackPct = "hero_summon.attack_pct", Companions, false;

    // Player against player (catalogue §2.7).
    /// All resistances in PvP.
    ResistancePvpAll = "resistance.pvp.all", Pvp, false;
    /// Dodge in PvP, in percent.
    DodgePvpPct = "dodge.pvp_pct", Pvp, false;
    /// Dodge against melee attacks in PvP (shell).
    DodgePvpMelee = "dodge.pvp.melee", Pvp, false;
    /// Dodge against ranged attacks in PvP (shell).
    DodgePvpRanged = "dodge.pvp.ranged", Pvp, false;
    /// Dodge against magic attacks in PvP (shell).
    DodgePvpMagic = "dodge.pvp.magic", Pvp, false;
}

//! When an effect counts: the closed list of conditions the damage pipeline filters by.
//!
//! An effect with a condition other than [`Condition::None`] never enters a sheet total: the sheet keeps it in its
//! conditional list (plan phase 4, "Provenance"). A condition that needs a number (a race, a card, an HP threshold,
//! a skill) reads it from the effect's [`Args`](crate::Args).
//!
//! Source: the owner's BCard catalogue §1 (the meanings), §3 (type-A kinds) and §4 (context-dependent BCards).

use crate::named::named;

named! {
    /// A condition on an effect.
    pub enum Condition {
        /// Always counts.
        None = "none",
        /// Melee attacks only.
        AttackMelee = "attack.melee",
        /// Ranged attacks only.
        AttackRanged = "attack.ranged",
        /// Magic attacks only.
        AttackMagic = "attack.magic",
        /// Fire attacks only.
        AttackFire = "attack.fire",
        /// Water attacks only.
        AttackWater = "attack.water",
        /// Light attacks only.
        AttackLight = "attack.light",
        /// Shadow attacks only.
        AttackShadow = "attack.shadow",
        /// Magic or ranged skills only.
        AttackMagicOrRangedSkill = "attack.magic_or_ranged_skill",
        /// Basic attacks only.
        AttackBasic = "attack.basic",
        /// Combo skills only.
        AttackCombo = "attack.combo",
        /// Attacks with the main weapon only.
        WeaponMain = "weapon.main",
        /// Attacks with the secondary weapon only.
        WeaponSecondary = "weapon.secondary",
        /// Against monsters (PvE).
        Pve = "pve",
        /// Against players (PvP).
        Pvp = "pvp",
        /// Against the race of the args (race × 10 + sub-race).
        TargetRace = "target.race",
        /// Against plants.
        TargetPlant = "target.plant",
        /// Against animals.
        TargetAnimal = "target.animal",
        /// Against monsters of the "enemy" race (shell).
        TargetEnemy = "target.enemy",
        /// Against undead.
        TargetUndead = "target.undead",
        /// Against small monsters.
        TargetSmallMonster = "target.small_monster",
        /// Against big monsters.
        TargetBigMonster = "target.big_monster",
        /// Against low-level plants.
        TargetLowLevelPlant = "target.low_level_plant",
        /// Against low-level animals.
        TargetLowLevelAnimal = "target.low_level_animal",
        /// Against low-level monsters.
        TargetLowLevelMonster = "target.low_level_monster",
        /// Against low-level spirits.
        TargetLowLevelSpirit = "target.low_level_spirit",
        /// Against low-level undead.
        TargetLowLevelUndead = "target.low_level_undead",
        /// Against Kovolts.
        TargetKovolt = "target.kovolt",
        /// Against Catsies.
        TargetCatsy = "target.catsy",
        /// Against angels.
        TargetAngel = "target.angel",
        /// Against demons.
        TargetDemon = "target.demon",
        /// Against high-level dragons.
        TargetHighLevelDragon = "target.high_level_dragon",
        /// Against monsters of the holder's level or higher.
        TargetLevelAtLeastOwn = "target.level_at_least_own",
        /// Against targets above the level of the args.
        TargetLevelAbove = "target.level_above",
        /// Against targets below the level of the args.
        TargetLevelBelow = "target.level_below",
        /// Against a target below the HP percent of the args.
        TargetHpBelow = "target.hp_below",
        /// Against a hidden target.
        TargetHidden = "target.hidden",
        /// Against a pierced target.
        TargetPierced = "target.pierced",
        /// Against a knocked-down target.
        TargetKnockedDown = "target.knocked_down",
        /// Against a target in its normal state.
        TargetNormal = "target.normal",
        /// Against players of the angel faction.
        FactionAngel = "faction.angel",
        /// Against players of the demon faction.
        FactionDemon = "faction.demon",
        /// From hiding.
        FromHiding = "from_hiding",
        /// From a hidden attacker.
        FromHidden = "from_hidden",
        /// From the Sun Wolf.
        FromSunWolf = "from_sun_wolf",
        /// From an attacker whose weapon is below the upgrade of the args.
        AttackerUpgradeBelow = "attacker.upgrade_below",
        /// While the holder's HP is below the percent of the args.
        HolderHpBelow = "holder.hp_below",
        /// While the card of the args is active on the holder.
        HolderHasCard = "holder.has_card",
        /// While the holder is hidden.
        HolderHidden = "holder.hidden",
        /// When the holder is a monster.
        HolderMonster = "holder.monster",
        /// When the holder is a player (not a partner).
        HolderPlayer = "holder.player",
        /// On every receiver but the caster of the effect.
        TargetNotCaster = "target.not_caster",
        /// While the holder has an absorbed spirit.
        HolderSpirit = "holder.spirit",
        /// While the holder has no absorbed spirit.
        HolderNoSpirit = "holder.no_spirit",
        /// With a shadow fairy.
        HolderShadowFairy = "holder.shadow_fairy",
        /// With High Heating or higher.
        HolderHighHeating = "holder.high_heating",
        /// While the Sun Wolf's HP is above the percent of the args.
        SunWolfHpAbove = "sun_wolf.hp_above",
        /// After a NosMate kill.
        AfterMateKill = "after_mate_kill",
        /// For the holder's NosMates.
        Mates = "mates",
        /// The skill of the args only.
        Skill = "skill",
        /// Ultimate skills only.
        SkillUltimate = "skill.ultimate",
        /// Gravitation skills only.
        SkillGravitation = "skill.gravitation",
        /// Anti-gravitation skills only.
        SkillAntiGravitation = "skill.anti_gravitation",
        /// With Fury or Frenzy.
        SkillFuryOrFrenzy = "skill.fury_or_frenzy",
        /// In the Act 8 areas.
        AreaAct8 = "area.act8",
        /// In the Act 9 areas.
        AreaAct9 = "area.act9",
        /// In the Act 10 areas.
        AreaAct10 = "area.act10",
        /// In the Land of Death.
        AreaLandOfDeath = "area.land_of_death",
        /// In the Sealed Vessels.
        AreaSealedVessels = "area.sealed_vessels",
        /// In Glacernon.
        AreaGlacernon = "area.glacernon",
        /// Against normal Glacernon monsters.
        AreaGlacernonNormal = "area.glacernon_normal",
        /// In the Celestial Lair, against low-level monsters.
        AreaCelestialLair = "area.celestial_lair",
        /// In the Celestial Spire Catacombs.
        AreaCatacombs = "area.catacombs",
        /// In Rainbow Battle.
        AreaRainbowBattle = "area.rainbow_battle",
        /// In the Team Arena.
        AreaTeamArena = "area.team_arena",
        /// In raids.
        AreaRaids = "area.raids",
        /// In the raid of the args.
        AreaRaid = "area.raid",
        /// In hardcore raids.
        AreaHardcoreRaids = "area.hardcore_raids",
        /// In the Nezarun raids.
        AreaNezarunRaids = "area.nezarun_raids",
        /// Scaled by bad effects on the holder.
        PerDebuffOnHolder = "per.debuff_on_holder",
        /// Scaled by good effects on the holder.
        PerBuffOnHolder = "per.buff_on_holder",
        /// Scaled by bad effects on the target.
        PerDebuffOnTarget = "per.debuff_on_target",
        /// Scaled by good effects on the target.
        PerBuffOnTarget = "per.buff_on_target",
        /// Scaled by the holder's missing HP.
        ByMissingHp = "by.missing_hp",
        /// Scaled by distance in cells.
        ByDistance = "by.distance",
        /// Stacks per attack, up to the args' maximum.
        PerAttack = "per.attack",
        /// Stacks per crit, up to the args' maximum.
        PerCrit = "per.crit",
        /// Scaled by the Dimensional Synchronisation level.
        PerSyncLevel = "per.sync_level",
        /// Scaled by the rage bar.
        ByRage = "by.rage",
        /// Scaled by heat points.
        ByHeat = "by.heat",
        /// Scaled by fuel spent.
        ByFuel = "by.fuel",
        /// Scaled by tokens spent or held.
        ByTokens = "by.tokens",
        /// Scaled by gravitation points.
        ByGrav = "by.grav",
    }
}

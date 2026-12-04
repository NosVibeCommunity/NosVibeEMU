//! States: what a holder can or cannot do while an effect lasts.
//!
//! Source: the owner's BCard catalogue §1 (kind `state`) and §4.1 (the `x2` state pairs: no loss and no recovery,
//! cannot die and cannot kill, invulnerable and harmless, hidden and sees hidden, element and resistance nullified).

use crate::named::named;

named! {
    /// A state flag. The sheet keeps them as a bit set; [`StateFlag::COUNT`] fits in 128 bits.
    pub enum StateFlag {
        /// No attack possible.
        CannotAttack = "cannot_attack",
        /// No melee attacks.
        CannotAttackMelee = "cannot_attack.melee",
        /// No ranged attacks.
        CannotAttackRanged = "cannot_attack.ranged",
        /// No magic attacks.
        CannotAttackMagic = "cannot_attack.magic",
        /// No attack for a number of seconds.
        CannotAttackTimed = "cannot_attack.timed",
        /// A missed non-magic attack also cancels the skill.
        AttackFailsOnMiss = "attack_fails_on_miss",
        /// Cannot dodge: non-magic hits always land.
        CannotDodge = "cannot_dodge",
        /// Non-magic attacks always crit.
        CritAlways = "crit.always",
        /// Never crits.
        CritNever = "crit.never",
        /// Every non-magic hit on the holder is a crit.
        CritAlwaysReceived = "crit.always_received",
        /// Never receives crits.
        CritNeverReceived = "crit.never_received",
        /// No close-range penalty for ranged attacks.
        RangePenaltyOff = "range_penalty.off",
        /// The close-range penalty applies again (presumed, catalogue §6.1).
        RangePenaltyOn = "range_penalty.on",
        /// The morale difference does not count for the holder.
        MoraleNoEffect = "morale.no_effect",
        /// The holder's attacks ignore the target's morale.
        MoraleIgnoreTarget = "morale.ignore_target",
        /// Casts fail.
        CastFails = "cast_fails",
        /// Cannot move.
        CannotMove = "cannot_move",
        /// Moves the wrong way.
        ConfusedMovement = "confused_movement",
        /// Speed at the maximum.
        MoveSpeedMax = "move.speed.max",
        /// Immune to one specific effect.
        ImmuneSpecial = "immune.special",
        /// Can fight players.
        PvpEnabled = "pvp_enabled",
        /// Not affected by cooldown-reducing buffs.
        CooldownUnaffected = "cooldown.unaffected",
        /// A monster group treats the holder as a friend.
        MonsterGroupFriendly = "monster_group_friendly",
        /// The holder's attack upgrade counts as 0.
        AttackLevelZero = "attack.level_zero",
        /// The holder's defence upgrade counts as 0.
        DefenceLevelZero = "defence.level_zero",
        /// Loses no HP.
        HpNoLoss = "hp.no_loss",
        /// Cannot recover HP.
        HpNoRecovery = "hp.no_recovery",
        /// Skills cost no MP.
        MpNoCost = "mp.no_cost",
        /// Cannot recover MP.
        MpNoRecovery = "mp.no_recovery",
        /// Loses neither HP nor MP.
        HpMpNoLoss = "hp_mp.no_loss",
        /// Recovers neither HP nor MP.
        HpMpNoRecovery = "hp_mp.no_recovery",
        /// Cannot use items.
        CannotUseItems = "cannot_use_items",
        /// Loses HP but cannot die.
        CannotDie = "cannot_die",
        /// The holder's attacks cannot kill.
        CannotKill = "cannot_kill",
        /// Never takes damage.
        Invulnerable = "invulnerable",
        /// Never deals damage.
        Harmless = "harmless",
        /// Hidden.
        Hidden = "hidden",
        /// Hidden, and stays so when attacked.
        HiddenPersistent = "hidden.persistent",
        /// Invisible except to enemies nearby.
        HiddenExceptNear = "hidden.except_near",
        /// Disappeared without a trace.
        HiddenVanish = "hidden.vanish",
        /// Hidden while carrying out an ambush.
        HiddenAmbush = "hidden.ambush",
        /// Sees hidden characters (monsters).
        SeesHidden = "sees_hidden",
        /// A monster applies effects without damage.
        MonsterNoDamage = "monster.no_damage",
        /// A monster deals direct damage.
        MonsterDirectDamage = "monster.direct_damage",
        /// Monsters on general maps notice the holder only when attacked.
        MonsterNoticeOnlyWhenAttacked = "monster.notice_only_when_attacked",
        /// Every element power nullified.
        ElementNullifyAll = "element.nullify.all",
        /// Fire element nullified.
        ElementNullifyFire = "element.nullify.fire",
        /// Water element nullified.
        ElementNullifyWater = "element.nullify.water",
        /// Light element nullified.
        ElementNullifyLight = "element.nullify.light",
        /// Shadow element nullified.
        ElementNullifyShadow = "element.nullify.shadow",
        /// Every resistance nullified.
        ResistanceNullifyAll = "resistance.nullify.all",
        /// Fire resistance nullified.
        ResistanceNullifyFire = "resistance.nullify.fire",
        /// Water resistance nullified.
        ResistanceNullifyWater = "resistance.nullify.water",
        /// Light resistance nullified.
        ResistanceNullifyLight = "resistance.nullify.light",
        /// Shadow resistance nullified.
        ResistanceNullifyShadow = "resistance.nullify.shadow",
        /// All control lost; others can free the holder.
        FrozenEternal = "frozen_eternal",
        /// Good effects up to a level cannot land, with a chance.
        CannotReceiveBuffs = "cannot_receive_buffs",
        /// Good effects up to a level cannot be used, with a chance.
        CannotUseBuffs = "cannot_use_buffs",
        /// Only basic attacks.
        BasicAttackOnly = "basic_attack_only",
        /// Buff skills give extra effects.
        Enlightenment = "enlightenment",
        /// Full Moon skills usable.
        UnlockFullMoonSkills = "unlock.full_moon_skills",
        /// Lotus Flower skills usable.
        UnlockLotusSkills = "unlock.lotus_skills",
        /// Ultimate skills usable.
        UnlockUltimateSkills = "unlock.ultimate_skills",
        /// A skill usable only with a card active.
        SkillRequiresCard = "skill.requires_card",
        /// Heat-increasing skills unusable.
        SkillNoHeatSkills = "skill.no_heat_skills",
        /// A skill castable only with tokens.
        SkillRequiresTokens = "skill.requires_tokens",
        /// Gravitation skills unusable.
        SkillsLockedGravitation = "skills_locked.gravitation",
        /// Anti-gravitation skills unusable.
        SkillsLockedAntiGravitation = "skills_locked.anti_gravitation",
        /// Token enhancement mode on.
        TokenMode = "token_mode",
        /// The holder's armour is pierced.
        ArmourPierced = "armour_pierced",
        /// The holder's armour is thoroughly pierced.
        ArmourPiercedThorough = "armour_pierced.thorough",
        /// Dies when moving, attacking or casting.
        DiesOnAction = "dies_on_action",
        /// No experience of any kind.
        NoXp = "no_xp",
        /// Attacks use the shadow element.
        AttackElementShadow = "attack_element.shadow",
        /// Attacks use the light element.
        AttackElementLight = "attack_element.light",
    }
}

//! What procs and specials do, and when triggers fire.
//!
//! Actions carry no numbers: an effect's numbers are its [`Args`](crate::Args), typed by the decode row (amount,
//! chance, card, skill, monster, ...). Phase 5 runs the actions.
//!
//! Source: the owner's BCard catalogue §1 (kinds `proc` and `special`) and §6.3 (the generic actions and the short
//! list of mechanics with their own code).

use core::fmt;

use crate::bucket::Bucket;
use crate::named::named;

named! {
    /// An event that fires a triggered effect.
    pub enum TriggerEvent {
        /// The holder's hit lands on a target.
        Attack = "attack",
        /// The holder is hit.
        Defend = "defend",
        /// The holder uses a basic attack.
        BasicAttack = "basic_attack",
        /// The holder uses an attack skill.
        AttackSkill = "attack_skill",
        /// The holder casts a skill.
        Cast = "cast",
        /// The holder's cast is interrupted.
        CastInterrupted = "cast_interrupted",
        /// The holder spends MP on a skill.
        MpSpent = "mp_spent",
        /// The holder's MP reaches 0.
        MpZero = "mp_zero",
        /// Another character hits the holder with a skill.
        SkillHitTaken = "skill_hit_taken",
        /// The holder takes a crit.
        CritTaken = "crit_taken",
        /// The holder dodges.
        Dodge = "dodge",
        /// The holder blocks.
        Block = "block",
        /// The holder receives a bad effect.
        DebuffReceived = "debuff_received",
        /// A shadow skill hits the holder.
        HitByShadow = "hit_by_shadow",
        /// The holder finishes an ambush attack.
        AfterAmbush = "after_ambush",
        /// The holder finishes a snipe.
        AfterSnipe = "after_snipe",
        /// The holder kills.
        Kill = "kill",
        /// The holder dies.
        Death = "death",
        /// A player kills the holder.
        KilledByPlayer = "killed_by_player",
        /// One of the holder's NosMates dies.
        MateDeath = "mate_death",
        /// All the holder's NosMates are down.
        AllMatesDown = "all_mates_down",
        /// A monster's first attack (`card_effects` slot 1).
        FirstAttack = "first_attack",
        /// A monster's mode starts (`mode_effects`).
        ModeStart = "mode_start",
        /// The item is put on.
        Equip = "equip",
    }
}

named! {
    /// Who an action lands on.
    pub enum Party {
        /// The holder of the effect.
        Holder = "holder",
        /// The other side of the hit: the target on attack, the attacker on defence.
        Opponent = "opponent",
        /// The target and the holder.
        OpponentAndHolder = "opponent_and_holder",
        /// Whoever cast the effect.
        Caster = "caster",
        /// Allies around the holder.
        Allies = "allies",
        /// Enemies around the holder.
        Enemies = "enemies",
        /// Everyone around the caster (cast type 3).
        Around = "around",
        /// The holder's NosMates.
        Mates = "mates",
        /// The holder's owner (a NosMate's).
        Owner = "owner",
        /// Whoever killed the holder.
        Killer = "killer",
    }
}

named! {
    /// A pool an action restores or drains.
    pub enum Pool {
        /// HP.
        Hp = "hp",
        /// MP.
        Mp = "mp",
    }
}

named! {
    /// What a restore or damage amount is measured against.
    pub enum Basis {
        /// The amount itself.
        Flat = "flat",
        /// Percent of the maximum.
        PctMax = "pct_max",
        /// Percent of what is missing.
        PctMissing = "pct_missing",
        /// Percent of the current value.
        PctCurrent = "pct_current",
        /// Percent of the damage of the hit.
        PctOfDamage = "pct_of_damage",
        /// Percent of the MP spent.
        PctOfMpSpent = "pct_of_mp_spent",
        /// Percent of the caster's maximum.
        PctCasterMax = "pct_caster_max",
        /// Per bad effect on the holder.
        PerDebuff = "per_debuff",
        /// Per good effect.
        PerBuff = "per_buff",
    }
}

named! {
    /// Effects a cleanse removes.
    pub enum Cleanse {
        /// Good effects up to a level.
        Good = "good",
        /// Bad effects up to a level.
        Bad = "bad",
        /// Effects of a card group up to a level.
        Group = "group",
        /// The poison and disease category up to a level.
        Category = "category",
        /// One random bad effect up to a level.
        RandomBad = "random_bad",
        /// Every good effect.
        AllGood = "all_good",
    }
}

named! {
    /// A forced movement.
    pub enum Movement {
        /// Push the target back.
        PushBack = "push_back",
        /// Push the target, with a chance.
        Push = "push",
        /// Pull enemies to the caster.
        Pull = "pull",
        /// Pull enemies around the target together.
        PullToTarget = "pull_to_target",
        /// Charge to a target.
        Rush = "rush",
        /// Jump back, with a chance.
        JumpBack = "jump_back",
        /// Teleport within a radius.
        TeleportRadius = "teleport_radius",
        /// Teleport to a random place.
        TeleportRandom = "teleport_random",
        /// Teleport to the selected place.
        TeleportToCursor = "teleport_to_cursor",
        /// Teleport forward.
        BlinkForward = "blink_forward",
        /// Teleport with group members to the saved place.
        GroupTeleport = "group_teleport",
        /// Jump onto everything within a radius.
        JumpOnto = "jump_onto",
        /// Swap places with the target.
        SwapPlaces = "swap_places",
        /// The target runs away from the caster.
        Flee = "flee",
    }
}

named! {
    /// A resource bar of a specialist or skill set.
    pub enum Bar {
        /// Rage.
        Rage = "rage",
        /// Heat points.
        Heat = "heat",
        /// Fuel.
        Fuel = "fuel",
        /// Tokens.
        Tokens = "tokens",
        /// The token gauge.
        TokenGauge = "token_gauge",
        /// Gravitation points.
        Grav = "grav",
        /// Anti-gravitation points.
        AntiGrav = "anti_grav",
        /// Sharpness.
        Sharpness = "sharpness",
        /// Holy energy.
        Holy = "holy",
        /// Ultimate points.
        Ultimate = "ultimate",
        /// Specialist points.
        SpPoints = "sp_points",
    }
}

named! {
    /// What a summon brings.
    pub enum Summon {
        /// Monsters.
        Monster = "monster",
        /// Two of the monster of the args at once.
        Two = "two",
        /// Monsters that vanish after a time.
        Timed = "timed",
        /// A ghost with MP.
        Ghost = "ghost",
        /// NPCs.
        Npc = "npc",
        /// A training dummy.
        TrainingDummy = "training_dummy",
        /// Monsters at the target place.
        AtLocation = "at_location",
        /// A summoning jump.
        Jump = "jump",
        /// Dark clones.
        DarkClones = "dark_clones",
        /// A thorn bush in view.
        ThornBush = "thorn_bush",
        /// A squad.
        Squad = "squad",
    }
}

named! {
    /// An extra hit after the holder's hit.
    pub enum ExtraHit {
        /// A dragon hits for a percent of the damage.
        Dragon = "dragon",
        /// The fire dragon.
        FireDragon = "fire_dragon",
        /// The ice dragon.
        IceDragon = "ice_dragon",
        /// The moonlight dragon.
        MoonDragon = "moon_dragon",
        /// The light dragon.
        LightDragon = "light_dragon",
        /// A summoned hero.
        Hero = "hero",
        /// A shadow clone attacks again.
        ShadowClone = "shadow_clone",
        /// A second basic hit.
        SecondBasic = "second_basic",
        /// A magic arrow.
        MagicArrow = "magic_arrow",
        /// A splash hitting everything within extra cells.
        Splash = "splash",
        /// An explosion.
        Explosion = "explosion",
    }
}

named! {
    /// How damage is reflected.
    pub enum Reflect {
        /// A percent of the damage, the holder still takes it.
        Pct = "pct",
        /// Up to an amount, the holder takes nothing.
        MaxNoDamage = "max_no_damage",
        /// Up to an amount, the holder still takes it.
        Max = "max",
        /// A percent of a crit taken.
        CritPct = "crit_pct",
    }
}

named! {
    /// A carved rune's power (rune configs, catalogue §1 types 105–106 and 116–117).
    pub enum RunePower {
        /// Apocalypse.
        Apocalypse = "apocalypse",
        /// Reflection.
        Reflection = "reflection",
        /// Wolf.
        Wolf = "wolf",
        /// Knockback (PvP).
        Knockback = "knockback",
        /// Explosion.
        Explosion = "explosion",
        /// Agility.
        Agility = "agility",
        /// Lightning.
        Lightning = "lightning",
        /// Curse.
        Curse = "curse",
        /// Bear.
        Bear = "bear",
        /// Frost.
        Frost = "frost",
        /// Cleansing armour.
        CleansingArmour = "cleansing_armour",
        /// Regeneration.
        Regeneration = "regeneration",
        /// Flame.
        Flame = "flame",
        /// Purity.
        Purity = "purity",
        /// Resistance.
        Resistance = "resistance",
        /// Blood.
        Blood = "blood",
        /// Conversion.
        Conversion = "conversion",
        /// Unyielding.
        Unyielding = "unyielding",
        /// Instinct.
        Instinct = "instinct",
        /// Healing.
        Healing = "healing",
    }
}

named! {
    /// A bad effect a weapon shell inflicts; its card is server data (`upgrades/shells.toml`), not the decoder's.
    pub enum ShellDebuff {
        /// Minor bleeding.
        MinorBleeding = "minor_bleeding",
        /// Bleeding.
        Bleeding = "bleeding",
        /// Heavy bleeding.
        HeavyBleeding = "heavy_bleeding",
        /// Blackout.
        Blackout = "blackout",
        /// Freeze.
        Freeze = "freeze",
        /// Deadly blackout.
        DeadlyBlackout = "deadly_blackout",
    }
}

named! {
    /// Monster AI hooks: run by Phase 5's AI, not the effect engine (catalogue §6.3).
    pub enum MonsterHook {
        /// Drop the preferred target, with a chance.
        DropTarget = "drop_target",
        /// Draw the enemy's attention.
        Taunt = "taunt",
        /// Nearby enemies focus on the holder.
        TauntArea = "taunt_area",
        /// Change the attack range.
        RangeChange = "range_change",
        /// Change mode, with a chance.
        ModeChange = "mode_change",
        /// Drop items whenever attacked.
        DropOnHit = "drop_on_hit",
        /// Turn monsters into other monsters.
        TransformMonsters = "transform_monsters",
        /// Summons attack.
        SummonsAttack = "summons_attack",
        /// The Beast King picked the target for his bite.
        BeastKingTarget = "beast_king_target",
    }
}

named! {
    /// Boss scripts: Phase 10's raid scripting (catalogue §6.3).
    pub enum BossScript {
        /// Everyone standing takes up to 99 % damage.
        Snowstorm = "snowstorm",
        /// Everyone lying takes up to 99 % damage.
        Earthquake = "earthquake",
        /// Players further than a distance take damage.
        DistanceDamage = "distance_damage",
        /// Players on marked lanes take damage.
        LaneDamage = "lane_damage",
        /// Dragons fly along lanes.
        DragonLanes = "dragon_lanes",
        /// Everyone within a radius takes a percent of damage.
        AreaPctDamage = "area_pct_damage",
        /// Damage at a marked place.
        LocationDamage = "location_damage",
        /// "Death awaits!"
        Punishment = "punishment",
        /// Attacks reflected onto allies.
        BelialReflect = "belial_reflect",
    }
}

named! {
    /// Mechanics with their own code (catalogue §6.3, "what is left"), and the few effects of systems outside combat
    /// that do something rather than add a stat.
    pub enum SpecialId {
        /// Absorbs damage up to a percent of max HP, then the buff ends.
        AbsorbPool = "absorb_pool",
        /// Absorbs an amount of damage, then the buff ends.
        MagicArmourPool = "magic_armour_pool",
        /// Food's extra HP pool.
        FoodPool = "food_pool",
        /// Food's extra MP pool.
        FoodPoolMp = "food_pool.mp",
        /// Part of the damage is taken from MP.
        ManaShield = "mana_shield",
        /// Damage shared with the sacrificing caster.
        SacrificeShare = "sacrifice.share",
        /// Damage transferred from the partner.
        SacrificeShareMore = "sacrifice.share_more",
        /// Sacrifice: a card and a link between caster and target.
        SacrificeLink = "sacrifice.link",
        /// A player turned into a monster.
        Morph = "morph",
        /// The Flame Druid's bear form.
        BearForm = "bear_form",
        /// Dragon or Haetae stance.
        Stance = "stance",
        /// The moon mark: next damage changed, the mark consumed.
        MarkOfTheMoon = "mark_of_the_moon",
        /// The full-moon mark.
        MarkOfTheFullMoon = "mark_of_the_full_moon",
        /// Bound by moonlight.
        BoundByFullMoon = "bound_by_full_moon",
        /// The Sun Wolf extends a debuff.
        SunWolfExtendDebuff = "sun_wolf.extend_debuff",
        /// Additional HP from the Sun Wolf's HP.
        SunWolfShield = "sun_wolf.shield",
        /// The Sun Wolf returns.
        SunWolfResurrect = "sun_wolf.resurrect",
        /// The falcon follows the target.
        FalconFollow = "falcon.follow",
        /// The falcon hits the lowest-HP enemy.
        FalconLowestHp = "falcon.lowest_hp",
        /// A bomb, detonated by recasting.
        Bomb = "bomb",
        /// Fire mines.
        FireMines = "fire_mines",
        /// A card produced after a number of uses.
        StageCard = "stage_card",
        /// A follow-up skill unlocked.
        FollowUpSkill = "follow_up_skill",
        /// Attack every enemy in view.
        AttackAllInView = "attack_all_in_view",
        /// The number of meteorites.
        MeteorCount = "meteor_count",
        /// Return to Miniland and heal.
        ReturnToMiniland = "return_to_miniland",
        /// The Volcano's fiery skills.
        VolcanoFireSkills = "volcano.fire_skills",
        /// The lower the caster's HP, the stronger the effect.
        LifeAndDeath = "life_and_death",
        /// Summon monsters by the quest's rules.
        QuestSummon = "quest_summon",
        /// Speaks gibberish.
        Gibberish = "gibberish",
        /// A Bone Drake and Dragon Vitality.
        BoneDrake = "bone_drake",
        /// Points stored and added to the next attack.
        Charge = "charge",
        /// An incoming attack becomes the holder's charge.
        AbsorbAsCharge = "absorb_as_charge",
        /// Stored damage added to the next skill.
        StoredDamageNextSkill = "stored_damage.next_skill",
        /// A percent of this skill's damage stored.
        StoreSkillDamage = "stored_damage.store",
        /// Damage taken stored and lost on expiry.
        StoredDamageOnExpiry = "stored_damage.on_expiry",
        /// Damage dealt stored and lost on expiry.
        StoredDealtOnExpiry = "stored_damage.dealt_on_expiry",
        /// Interrupts casting.
        InterruptCast = "interrupt_cast",
        /// Capture a monster as a pet.
        CapturePet = "capture_pet",
        /// Tame pets.
        TamePet = "tame_pet",
        /// The sheep minigame skill.
        MinigameSheep = "minigame.sheep",
        /// The acorn minigame skill.
        MinigameAcorn = "minigame.acorn",
        /// Teleport to the saved fishing spot.
        TeleportFishingSpot = "teleport_fishing_spot",
        /// Team Arena: flinch from blocks.
        ArenaFlinch = "arena.flinch",
        /// Arena spectator camera.
        ArenaCamera = "arena.camera",
        /// The card ends when the holder is damaged.
        EndsOnDamage = "ends.on_damage",
        /// A card ends after a number of hits taken.
        EndsAfterHits = "ends.after_hits",
        /// A card ends after an amount of damage taken.
        EndsAfterDamage = "ends.after_damage",
        /// The card ends after a number of hits from players.
        EndsAfterPlayerHits = "ends.after_player_hits",
        /// A card is removed after a number of attacks.
        EndsAfterAttacks = "ends.after_attacks",
        /// Blocks the next bad effects, counted.
        BlockDebuffs = "block_debuffs",
        /// Skills usable without cooldown, counted.
        FreeCasts = "free_casts",
        /// Dodge the next attacks, counted.
        DodgeNext = "dodge_next",
        /// The holder's next attacks hit, counted (never dodged).
        HitNext = "hit_next",
        /// The duration shrinks each time a daze triggers.
        DurationOnDaze = "duration_on_daze",
        /// Speed changes per tick up to a limit.
        SpeedRamp = "speed_ramp",
        /// Applies only to enemies with good effects above a level.
        TargetEffectLevel = "target_effect_level",
        /// Applies only to enemies with bad effects above a level.
        TargetDebuffLevel = "target_debuff_level",
        /// Reveal hidden enemies.
        RevealHidden = "reveal_hidden",
        /// Items given every few hours.
        ItemGift = "item_gift",
        /// Food fullness.
        Fullness = "fullness",
        /// Food fullness, random.
        FullnessRandom = "fullness_random",
        /// "Reduces the skills of all your opponents."
        HolyBreath = "holy_breath",
        /// Transforms the target.
        TransformTarget = "transform_target",
        /// Consume fuel to heal.
        FuelHeal = "fuel.heal",
        /// Fuel from max MP.
        FuelFromMaxMp = "fuel.from_max_mp",
        /// Heal by the rage bar.
        RageHeal = "rage.heal",
        /// HP-restoring effects become damage, with a chance.
        HealToDamage = "heal_to_damage",
        /// Enemy damage becomes healing, with a chance.
        DamageToHeal = "damage_to_heal",
        /// A block is ignored, with a chance.
        IgnoreBlock = "ignore_block",
        /// NosMates' attack raised after a kill.
        MatesAttack = "mates.attack",
        /// NosMates' defences raised after a kill.
        MatesDefence = "mates.defence",
        /// A buff grows when the holder evades.
        EvadeBuff = "evade_buff",
        /// Fish size changed, with a chance.
        FishSize = "fish_size",
        /// MP protected in PvP (shell).
        ProtectMp = "protect_mp",
    }
}

/// What a proc does. The numbers it needs are the effect's [`Args`](crate::Args).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// Apply the card of the args.
    ApplyCard(Party),
    /// Apply the card of the args to the opponent with a chance of the holder's HP share × the factor of the args: its
    /// current HP (`pct_current`) or its missing HP (`pct_missing`), in percent of its maximum. The proc's own chance
    /// is 100; this action rolls its own.
    ApplyCardByHp(Basis),
    /// Remove the card of the args.
    RemoveCard(Party),
    /// Remove effects (up to the level of the args).
    Cleanse(Cleanse, Party),
    /// This hit's bucket changes by the amount of the args.
    ModifyHit(Bucket),
    /// Restore (positive amount) or take (negative) HP or MP.
    Restore(Pool, Basis, Party),
    /// Take HP or MP from the opponent and give it to the holder.
    Drain(Pool, Basis),
    /// Turn one pool into the other.
    Convert(Pool, Pool),
    /// Deal damage.
    Damage(Basis, Party),
    /// Reflect damage to the attacker.
    Reflect(Reflect),
    /// An extra hit.
    ExtraHit(ExtraHit),
    /// Summon what the args name.
    Summon(Summon),
    /// A forced movement.
    Move(Movement),
    /// Change a resource bar.
    Resource(Bar),
    /// Reset a cooldown (the skill of the args, or the skill just used).
    ResetCooldown(Party),
    /// Raise the opponent's cooldowns.
    DelayCooldown,
    /// Cast the skill of the args.
    CastSkill,
    /// End the target's transformation.
    AbortTransformation,
    /// Steal good effects and give them to allies.
    StealBuffs,
    /// A carved rune's power.
    RunePower(RunePower),
    /// A shell's bad effect on the target.
    ShellDebuff(ShellDebuff),
    /// A mechanic with its own code.
    Special(SpecialId),
    /// A monster AI hook (Phase 5).
    MonsterHook(MonsterHook),
    /// A boss script (Phase 10).
    BossScript(BossScript),
}

impl fmt::Display for Action {
    /// `apply_card(opponent)`, `modify_hit(dmg.base.soft)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ApplyCard(party) => write!(f, "apply_card({party})"),
            Self::ApplyCardByHp(basis) => write!(f, "apply_card_by_hp({basis})"),
            Self::RemoveCard(party) => write!(f, "remove_card({party})"),
            Self::Cleanse(which, party) => write!(f, "cleanse({which}, {party})"),
            Self::ModifyHit(bucket) => write!(f, "modify_hit({bucket})"),
            Self::Restore(pool, basis, party) => write!(f, "restore({pool}, {basis}, {party})"),
            Self::Drain(pool, basis) => write!(f, "drain({pool}, {basis})"),
            Self::Convert(from, to) => write!(f, "convert({from}, {to})"),
            Self::Damage(basis, party) => write!(f, "damage({basis}, {party})"),
            Self::Reflect(how) => write!(f, "reflect({how})"),
            Self::ExtraHit(hit) => write!(f, "extra_hit({hit})"),
            Self::Summon(what) => write!(f, "summon({what})"),
            Self::Move(how) => write!(f, "move({how})"),
            Self::Resource(bar) => write!(f, "resource({bar})"),
            Self::ResetCooldown(party) => write!(f, "reset_cooldown({party})"),
            Self::DelayCooldown => f.write_str("delay_cooldown"),
            Self::CastSkill => f.write_str("cast_skill"),
            Self::AbortTransformation => f.write_str("abort_transformation"),
            Self::StealBuffs => f.write_str("steal_buffs"),
            Self::RunePower(power) => write!(f, "rune_power({power})"),
            Self::ShellDebuff(debuff) => write!(f, "shell_debuff({debuff})"),
            Self::Special(special) => write!(f, "special({special})"),
            Self::MonsterHook(hook) => write!(f, "monster_hook({hook})"),
            Self::BossScript(script) => write!(f, "boss_script({script})"),
        }
    }
}

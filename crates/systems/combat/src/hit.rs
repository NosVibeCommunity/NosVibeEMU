//! One hit, and the two HP paths (`docs/spec/combat/hits.md`).
//!
//! - [`strike`]: the hit context built from the world (`hits.md` §1) and one run of `rules::combat::hit` with the
//!   shard's generator; traced into a [`Recorded`] only when asked.
//! - [`take_hp`] and [`after_damage`]: the damage path (`hits.md` §2). The HP falls, a monster's attacker record
//!   keeps the damage (`hits.md` §5), `Damaged` is raised; then a player is told its `stat`, and at 0 HP the entity
//!   dies ([`crate::death`]). The two halves let a hit send its `su` between them, so the map sees the hit before the
//!   death.
//! - [`heal`]: the heal path (`hits.md` §3): HP and MP given, clamped to the maxima, nothing for the dead.

use crate::skills::{MAX_UPGRADES, Upgrades};
use crate::{Reads, death, regen};
use content::{AttackKind, Element, SkillAttack, SkillDef};
use effects::Effect;
use game_api::{Ctx, Entity, Event, MonsterKey, PlayerKey, Rng};
use ids::SkillVnum;
use packets::world::Vitals;
use rules::combat::{
    Attack, Defence, Fighter, FighterKind, HitContext, HitOutcome, Off, Race, Range, Recorded, SeededRolls, SkillUse,
};
use rules::stats::MonsterSheet;

/// The most effects a skill brings to its hit: five slots of at most two effects each (`content::SKILL_EFFECTS`).
pub const MAX_SKILL_EFFECTS: usize = 10;

/// The most effects a cast brings to its hit: its skill's and each learned upgrade's ([`MAX_SKILL_EFFECTS`] each, at
/// most [`MAX_UPGRADES`] upgrades). Every one fits, so none is dropped (PR #18 F1).
pub const MAX_CAST_EFFECTS: usize = MAX_SKILL_EFFECTS * (1 + MAX_UPGRADES);

/// What a hit is made with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weapon {
    /// A skill.
    Skill(SkillVnum),
    /// A partner card's skill at its rank: its effects' amounts scaled (D123, `companions.toml` `[partner_cards]
    /// ranks`), rounded down, its ranked buffs at the rank ([`content::Companions::ranked_card`]).
    Ranked(SkillVnum, Ranked),
    /// A monster's basic attack (its sheet's kind and element).
    Basic,
}

/// A partner card skill's rank (1 to 7) and the scale of its effects' amounts at it (D123).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ranked {
    /// The rank.
    pub rank: u8,
    /// Its amounts' scale.
    pub scale: content::Decimal,
}

impl Weapon {
    /// The rank of a ranked skill.
    #[must_use]
    pub const fn ranked(self) -> Option<Ranked> {
        match self {
            Self::Ranked(_, ranked) => Some(ranked),
            Self::Skill(_) | Self::Basic => None,
        }
    }
}

/// How a hit's rolls are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Draw {
    /// From the shard's generator, which moves on (a hit in play).
    Shard,
    /// From a copy of the shard's generator, which stays where it was (`combat.explain`'s `seeded`).
    Copy,
    /// Forced (`combat.explain`).
    Forced(rules::combat::Forced),
}

/// A hit that ran: its outcome, and its breakdown when traced.
#[derive(Debug)]
pub struct Struck {
    /// What the pipeline gave.
    pub outcome: HitOutcome,
    /// Its breakdown, when traced.
    pub trace: Option<Recorded>,
}

/// One hit of `attacker` on `target` with `weapon`: the context from the world and the version, then
/// `rules::combat::hit`. Nothing in the world changes but the generator. `None` when a side is gone, stands on no map,
/// or is not a fighter (an NPC, a ground item), or the skill or a monster's kind is not in the version.
///
/// Source: plan D91 (the context is built by the combat system, the rules never touch the world); `hits.md` §1 for
/// each field.
pub fn strike(
    ctx: &mut Ctx<'_>,
    attacker: Entity,
    target: Entity,
    weapon: Weapon,
    draw: Draw,
    traced: bool,
) -> Option<Struck> {
    let attacker_sheet = monster_sheet(ctx, attacker);
    let target_sheet = monster_sheet(ctx, target);
    // A copy of the generator: the context borrows the world; the copy goes back once the hit ran.
    let mut rng = Rng::from_state(ctx.rng().state());
    let view = ctx.view::<Reads>();
    let (skill, scale) = match weapon {
        Weapon::Skill(skill) => (Some(view.skill(skill)?), None),
        Weapon::Ranked(skill, ranked) => (Some(view.skill(skill)?), Some(ranked.scale)),
        Weapon::Basic => (None, None),
    };
    let mut buffer = [None::<Effect>; MAX_CAST_EFFECTS];
    let mut count = 0;
    // A player's learned upgrades of the skill change its effects and element (council P7A N5).
    let upgrades = skill
        .map(|def| Upgrades::of_caster(ctx, attacker, def.id))
        .unwrap_or_default();
    for effect in skill
        .iter()
        .flat_map(|&def| upgrades.slots(def).flat_map(|slot| slot.decoded.effects()))
    {
        if let Some(cell) = buffer.get_mut(count) {
            *cell = Some(scale.map_or(*effect, |scale| scaled(*effect, scale)));
            count += 1;
        }
    }
    let first = buffer.first().copied().flatten();
    let effects = first.map(|first| buffer.map(|effect| effect.unwrap_or(first)));
    let effects: &[Effect] = effects.as_ref().map_or(&[], |all| all.get(..count).unwrap_or_default());

    let world = ctx.world();
    let a = fighter(world, attacker, attacker_sheet.as_ref(), skill)?;
    let t = fighter(world, target, target_sheet.as_ref(), None)?;
    let (from, to) = (cell_of(world, attacker)?, cell_of(world, target)?);
    let (kind, element) = match (skill, attacker) {
        (Some(def), _) => (attack_kind(def, a.kind_of_main), upgrades.element(def)),
        // A companion's basic attack: its one attack's kind and its element (a transformed partner's card's).
        (None, Entity::Mate(_)) => (a.kind_of_main, a.fighter.element),
        (None, _) => (
            attacker_sheet
                .and_then(|sheet| sheet.attack)
                .unwrap_or(AttackKind::Melee),
            attacker_sheet.map_or(Element::Neutral, |sheet| sheet.element),
        ),
    };
    let context = HitContext {
        attacker: a.fighter,
        target: t.fighter,
        skill: SkillUse {
            skill: skill.map(|def| def.id),
            kind,
            element,
            basic: skill.is_none_or(|def| def.cast_id == 0),
            combo: false,
            secondary: skill.is_some_and(|def| def.secondary_weapon),
            effects,
        },
        distance: u16::try_from(rules::position::octile_distance(from, to)).unwrap_or(u16::MAX),
    };
    let formula = view.formula();
    let mut recorded = traced.then(Recorded::new);
    let trace: &mut dyn rules::combat::Trace = match recorded.as_mut() {
        Some(trace) => trace,
        None => &mut Off,
    };
    let outcome = match draw {
        Draw::Forced(mut forced) => rules::combat::hit(&context, formula, &mut forced, trace),
        Draw::Shard | Draw::Copy => {
            let mut rolls = SeededRolls::new(|bound| rng.below(bound));
            rules::combat::hit(&context, formula, &mut rolls, trace)
        }
    };
    if draw == Draw::Shard {
        *ctx.rng() = rng;
    }
    Some(Struck {
        outcome,
        trace: recorded,
    })
}

/// An effect with its amounts × `scale`, rounded down (a ranked partner skill's, D123): a stat's or damage bucket's
/// value and the `Amount` arguments; chances, cards and the rest as they are.
///
/// Source: reference server, a partner skill's BCards scaled by its rank (the amounts only).
#[must_use]
pub fn scaled(mut effect: Effect, scale: content::Decimal) -> Effect {
    let times = |value: effects::Value| match value {
        effects::Value::Flat(v) => effects::Value::Flat(times(scale, v)),
        effects::Value::PerLevel(v) => effects::Value::PerLevel(times(scale, v)),
        other @ effects::Value::LevelDiv(_) => other,
    };
    match &mut effect.what {
        effects::EffectKind::Stat { value, .. } | effects::EffectKind::Damage { value, .. } => *value = times(*value),
        _ => {}
    }
    for arg in [&mut effect.args.first, &mut effect.args.second] {
        if let effects::Arg::Amount(value) = *arg {
            *arg = effects::Arg::Amount(times(value));
        }
    }
    effect
}

fn times(scale: content::Decimal, value: i32) -> i32 {
    i32::try_from(scale.times(i64::from(value))).unwrap_or(if value < 0 { i32::MIN } else { i32::MAX })
}

/// The shared sheet of a monster side (a copy: the sheets live in the world, which the hit context borrows).
fn monster_sheet(ctx: &mut Ctx<'_>, entity: Entity) -> Option<MonsterSheet> {
    let Entity::Monster(key) = entity else {
        return None;
    };
    let vnum = ctx.monster(key)?.vnum;
    ctx.monster_sheet::<Reads>(vnum).copied()
}

/// A side of the context, and the kind of its main attack (a player's skill of kind "other", "charge" or "dash" hits
/// as its main attack does).
struct Side<'w> {
    fighter: Fighter<'w>,
    kind_of_main: AttackKind,
}

/// The fighter of `entity`: a player from its sheet (its main attack, or the secondary for a skill of the secondary
/// weapon), a monster from its kind's shared sheet, a companion from its own sheet and record (D120: its one attack,
/// its level as its morale's, its HP the record's). `None` for anything else, or one that is gone (a mate without a
/// sheet yet).
fn fighter<'w>(
    world: &'w game_api::World,
    entity: Entity,
    sheet: Option<&MonsterSheet>,
    skill: Option<&SkillDef>,
) -> Option<Side<'w>> {
    match entity {
        Entity::Player(key) => {
            let p = world.player(key)?;
            let stats = &p.stats.sheet;
            let secondary = skill.is_some_and(|def| def.secondary_weapon);
            let profile = if secondary { stats.secondary() } else { stats.main() };
            let hp = i32::try_from(p.hp).unwrap_or(i32::MAX);
            let mut fighter = Fighter::player(stats, profile, hp);
            fighter.weapon = Some(u8::from(secondary));
            // D115: a transformed player's bar, for the `by.<bar>` conditions.
            fighter.bar = p.specialist.as_deref().map(|t| t.bar);
            if let Some(effects) = p.effects.as_deref() {
                (fighter.buffs, fighter.debuffs) = effects.counts();
            }
            Some(Side {
                fighter,
                kind_of_main: profile.kind,
            })
        }
        Entity::Monster(key) => {
            let m = world.monster(key)?;
            let sheet = sheet?;
            let kind = sheet.attack.unwrap_or(AttackKind::Melee);
            let mut fighter = monster_fighter(sheet, m.hp);
            if let Some(effects) = world.effects(entity) {
                with_buffs(&mut fighter, effects, kind);
            }
            Some(Side {
                fighter,
                kind_of_main: kind,
            })
        }
        Entity::Mate(key) => {
            let (mate, record) = world.mate_record(key)?;
            let sheet = mate.sheet.as_deref()?;
            let hp = i32::try_from(record.hp).unwrap_or(i32::MAX);
            let mut fighter = Fighter::mate(sheet, record.level, hp);
            if let Some(effects) = mate.effects.as_deref() {
                (fighter.buffs, fighter.debuffs) = effects.counts();
            }
            Some(Side {
                fighter,
                kind_of_main: sheet.main().kind,
            })
        }
        Entity::Npc(_) | Entity::Ground(_) => None,
    }
}

/// A monster's fighter from its kind's sheet: its level, race, element, attack and defence numbers and its HP. Its
/// defence counts as its armour too (it wears none: the lab's default, `damage.md` §2). Its buffs join through
/// [`with_buffs`]; its definition's own effects are not a layer yet (`hits.md` question 2).
#[must_use]
pub fn monster_fighter(sheet: &MonsterSheet, hp: u32) -> Fighter<'static> {
    let r = sheet.resistances;
    Fighter {
        kind: FighterKind::Monster,
        level: sheet.level,
        race: Some(Race {
            race: sheet.race.race,
            sub: sheet.race.sub,
        }),
        boss: false,
        element: sheet.element,
        element_rate: i32::from(sheet.element_rate),
        attack: Attack {
            own: Range {
                min: sheet.damage[0],
                max: sheet.damage[1],
            },
            weapon: None,
            upgrade: sheet.attack_upgrade,
            hit: sheet.hit_rate,
            crit_chance: sheet.crit_chance,
            crit_damage: sheet.crit_damage,
        },
        defence: Defence {
            total: sheet.defence,
            armour: sheet.defence,
            upgrade: sheet.defence_upgrade,
            dodge: [sheet.dodge, sheet.dodge],
            resistances: [r.fire, r.water, r.light, r.dark].map(i32::from),
        },
        hp: i32::try_from(hp).unwrap_or(i32::MAX),
        hp_max: i32::try_from(sheet.max_hp).unwrap_or(i32::MAX),
        buffs: 0,
        debuffs: 0,
        states: rules::stats::StateSet::default(),
        layers: [None, None],
        weapon: None,
        bar: None,
    }
}

/// A buffed monster's fighter, attacking with `kind` (`docs/spec/combat/buffs.md` §3): its overlay is its first layer (D88: the pipeline
/// adds it to the kind's numbers), whose always-on flat values join the numbers the pipeline starts from, as a player's
/// sheet's join its profiles (attack, hit rate, critical chance and damage by its attack kind, the fairy's element
/// rate; defences, dodge, resistances); its good and bad buffs are counted.
pub fn with_buffs<'w>(fighter: &mut Fighter<'w>, effects: &'w game_api::Effects, kind: AttackKind) {
    use effects::StatId as S;
    (fighter.buffs, fighter.debuffs) = effects.counts();
    let Some(overlay) = effects.overlay.as_deref().filter(|_| !effects.is_empty()) else {
        return;
    };
    let total = |stat| overlay.total(stat);
    let (attack, hit) = match kind {
        AttackKind::Melee => (total(S::AttackFlatMelee), total(S::HitFlatMelee)),
        AttackKind::Ranged => (total(S::AttackFlatRanged), total(S::HitFlatRanged)),
        AttackKind::Magic => (total(S::AttackFlatMagic), 0),
    };
    let attack = attack.saturating_add(total(S::AttackFlatAll));
    let a = &mut fighter.attack;
    a.own.min = a.own.min.saturating_add(attack);
    a.own.max = a.own.max.saturating_add(attack);
    a.hit = a.hit.saturating_add(hit).saturating_add(total(S::HitFlatAll));
    a.crit_chance = a.crit_chance.saturating_add(total(S::CritChance));
    // The pipeline reads these two from the fighter without its layers' totals (a player's sheet holds them there).
    a.crit_damage = a
        .crit_damage
        .saturating_add(overlay.bucket(effects::Bucket::PhysicalCritDamage));
    fighter.element_rate = fighter.element_rate.saturating_add(total(S::ElementFairy));
    let d = &mut fighter.defence;
    let all = total(S::DefenceFlatAll);
    for (value, stat) in d
        .total
        .iter_mut()
        .zip([S::DefenceFlatMelee, S::DefenceFlatRanged, S::DefenceFlatMagic])
    {
        *value = value.saturating_add(all).saturating_add(total(stat));
    }
    let dodge = total(S::DodgeFlatAll);
    for (value, stat) in d.dodge.iter_mut().zip([S::DodgeFlatMelee, S::DodgeFlatRanged]) {
        *value = value.saturating_add(dodge).saturating_add(total(stat));
    }
    let resist = total(S::ResistanceAll);
    let stats = [
        S::ResistanceFire,
        S::ResistanceWater,
        S::ResistanceLight,
        S::ResistanceShadow,
    ];
    for (value, stat) in d.resistances.iter_mut().zip(stats) {
        *value = value.saturating_add(resist).saturating_add(total(stat));
    }
    fighter.layers[0] = Some(overlay);
}

/// The kind of attack a skill makes: its own, or the attacker's main attack for "other", "charge" and "dash".
#[must_use]
pub const fn attack_kind(skill: &SkillDef, main: AttackKind) -> AttackKind {
    match skill.attack {
        SkillAttack::Melee => AttackKind::Melee,
        SkillAttack::Ranged => AttackKind::Ranged,
        SkillAttack::Magic => AttackKind::Magic,
        SkillAttack::Other | SkillAttack::Charge | SkillAttack::Dash => main,
    }
}

/// Where an entity stands.
#[must_use]
pub fn cell_of(world: &game_api::World, entity: Entity) -> Option<content::CellPos> {
    match entity {
        Entity::Player(key) => world.player(key)?.location().map(|at| at.cell),
        Entity::Monster(key) => Some(world.monster(key)?.cell()),
        Entity::Npc(key) => Some(world.npc(key)?.cell()),
        Entity::Mate(key) => Some(world.mate(key)?.cell()),
        Entity::Ground(_) => None,
    }
}

/// What the damage path did to an entity's HP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Taken {
    /// The HP it lost.
    pub lost: u32,
    /// Its HP now.
    pub hp: u32,
    /// Its maximum HP.
    pub hp_max: u32,
    /// Whether this took its last HP.
    pub killed: bool,
}

impl Taken {
    /// Its HP in percent, as `su` and `st` show it.
    #[must_use]
    pub fn percent(&self) -> u8 {
        MonsterSheet::percent(self.hp, self.hp_max)
    }
}

/// The damage path, first half: `amount` HP off a living player, monster or companion (at most what it has; a
/// companion's HP is its record's; nothing off a player in god mode, `player.godmode`). A monster's attacker record keeps the damage of a player who dealt it, or of the
/// owner of a companion who did (`hits.md` §5, D120); `Damaged` is raised when someone dealt it. `None` for an entity
/// gone or already dead. [`after_damage`] finishes it.
///
/// Source: reference server, a battle entity's damage (HP lowered, the damager's damage added to the monster's list,
/// kept with its target list); plan D90.
pub fn take_hp(ctx: &mut Ctx<'_>, target: Entity, attacker: Option<Entity>, amount: u32) -> Option<Taken> {
    let now = ctx.now();
    let taken = match target {
        Entity::Player(key) => {
            let hp_max = hp_max_of_player(ctx, key);
            let god_mode = ctx.world().gm_overrides().god_mode(key);
            let p = ctx.player_mut(key)?;
            if p.fight.is_dead() || p.location().is_none() {
                return None;
            }
            // A game master's god mode (`player.godmode`, D175): nothing is taken, and the regeneration goes on.
            let lost = if god_mode {
                0
            } else {
                amount.min(most_lost(p.hp, p.stats.sheet.states()))
            };
            p.hp -= lost;
            if !god_mode {
                p.fight.last_damage = Some(now);
            }
            Taken {
                lost,
                hp: p.hp,
                hp_max,
                killed: p.hp == 0,
            }
        }
        Entity::Monster(key) => {
            let vnum = ctx.monster(key)?.vnum;
            let hp_max = ctx.monster_sheet::<Reads>(vnum).map_or(1, |sheet| sheet.max_hp);
            let states = ctx.effects(target).map(game_api::Effects::states).unwrap_or_default();
            let m = ctx.monster_mut(key)?;
            if m.hp == 0 {
                return None;
            }
            let lost = amount.min(most_lost(m.hp, states));
            m.hp -= lost;
            let taken = Taken {
                lost,
                hp: m.hp,
                hp_max,
                killed: m.hp == 0,
            };
            if let Some(dealer @ Entity::Player(_)) = attacker {
                let _ = ctx.note_damage(key, dealer, u64::from(lost));
            }
            taken
        }
        Entity::Mate(key) => {
            let states = ctx.effects(target).map(game_api::Effects::states).unwrap_or_default();
            let hp_max = crate::mate::maxima(ctx, key)?.0;
            let (owner, at) = crate::mate::owner_of(ctx, key)?;
            let record = ctx.player_mut(owner)?.companions_mut().get_mut(at)?;
            if record.hp == 0 {
                return None;
            }
            let lost = amount.min(most_lost(record.hp, states));
            record.hp -= lost;
            let hp = record.hp;
            if let Some(m) = ctx.mate_mut(key) {
                m.fight.hurt_at = Some(now);
            }
            Taken {
                lost,
                hp,
                hp_max,
                killed: hp == 0,
            }
        }
        Entity::Npc(_) | Entity::Ground(_) => return None,
    };
    // A companion's damage counts as its owner's (D120: the first damager and the experience are the owner's); the
    // monster's AI adds the companion itself on `Damaged`.
    if let (Entity::Monster(key), Some(Entity::Mate(mate))) = (target, attacker)
        && let Some((owner, _)) = crate::mate::owner_of(ctx, mate)
    {
        let _ = ctx.note_damage(key, Entity::Player(owner), u64::from(taken.lost));
    }
    if let Some(attacker) = attacker {
        ctx.emit(Event::Damaged {
            target,
            attacker,
            amount: taken.lost,
        });
    }
    Some(taken)
}

/// The most HP an entity with `hp` and running `states` can lose: all of it, or all but one under `cannot_die`.
///
/// Source: BCard 39.1 (cannot die: the damage stops at 1 HP; verified, `docs/spec/combat/effects.md`).
fn most_lost(hp: u32, states: rules::stats::StateSet) -> u32 {
    if states.contains(effects::StateFlag::CannotDie) {
        hp.saturating_sub(1)
    } else {
        hp
    }
}

/// The damage path, second half: a player is told its `stat` and regenerates again later, a companion's owner its
/// `pst`; at 0 HP the entity dies.
pub fn after_damage(ctx: &mut Ctx<'_>, target: Entity, attacker: Option<Entity>, taken: Taken) {
    match target {
        Entity::Player(key) => {
            if taken.killed {
                death::player_died(ctx, key, attacker);
            } else {
                regen::arm(ctx, key);
            }
            send_vitals(ctx, key);
        }
        Entity::Monster(key) if taken.killed => death::monster_died(ctx, key, attacker),
        Entity::Mate(key) => {
            crate::mate::send_gauges(ctx, key);
            if taken.killed {
                crate::mate::died(ctx, key, attacker);
            }
        }
        _ => {}
    }
}

/// The whole damage path, for damage outside a hit: [`take_hp`] then [`after_damage`]; what it took.
pub fn damage(ctx: &mut Ctx<'_>, target: Entity, attacker: Option<Entity>, amount: u32) -> Option<Taken> {
    let taken = take_hp(ctx, target, attacker, amount)?;
    after_damage(ctx, target, attacker, taken);
    Some(taken)
}

/// On `DamageRequested`: the damage path.
pub fn on_damage_requested(ctx: &mut Ctx<'_>, event: &Event) {
    if let Event::DamageRequested {
        target,
        attacker,
        amount,
    } = *event
    {
        let _ = damage(ctx, target, attacker, amount);
    }
}

/// On `HealRequested`: the heal path.
pub fn on_heal_requested(ctx: &mut Ctx<'_>, event: &Event) {
    if let Event::HealRequested { target, hp, mp, .. } = *event {
        heal(ctx, target, hp, mp);
    }
}

/// The heal path: `hp` and `mp` given to a living player, monster or companion, at most up to its maxima; a player
/// is told its `stat`, a companion's owner its `pst`. Nothing for the dead (a revival is not a heal).
///
/// Source: plan D90 (one heal path); reference server, a battle entity's heal (clamped to the maxima, not on the dead).
pub fn heal(ctx: &mut Ctx<'_>, target: Entity, hp: u32, mp: u32) {
    match target {
        Entity::Player(key) => {
            let (hp_max, mp_max) = maxima_of_player(ctx, key);
            let Some(p) = ctx.player_mut(key) else {
                return;
            };
            if p.fight.is_dead() {
                return;
            }
            p.hp = p.hp.saturating_add(hp).min(hp_max);
            p.mp = p.mp.saturating_add(mp).min(mp_max);
            send_vitals(ctx, key);
        }
        Entity::Monster(key) => {
            let Some(vnum) = ctx.monster(key).map(|m| m.vnum) else {
                return;
            };
            let Some((hp_max, mp_max)) = ctx.monster_sheet::<Reads>(vnum).map(|s| (s.max_hp, s.max_mp)) else {
                return;
            };
            if let Some(m) = ctx.monster_mut(key).filter(|m| m.hp > 0) {
                m.hp = m.hp.saturating_add(hp).min(hp_max);
                m.mp = m.mp.saturating_add(mp).min(mp_max);
            }
        }
        Entity::Mate(key) => {
            let Some((hp_max, mp_max)) = crate::mate::maxima(ctx, key) else {
                return;
            };
            let Some((owner, at)) = crate::mate::owner_of(ctx, key) else {
                return;
            };
            let Some(record) = ctx
                .player_mut(owner)
                .and_then(|p| p.companions_mut().get_mut(at))
                .filter(|record| record.is_alive())
            else {
                return;
            };
            record.hp = record.hp.saturating_add(hp).min(hp_max);
            record.mp = record.mp.saturating_add(mp).min(mp_max);
            crate::mate::send_gauges(ctx, key);
        }
        Entity::Npc(_) | Entity::Ground(_) => {}
    }
}

/// A player's maximum HP and MP, from its sheet.
#[must_use]
pub fn maxima_of_player(ctx: &Ctx<'_>, key: PlayerKey) -> (u32, u32) {
    ctx.player(key).map_or((0, 0), |p| {
        let vitals = p.stats.sheet.vitals();
        (
            u32::try_from(vitals.hp_max).unwrap_or(0),
            u32::try_from(vitals.mp_max).unwrap_or(0),
        )
    })
}

fn hp_max_of_player(ctx: &Ctx<'_>, key: PlayerKey) -> u32 {
    maxima_of_player(ctx, key).0
}

/// `stat` to a player: its HP and MP and the sheet's maxima (as the stats system sends it at a map join).
///
/// Source: reference server, "refresh stat" after every change of HP or MP.
pub fn send_vitals(ctx: &mut Ctx<'_>, key: PlayerKey) {
    let (hp_max, mp_max) = maxima_of_player(ctx, key);
    let Some(p) = ctx.player(key) else {
        return;
    };
    let auto = p.progress().auto_revive;
    let packet = Vitals {
        hp: p.hp,
        hp_max,
        mp: p.mp,
        mp_max,
        transformed: false,
        options: p.progress().social().stat_bits(auto),
    };
    ctx.send(key, &packet);
}

/// A monster's maximum HP and MP, from its kind's sheet; `None` when it is gone or the version lacks its kind.
pub fn maxima_of_monster(ctx: &mut Ctx<'_>, key: MonsterKey) -> Option<(u32, u32)> {
    let vnum = ctx.monster(key)?.vnum;
    ctx.monster_sheet::<Reads>(vnum)
        .map(|sheet| (sheet.max_hp, sheet.max_mp))
}

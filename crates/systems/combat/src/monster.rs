//! A monster's attack (`docs/spec/combat/hits.md` §4): `MonsterAttacks` answered through the same pipeline.

use crate::Reads;
use crate::cast::{self, Shown, TENTH_MS};
use crate::hit::Weapon;
use game_api::{Ctx, Entity, Event, MonsterKey};
use ids::SkillVnum;

/// The hit animation of a monster's basic attack.
///
/// Source: reference server, a monster's basic skill (`HitAnimation = 11`).
pub const BASIC_ANIMATION: i32 = 11;

/// On `MonsterAttacks`: the monster hits its target with the skill its AI chose, or with its basic attack when the
/// skill is cooling down, costs more MP than it has, or is not in the version (`docs/spec/monsters/ai.md` question
/// 4, settled). A skill used costs its MP and starts the monster's skill cooldown. The target must be a living
/// player on the monster's instance, not an invisible game master; the AI checked the reach.
///
/// Source: reference server, monster fight (a drawn skill that cannot be used now is replaced by the basic attack in
/// the same think; the basic attack: number 0, hit animation 11, the monster's attack effect, its attack kind and
/// element); the skills' shared cooldown is ours (`hits.md` question 3).
pub fn attacks(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::MonsterAttacks { monster, target, skill } = *event else {
        return;
    };
    let Entity::Player(player) = target else {
        return;
    };
    let Some(m) = ctx.monster(monster).copied() else {
        return;
    };
    if m.hp == 0 {
        return;
    }
    let seen = ctx
        .player(player)
        .is_some_and(|p| !p.fight.is_dead() && !p.flags.invisible && p.instance() == Some(monster.instance()));
    if !seen {
        return;
    }
    let (weapon, shown) = choose(ctx, monster, skill);
    cast::deliver(ctx, Entity::Monster(monster), target, weapon, shown, false);
}

/// The weapon of the attack and what `su` shows of it: the skill when it can be used now (paid, its cooldown
/// started), else the basic attack.
fn choose(ctx: &mut Ctx<'_>, monster: MonsterKey, skill: Option<SkillVnum>) -> (Weapon, Shown) {
    let now = ctx.now();
    let view = ctx.view::<Reads>();
    let Some(m) = ctx.monster(monster).copied() else {
        return basic(ctx, monster);
    };
    let usable = skill
        .and_then(|skill| view.skill(skill).map(|def| (skill, def)))
        .filter(|(_, def)| m.skills_ready <= now && m.mp >= u32::from(def.mp_cost));
    let Some((skill, def)) = usable else {
        return basic(ctx, monster);
    };
    let (mp, cooldown, animation, effect) = (u32::from(def.mp_cost), def.cooldown, def.hit_animation, def.hit_effect);
    if let Some(m) = ctx.monster_mut(monster) {
        m.mp -= mp;
        m.skills_ready = now.plus_millis(u64::from(cooldown) * TENTH_MS);
    }
    (
        Weapon::Skill(skill),
        Shown {
            skill: i32::from(skill.get()),
            cooldown,
            animation,
            effect,
        },
    )
}

/// The basic attack: number 0, animation 11, the monster's `attack_effect`.
fn basic(ctx: &Ctx<'_>, monster: MonsterKey) -> (Weapon, Shown) {
    let effect = ctx
        .monster(monster)
        .and_then(|m| ctx.view::<Reads>().monster(m.vnum))
        .map_or(0, |def| i32::try_from(cast::ai_row(def, "attack_effect")).unwrap_or(0));
    (
        Weapon::Basic,
        Shown {
            skill: 0,
            cooldown: 0,
            animation: BASIC_ANIMATION,
            effect,
        },
    )
}

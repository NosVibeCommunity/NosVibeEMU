//! Skills, hits, death and regeneration (task 5.6; `docs/spec/combat/skills.md`, `hits.md`, `death.md`, `trace.md`).
//!
//! - [`skills`]: the learned skills and the quick bar on the player's row (`Progress`, saved in `extra`): `ski` at the
//!   world entry and after every change of skills or tattoos, `qslot` at the world entry, `qset` both ways.
//! - [`card`] (task 6.3): a transformed player's skills: its card's set on the transformation, `ski` and the quick
//!   bars swapped, cooldowns reset, the set rebuilt on the card's level up and on a reload.
//! - [`cast`]: `u_s` and `u_as` with the reference server's checks in its order, `cancel` for a refusal, the MP paid,
//!   `ct`, a cast time, then the skill lands: its targets (one, or the enemies around a cell through the spatial index),
//!   one hit each, `su`, the cooldown (`sr` when it is over).
//! - [`hit`]: the hit context built from the world (the two sides' sheets, the skill's decoded effects, the distance),
//!   the call to `rules::combat::hit`, and the two HP paths every system relies on: damage (`Damaged`, at 0 HP
//!   `Died`) and heal.
//! - [`mate`] (task 6.6): `MateAttacks` answered (a companion's checked order landed through the same pipeline), a
//!   companion's gauges after its HP changed, its death (`die`, its owner's `MateDeath` and `AllMatesDown` effects,
//!   `Died`).
//! - [`monster`]: `MonsterAttacks` answered: the skill the AI chose, or its basic attack when the skill is cooling down
//!   or the monster lacks the MP, through the same pipeline.
//! - [`death`]: a monster's death (`die`, `Died` with its first damager, the despawn) and a player's (`die`, the
//!   revival dialog, its choices, the forced revival at the save point) behind the revival policy of the instance's
//!   kind ([`death::RevivePolicy`]).
//! - [`regen`]: natural regeneration, standing and sitting, while HP or MP is below its maximum.
//! - [`tick`]: the map tick runs every deadline of [`game_api::Fight`] (a cast landing, a cooldown's `sr`, a
//!   regeneration, a dead player's dialog and forced revival): combat schedules no timer, so its state is plain data a
//!   recording writes down.
//! - [`procs`]: what a hit's procs and a skill's per-cast effects ask for (task 5.7): cards, heals and damage, as
//!   events.
//! - [`target`]: `ncif` answered with `st`, with the running buffs.
//! - [`trace`] and [`commands`]: `combat.trace` (`$trace`), `combat.explain`, `skill.learn` (`$skill`),
//!   `player.heal` (`$heal`), `monster.kill` (`$kill`).
//!
//! **No allocation on the hit path once warm**: the effects of a skill go into a stack array, targets are visited
//! through the spatial index's callback, the trace is off unless a game master asked for it, packets go through the
//! engine's buffers. `ski` (at entry and on a change) and the trace allocate.

pub mod card;
pub mod cast;
pub mod commands;
pub mod death;
pub mod hit;
pub mod mate;
pub mod monster;
pub mod moves;
pub mod procs;
pub mod regen;
pub mod skills;
pub mod target;
pub mod tick;
pub mod trace;

use game_api::{Entity, EventKind, Registrar, World, WorldEntrySlot};
use packets::entity::EntityRef;

/// The system's name in the registry.
pub const NAME: &str = "combat";

content::declare_reads!(
    /// What the combat system reads. Every definition is read at use: live state keeps skill numbers only (learned
    /// skills, a cast, cooldowns), and one the version no longer has is left out of `ski` and refused at use.
    pub struct Reads {
        Skills: Reconcile, // a skill's kind, cast ID, costs, range, area, times, effects, animations; a card's set
        ItemAttributes: Reconcile, // a transformed player's card (its item `morph`: its skill set, D111)
        Monsters: ReadAtUse, // a monster's sheet (D88), its skills' costs, its `ai` rows (attack effect, cell size)
        Formula: ReadAtUse, // the damage pipeline's constants
        Progression: ReadAtUse, // `[regeneration]`, `[revive]`
        WorldSettings: ReadAtUse, // the save points (`[[respawn]]`)
        MapGrid: ReadAtUse, // the cells a revival lands on
        Texts: ReadAtUse,  // a traced modifier's client text
        Cards: ReadAtUse,  // a traced modifier's card name
        CompanionRules: ReadAtUse, // a ranked partner card skill's buffs (`ranked_buffs_from`)
        SpecialistRules: ReadAtUse, // the dragon blessing's breath buff (`[blessing] card` `breath`)
    }
);

/// Registers the combat system: its reads, packets, slots, subscribers, tick and commands.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();
    for (part, reconciler) in card::RECONCILERS {
        let check = (part == content::reload::ContentPart::Skills).then_some(card::check as game_api::Checker);
        r.reconcile(part, reconciler, check);
    }

    r.packet("u_s", cast::use_skill);
    r.packet("u_as", cast::use_area_skill);
    r.packet("qset", skills::quick_set);
    r.packet("ncif", target::target_info);
    r.packet("revival", death::revival);

    r.world_entry(WorldEntrySlot::SkillList, skills::send_skill_list);
    r.world_entry(WorldEntrySlot::QuickList, skills::send_quick_bars);

    r.on(EventKind::TattooChanged, skills::on_tattoo_changed);
    r.on(EventKind::ClassChanged, skills::on_class_changed);
    r.on(EventKind::Transformed, card::on_transformed);
    r.on(EventKind::TurnedBack, card::on_turned_back);
    r.on(EventKind::ItemChanged, card::on_item_changed);
    r.on(EventKind::MonsterAttacks, monster::attacks);
    r.on(EventKind::MateAttacks, mate::attacks);
    r.on(EventKind::DamageRequested, hit::on_damage_requested);
    r.on(EventKind::HealRequested, hit::on_heal_requested);
    r.on(EventKind::JoinedMap, regen::on_joined);
    for kind in [
        EventKind::Equipped,
        EventKind::TakenOff,
        EventKind::ItemChanged,
        EventKind::LevelChanged,
        EventKind::ClassChanged,
        EventKind::SkillsChanged,
        EventKind::BuffsChanged,
        EventKind::Transformed,
        EventKind::TurnedBack,
    ] {
        r.on(kind, regen::on_maxima_changed);
    }
    r.on(EventKind::LeftMap, cast::on_left_map);
    r.on(EventKind::SkillsTaught, skills::on_taught);

    r.tick(tick::tick);

    commands::register(r);
}

/// How an entity is named in packets: a player by its character, a monster or NPC by its client ID. `None` for one
/// that is gone or a ground item.
#[must_use]
pub fn entity_ref(world: &World, entity: Entity) -> Option<EntityRef> {
    match entity {
        Entity::Player(key) => world.player(key).map(|p| EntityRef::player(p.character())),
        Entity::Monster(key) => world.monster(key).map(|m| EntityRef::monster(m.client_id().get())),
        Entity::Npc(key) => world.npc(key).map(|n| EntityRef::npc(n.client_id().get())),
        Entity::Mate(key) => world.mate(key).map(|m| EntityRef::npc(m.client_id().get())),
        Entity::Ground(_) => None,
    }
}

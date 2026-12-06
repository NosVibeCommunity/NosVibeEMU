//! Companions in combat, the companions system's part (task 6.6, D120–D122; `docs/spec/companions/combat.md`):
//!
//! - [`attack`]: `suctl`, the client's attack order, checked against the server's own state (D116) and handed to
//!   combat (`Event::MateAttacks`, the one hit path): the basic attack, or a pet's monster skill by its rate.
//! - [`on_died`]: a team member's fate once combat raised its `Died`: back by a saver (instant or delayed) with its
//!   owner's auto-revive on, else to the kennel with the kennel's HP.
//! - [`tick`]: the map tick's due revivals, and the regeneration of the living team members out of combat.
//! - [`on_progressed`]: what the rewards system gave a companion shown (its window; a level up's sheet, HP and MP,
//!   effects and message).
//!
//! Every time is data on the mate ([`game_api::MateFight`]) or the record ([`game_api::MateRevival`]): nothing is
//! scheduled, so a recording replays it.

use crate::team::{self, owner_audience, tell};
use crate::{Reads, look};
use content::{CompanionRegeneration, Lang, MonsterDef, SkillDef, SkillKind};
use game_api::items::{ItemEvent, ItemEventKind, ItemPlace};
use game_api::{
    CompanionKind, CompanionRef, Ctx, Entity, EntityKind, Event, GameTime, MapInstanceId, MateKey, MateRevival,
    PacketError, Player, PlayerKey,
};
use ids::{ItemVnum, PartnerPart, Pocket, SkillVnum, TextKey, TextTable};
use packets::companions::MateAttack;
use packets::entity::{EntityKind as RefKind, EntityRef};
use packets::items::{PocketEntry, PocketSlot};
use packets::monsters::EntityEffect;
use std::fmt::Write as _;

/// The effect a mate shows to its owner when it attacks on an order.
///
/// Source: reference server, effect type `PetAttack` (5005), sent to the owner by the `suctl` handler.
pub const ATTACK_EFFECT: u32 = 5005;

/// The cells a mate's reach adds to its attack's range (and the target's cell size).
///
/// Source: reference server, the `suctl` handler (`range + 3 + the monster's cell size`).
pub const REACH_SLACK: u32 = 3;

/// The race of the monsters no one may hit (an object, a training doll's post).
///
/// Source: reference server, monster race type `Fixed`.
const FIXED_RACE: u8 = rules::stats::FIXED_RACE;

/// `PET_SHOUTMESSGE_SAVED_BY_SAVER` (reference server, English).
pub const PET_SAVED: &str = "NosMate revived by NosMate Guardian Angel.";
/// `PARTNER_SHOUTMESSAGE_SAVED_BY_SAVER`.
pub const PARTNER_SAVED: &str = "Partner revived by Partner Guardian Angel.";
/// `PET_SHOUTMESSAGE_WILL_BE_BACK`.
pub const PET_WILL_BE_BACK: &str = "NosMate will be back in 3 minutes.";
/// `PARTNER_SHOUTMESSAGE_WILL_BE_BACK`.
pub const PARTNER_WILL_BE_BACK: &str = "Partner will be back in 3 minutes.";
/// `PET_SHOUTMESSAGE_WENT_BACK_TO_MINILAND`.
pub const PET_WENT_BACK: &str = "NosMate went back to Miniland.";
/// `PARTNER_SHOUTMESSAGE_WENT_BACK_TO_MINILAND`.
pub const PARTNER_WENT_BACK: &str = "Partner went back to Miniland.";
/// `INVENTORY_SHOUTMESSAGE_NOT_ENOUGH_ITEMS` (`{0}`: the amount, `{1}`: the item's name).
pub const NOT_ENOUGH_ITEMS: &str = "Not enough items - {0}x {1}.";

/// `suctl <cast> <unknown> <mate> <target kind> <target id>`: one of the player's own mates attacks a monster of its
/// map. Checked in the reference server's order, each failure ignored (no answer): the mate its own, on its map; its
/// owner alive and visible, the mate alive, not resting, no state keeping it from attacking (then its `cond 2`,
/// [`may_attack`]); a pet with loyalty above 0; the target a living monster of the map, not of the
/// fixed race (no PvP: never a player or an NPC). The attack: a pet's first monster skill by its rate (its rate 0:
/// always), when ready and its MP suffices, else the basic attack, which waits its own cooldown (at most 1 s); a
/// partner always uses its basic attack. The target within the attack's range + 3 + its cell size. Then the skill's
/// MP paid, the cooldown started, `eff 5005` and `pst` to the owner, and combat lands it (`Event::MateAttacks`): on
/// the target, or on the mate itself for a skill aimed at its user (a self buff).
///
/// Source: reference server, the `suctl` handler (its checks and their order, the skill drawn by its rate for a pet
/// only, the basic attack's cooldown cut to 10 tenths, the reach, the MP paid once accepted, the effect and the
/// mate's life packet to the owner).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `suctl`; [`PacketError::NotNow`] when the player stands on no
/// map.
pub fn attack(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let order: MateAttack = game_api::decode(line)?;
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    let instance = p.instance().ok_or(PacketError::NotNow)?;
    let Some(mate) = look::own_mate(ctx.world(), player, order.mate) else {
        return Ok(());
    };
    if !may_attack(ctx, player, mate) {
        return Ok(());
    }
    let Some(target) = monster_target(ctx, instance, order.target) else {
        return Ok(());
    };
    let Some(chosen) = choose(ctx, mate) else {
        return Ok(());
    };
    if !in_reach(ctx, mate, target, chosen.range) {
        return Ok(());
    }
    let now = ctx.now();
    let (owner, at) = (player, look::owner_of(ctx.world(), mate).map(|(_, at)| at));
    if chosen.mp > 0
        && let Some(record) = at.and_then(|at| ctx.player_mut(owner)?.companions_mut().get_mut(at))
    {
        record.mp = record.mp.saturating_sub(chosen.mp);
    }
    if let Some(m) = ctx.mate_mut(mate) {
        let ready = now.plus_millis(u64::from(chosen.cooldown) * 100);
        match chosen.skill {
            Some(_) => m.fight.skill_ready = ready,
            None => m.fight.basic_ready = ready,
        }
    }
    let id = ctx.mate(mate).map_or(0, |m| m.client_id().get());
    ctx.send(
        player,
        &EntityEffect {
            entity: EntityRef::npc(id),
            effect: ATTACK_EFFECT,
        },
    );
    look::send_gauges(ctx, player, mate);
    let effect = if chosen.skill.is_none() {
        card_attack_effect(ctx, player, mate)
    } else {
        None
    };
    // A skill aimed at its user lands on the mate (the enemy only set its reach).
    let target = if chosen.on_self { Entity::Mate(mate) } else { target };
    ctx.emit(Event::MateAttacks {
        mate,
        target,
        skill: chosen.skill,
        rank: 0,
        scale: content::Decimal::from_ten_thousandths(content::Decimal::ONE),
        effect,
        dash: None,
    });
    Ok(())
}

/// The basic attack effect of a transformed partner's card (`companions.toml` `[[partner_card]] attack_effect`, by
/// the card's look: its item `morph`, as the owner's buff, not `specialist.morph`, its skills' upgrade type); `None`
/// for a pet or a partner not transformed.
///
/// Source: reference server, the `suctl` handler (a transformed partner's basic attack effect from its card item's
/// morph).
fn card_attack_effect(ctx: &Ctx<'_>, player: PlayerKey, mate: MateKey) -> Option<i32> {
    let (_, record) = ctx.world().mate_record(mate)?;
    if !record.is_partner() || !record.live.transformed {
        return None;
    }
    let slot = record.at().slot;
    let view = ctx.view::<Reads>();
    let card = ctx
        .player(player)?
        .items()
        .partner(slot)
        .find(|(part, _)| *part == PartnerPart::Specialist)?
        .1;
    let morph = u16::try_from(view.item_attributes(card.vnum)?.morph).ok()?;
    view.companions().partner_card(morph)?.attack_effect.map(i32::from)
}

/// The attack a mate makes on an order.
#[derive(Clone, Copy, Debug)]
struct Chosen {
    skill: Option<SkillVnum>,
    range: u8,
    cooldown: u16,
    mp: u32,
    /// The skill is aimed at its user: checked for reach against the enemy, landed on the mate.
    on_self: bool,
}

/// A living monster of `instance` a mate may attack, named by the client.
fn monster_target(ctx: &Ctx<'_>, instance: MapInstanceId, target: EntityRef) -> Option<Entity> {
    if target.kind() != RefKind::Monster {
        return None;
    }
    living_enemy(ctx, instance, target.client_id()?).map(Entity::Monster)
}

/// The living monster of `instance` known by client ID `id` that a mate may attack: not of the fixed race (no PvP:
/// never a player or an NPC).
///
/// Source: reference server, `suctl`, `u_pet` and `u_ps` (a target that is gone, dead or of the fixed race refused).
pub(crate) fn living_enemy(ctx: &Ctx<'_>, instance: MapInstanceId, id: u32) -> Option<game_api::MonsterKey> {
    let entity = ctx
        .world()
        .entity_by_client_id(instance, EntityKind::Monster, game_api::ClientId::new(id))?;
    let Entity::Monster(key) = entity else {
        return None;
    };
    let m = ctx.monster(key).filter(|m| m.hp > 0)?;
    let def = ctx.view::<Reads>().monster(m.vnum)?;
    (def.race.race != FIXED_RACE).then_some(key)
}

/// The checks every attack order of the client passes first, in the reference server's order, after the mate was
/// found its owner's: its owner alive and visible; the mate alive and not resting; no state keeping it from
/// attacking (then the owner gets its `cond 2`, the client's view of what it may do). Whether it may attack.
///
/// Source: reference server, `suctl`, `u_pet` and `u_ps` (the owner may fight and is not invisible; the mate alive,
/// not casting, not sitting, `CanAttack`).
pub(crate) fn may_attack(ctx: &mut Ctx<'_>, player: PlayerKey, mate: MateKey) -> bool {
    let owner_ok = ctx
        .player(player)
        .is_some_and(|p| !p.flags.invisible && !p.fight.is_dead());
    let Some((alive, sitting, at, id)) = ctx
        .world()
        .mate_record(mate)
        .map(|(m, record)| (record.is_alive(), m.sitting, record.at(), m.client_id().get()))
    else {
        return false;
    };
    if !owner_ok || !alive || sitting {
        return false;
    }
    let shown = crate::sheet::numbers(ctx, player, at);
    if shown.cannot_attack {
        ctx.send(player, &team::condition(id, shown));
        return false;
    }
    true
}

/// What a mate attacks with now, after the checks on the mate itself (alive, not resting, a pet's loyalty); `None`
/// when it may not attack, or its basic attack is cooling down.
fn choose(ctx: &mut Ctx<'_>, mate: MateKey) -> Option<Chosen> {
    let now = ctx.now();
    let view = ctx.view::<Reads>();
    let (m, record) = ctx.world().mate_record(mate)?;
    if !record.is_alive() || m.sitting || (!record.is_partner() && record.loyalty == 0) {
        return None;
    }
    let def = view.monster(record.vnum)?;
    let fight = m.fight;
    let (partner, mp) = (record.is_partner(), record.mp);
    let skill = if partner { None } else { monster_skill(view, def) };
    if let Some((skill, chance, skill_def)) = skill {
        let drawn = chance == 0 || ctx.rng().below(100) < u64::from(chance);
        if drawn && fight.skill_ready <= now && mp >= u32::from(skill_def.mp_cost) {
            return Some(Chosen {
                skill: Some(skill),
                range: if skill_def.range == 0 {
                    u8::try_from(skill_def.area).unwrap_or(u8::MAX)
                } else {
                    skill_def.range
                },
                cooldown: skill_def.cooldown,
                mp: u32::from(skill_def.mp_cost),
                on_self: skill_def.target == content::SkillTarget::User,
            });
        }
    }
    (fight.basic_ready <= now).then(|| Chosen {
        skill: None,
        range: def.attack.range,
        cooldown: def.attack.cooldown.min(10),
        mp: 0,
        on_self: false,
    })
}

/// A pet's monster skill: the first skill of its monster of the monster kind, with its rate.
///
/// Source: reference server, the `suctl` handler (the first of the mate's skills of type "monster skill").
fn monster_skill<'v>(view: content::View<'v, Reads>, def: &MonsterDef) -> Option<(SkillVnum, u16, &'v SkillDef)> {
    def.skills.iter().find_map(|entry| {
        let skill = view.skill(entry.skill)?;
        (skill.kind == SkillKind::Monster).then_some((entry.skill, entry.chance, skill))
    })
}

/// Whether `target` stands within the mate's reach: `range` + [`REACH_SLACK`] + the target's cell size.
pub(crate) fn in_reach(ctx: &Ctx<'_>, mate: MateKey, target: Entity, range: u8) -> bool {
    let Entity::Monster(key) = target else {
        return false;
    };
    let Some(m) = ctx.monster(key) else {
        return false;
    };
    let cell_size = ctx.view::<Reads>().monster(m.vnum).map_or(0, |def| {
        u32::try_from(
            def.ai
                .iter()
                .find(|(row, _)| &**row == "cell_size")
                .map_or(0, |&(_, value)| value),
        )
        .unwrap_or(0)
    });
    let Some(from) = ctx.mate(mate).map(game_api::Mate::cell) else {
        return false;
    };
    rules::position::octile_distance(from, m.cell()) <= u32::from(range) + REACH_SLACK + cell_size
}

/// On [`Event::Died`] of a mate: its owner's auto-revive for its kind on, the first instant saver the owner holds
/// (its amount taken) brings it back after the instant delay; else the delayed saver (its amount) after the delayed
/// delay, each with its share of the maxima (`companions.toml` `[revival]`); without one (or the option off) it goes
/// to the kennel (out of the team, off the map) with the kennel's HP and MP. Each with its message.
///
/// Source: reference server, the mate death event (the guardian angels first, then the delayed saver with its
/// "will be back" message, else "not enough items" and back to the Miniland with 1 HP and 1 MP; the instant one
/// back after 1.5 s with full HP and MP, the delayed one with half). The loyalty loss is disabled there: none here
/// (D122).
pub fn on_died(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::Died {
        entity: Entity::Mate(mate),
        ..
    } = *event
    else {
        return;
    };
    let Some((player, at)) = look::owner_of(ctx.world(), mate) else {
        return;
    };
    // What it granted its owner ends with its fall (a revival grants it again when it is placed).
    crate::skills::sync_owner_buffs(ctx, player);
    let now = ctx.now();
    let rules = ctx.view::<Reads>().companions();
    let revival = rules.revival();
    let partner = at.kind == CompanionKind::Partner;
    let auto = ctx.player(player).is_some_and(|p| p.progress().auto_revive.of(at.kind));
    if auto {
        let instant = rules
            .instant_savers(partner)
            .find(|&saver| held(ctx, player, saver) >= u32::from(revival.saver_amount));
        if let Some(saver) = instant {
            take(ctx, player, saver, u32::from(revival.saver_amount));
            schedule(
                ctx,
                player,
                at,
                now.plus_millis(u64::from(revival.instant_delay_ms)),
                revival.instant_percent,
            );
            tell(ctx, player, if partner { PARTNER_SAVED } else { PET_SAVED }, false);
            return;
        }
        let delayed = ItemVnum::new(revival.delayed_saver);
        let amount = u32::from(revival.delayed_saver_amount);
        if held(ctx, player, delayed) >= amount {
            take(ctx, player, delayed, amount);
            schedule(
                ctx,
                player,
                at,
                now.plus_millis(u64::from(revival.delayed_delay_ms)),
                revival.delayed_percent,
            );
            tell(
                ctx,
                player,
                if partner {
                    PARTNER_WILL_BE_BACK
                } else {
                    PET_WILL_BE_BACK
                },
                false,
            );
            return;
        }
        let name = ctx
            .view::<Reads>()
            .item_attributes(delayed)
            .and_then(|def| {
                ctx.view::<Reads>()
                    .text(Lang::Uk, TextKey::new(TextTable::Item, def.name))
            })
            .unwrap_or("");
        let text = NOT_ENOUGH_ITEMS
            .replace("{0}", &amount.to_string())
            .replace("{1}", name);
        tell(ctx, player, &text, false);
    }
    to_kennel(ctx, player, at, revival.kennel_hp);
    tell(
        ctx,
        player,
        if partner { PARTNER_WENT_BACK } else { PET_WENT_BACK },
        false,
    );
}

/// On [`Event::Revived`] of a player: the buffs its team grants it, in step again. A team member brought back while
/// its owner lay dead could not give it its buffs then (a dead holder takes none), and a revival in place changes no
/// map, so nothing else would.
///
/// Source: reference server, the pet and partner buffs (on the owner while its companion is in the team and alive).
pub fn on_owner_revived(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::Revived { player } = *event else {
        return;
    };
    if ctx.player(player).and_then(Player::companions).is_some() {
        crate::skills::sync_owner_buffs(ctx, player);
    }
}

/// A dead team member to the kennel: out of the team and off the map, with `hp` HP and MP.
fn to_kennel(ctx: &mut Ctx<'_>, player: PlayerKey, at: CompanionRef, hp: u32) {
    if let Some(record) = ctx.player_mut(player).and_then(|p| p.companions_mut().get_mut(at)) {
        record.hp = hp;
        record.mp = hp;
        record.live.revival = None;
    }
    team::leave_team(ctx, player, at);
}

fn schedule(ctx: &mut Ctx<'_>, player: PlayerKey, at: CompanionRef, when: GameTime, percent: u8) {
    if let Some(live) = ctx.player_mut(player).and_then(|p| p.companion_live_mut(at)) {
        live.revival = Some(MateRevival { at: when, percent });
    }
}

/// How many of `item` the player holds in its main and etc pockets.
fn held(ctx: &Ctx<'_>, player: PlayerKey, item: ItemVnum) -> u32 {
    ctx.player(player).map_or(0, |p| {
        [Pocket::Main, Pocket::Etc]
            .iter()
            .flat_map(|&pocket| p.items().pocket(pocket))
            .filter(|(_, stack)| stack.vnum == item)
            .map(|(_, stack)| u32::from(stack.amount))
            .sum()
    })
}

/// Takes `amount` of `item` (held: [`held`]) from the main then the etc pocket, stack by stack in slot order; each
/// stack changed logged (`changed`, or `destroyed` when used up; source `mate revival`) and its slot sent (`ivn`).
fn take(ctx: &mut Ctx<'_>, player: PlayerKey, item: ItemVnum, amount: u32) {
    let now = ctx.now();
    let mut left = amount;
    for pocket in [Pocket::Main, Pocket::Etc] {
        while left > 0 {
            let Some(items) = ctx.player_mut(player).map(Player::items_mut) else {
                return;
            };
            let Some((slot, have)) = items
                .pocket(pocket)
                .find(|(_, stack)| stack.vnum == item)
                .map(|(slot, stack)| (slot, stack.amount))
            else {
                break;
            };
            let place = ItemPlace::Pocket(pocket, slot);
            let took = u16::try_from(left).unwrap_or(u16::MAX).min(have);
            left -= u32::from(took);
            let entry = if took == have {
                let Some(gone) = items.remove(place) else {
                    break;
                };
                items.log(ItemEvent {
                    at: now,
                    kind: ItemEventKind::Destroyed,
                    item: Some(gone.id),
                    vnum: gone.vnum,
                    amount: gone.amount,
                    source: "mate revival".into(),
                    detail: None,
                });
                PocketEntry::Empty { slot }
            } else {
                let Some(stack) = items.get_mut(place) else {
                    break;
                };
                stack.amount -= took;
                let (id, after) = (stack.id, stack.amount);
                let mut detail = String::new();
                let _ = write!(detail, "{{\"amount\":[{have},{after}]}}");
                items.log(ItemEvent {
                    at: now,
                    kind: ItemEventKind::Changed,
                    item: Some(id),
                    vnum: item,
                    amount: after,
                    source: "mate revival".into(),
                    detail: Some(detail.into()),
                });
                PocketEntry::Stack {
                    slot,
                    item,
                    amount: after,
                }
            };
            ctx.send(player, &PocketSlot { pocket, entry });
        }
    }
}

/// The map tick of the companions in combat: each player of the instance's team members whose revival is due come
/// back ([`revive`]; a dead team member without one, as after a logout while it waited, comes back at once with full
/// HP and MP, as a fallen mate loads); then each living mate of the instance regenerates when due ([`regenerate`]).
///
/// Source: reference server, the mate system's update (the revival when its time came; a mate loaded at 0 HP gets its
/// maxima).
pub fn tick(ctx: &mut Ctx<'_>, instance: MapInstanceId) {
    let now = ctx.now();
    let mut index = 0;
    while let Some(player) = ctx
        .world()
        .instance(instance)
        .and_then(|map| map.players().get(index).copied())
    {
        index += 1;
        let Some(companions) = ctx.player(player).and_then(Player::companions) else {
            continue;
        };
        let mut due = [None::<(CompanionRef, u8)>; 2];
        for (slot, record) in due.iter_mut().zip(companions.team_members()) {
            if record.is_alive() {
                continue;
            }
            *slot = match record.live.revival {
                Some(revival) if revival.at <= now => Some((record.at(), revival.percent)),
                Some(_) => None,
                None => Some((record.at(), 100)),
            };
        }
        for (at, percent) in due.into_iter().flatten() {
            revive(ctx, player, at, percent);
        }
    }
    let rules = *ctx.view::<Reads>().companions().regeneration();
    let mut after = None;
    while let Some((key, _)) = ctx.world().next_mate(instance, after) {
        after = Some(key);
        regenerate(ctx, key, &rules);
    }
}

/// A dead team member comes back next to its owner with `percent` of its maxima: its fallen body taken off the map
/// (`out 2`), placed again (`in 2`, `ctl`, `cond`, a pet's `petski`), its window and the party list. Nothing while its
/// owner stands on no map (it comes back at the owner's next map tick there).
///
/// Source: reference server, the mate revive event (HP and MP set, `out` twice, the teleport next to its owner,
/// `in`, `cond`, the party list).
pub fn revive(ctx: &mut Ctx<'_>, player: PlayerKey, at: CompanionRef, percent: u8) {
    let Some(location) = ctx.player(player).and_then(Player::location) else {
        return;
    };
    let fallen = ctx
        .player(player)
        .and_then(Player::companions)
        .and_then(|c| c.get(at))
        .and_then(game_api::Companion::mate)
        .filter(|&mate| ctx.mate(mate).is_some());
    if let Some(mate) = fallen {
        let audience = ctx.player(player).and_then(|p| owner_audience(p, player));
        team::take_off(ctx, mate, audience);
    }
    let shown = crate::sheet::numbers(ctx, player, at);
    let share = |max: u32| {
        u32::try_from(u64::from(max) * u64::from(percent) / 100)
            .unwrap_or(max)
            .max(1)
    };
    let Some(record) = ctx.player_mut(player).and_then(|p| p.companions_mut().get_mut(at)) else {
        return;
    };
    record.hp = share(shown.hp_max);
    record.mp = u32::try_from(u64::from(shown.mp_max) * u64::from(percent) / 100).unwrap_or(shown.mp_max);
    record.live.revival = None;
    team::place_team(ctx, player, location);
    let mate = ctx
        .player(player)
        .and_then(Player::companions)
        .and_then(|c| c.get(at))
        .and_then(game_api::Companion::mate)
        .filter(|&mate| ctx.mate(mate).is_some());
    if let Some(mate) = mate {
        if let Some(audience) = ctx.player(player).and_then(|p| owner_audience(p, player)) {
            look::send_in(ctx, audience, mate);
        }
        team::send_control(ctx, player, mate);
        // Its skill on the bar: a pet that fell before its owner's entry had no mate then, so the entry sent none.
        if at.kind == CompanionKind::Pet {
            crate::skills::send_pet_skill(ctx, player);
        }
    }
    look::send_windows(ctx, player, None);
    look::send_party(ctx, player);
}

/// One regeneration of a living mate when due: every `interval_ms` standing (`sitting_interval_ms` resting), not
/// within `after_damage_ms` of damage taken nor `after_skill_ms` of an attack; `standing` HP and MP standing, `sitting`
/// resting, up to its maxima; `pst` to its owner when anything changed.
///
/// Source: reference server, the mate system's heal (every 2 s, 1.5 s resting, none while in combat: damage within
/// 4 s or a skill within 2 s; 20 standing, 50 resting, plus its recovery effects: `docs/spec/companions/combat.md`
/// question 3).
fn regenerate(ctx: &mut Ctx<'_>, key: MateKey, rules: &CompanionRegeneration) {
    let now = ctx.now();
    let Some((m, record)) = ctx.world().mate_record(key) else {
        return;
    };
    if !record.is_alive() || now < m.fight.regen_at {
        return;
    }
    let fight = m.fight;
    let recent = |at: Option<GameTime>, ms: u32| at.is_some_and(|at| now < at.plus_millis(u64::from(ms)));
    if recent(fight.hurt_at, rules.after_damage_ms) || recent(fight.attacked_at, rules.after_skill_ms) {
        return;
    }
    let (sitting, owner, at) = (m.sitting, m.owner(), m.companion());
    let (hp, mp) = (record.hp, record.mp);
    let (interval, amount) = if sitting {
        (rules.sitting_interval_ms, rules.sitting)
    } else {
        (rules.interval_ms, rules.standing)
    };
    let Some((hp_max, mp_max)) = ctx.world().mate_sheet(key).map(|sheet| {
        let vitals = sheet.vitals();
        (
            u32::try_from(vitals.hp_max).unwrap_or(0),
            u32::try_from(vitals.mp_max).unwrap_or(0),
        )
    }) else {
        return;
    };
    if let Some(m) = ctx.mate_mut(key) {
        m.fight.regen_at = now.plus_millis(u64::from(interval));
    }
    // The record is marked for the next save only when its HP or MP change (a mate at its maxima stays clean). Never
    // past the maxima (a living mate keeps 1 HP).
    let healed = (
        hp.saturating_add(amount).min(hp_max.max(1)),
        mp.saturating_add(amount).min(mp_max),
    );
    if healed == (hp, mp) {
        return;
    }
    let Some(record) = ctx.player_mut(owner).and_then(|p| p.companions_mut().get_mut(at)) else {
        return;
    };
    (record.hp, record.mp) = healed;
    look::send_gauges(ctx, owner, key);
}

/// `gop <option> <on>`: the automatic revival of fallen pets (option 6) or partners (7) turned on or off. Kept in the
/// character's options (saved with its progress, `characters.extra`) and read when a team member falls
/// ([`on_died`]); the message in the middle of the screen. The menu's other options are not kept yet: nothing.
///
/// Source: reference server, the character option handler (the two flags set, each with its message in the middle)
/// and the mate death event (the flag of its kind decides whether a saver is used).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `gop`; [`PacketError::NotNow`] without a player.
pub fn options(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    use packets::world::OptionToggle;
    let toggle: OptionToggle = game_api::decode(line)?;
    let (kind, text) = match (toggle.option, toggle.on) {
        (OptionToggle::PET_AUTO_REVIVE, true) => (CompanionKind::Pet, crate::messages::PET_AUTO_REVIVE_ON),
        (OptionToggle::PET_AUTO_REVIVE, false) => (CompanionKind::Pet, crate::messages::PET_AUTO_REVIVE_OFF),
        (OptionToggle::PARTNER_AUTO_REVIVE, true) => (CompanionKind::Partner, crate::messages::PARTNER_AUTO_REVIVE_ON),
        (OptionToggle::PARTNER_AUTO_REVIVE, false) => {
            (CompanionKind::Partner, crate::messages::PARTNER_AUTO_REVIVE_OFF)
        }
        _ => return Ok(()),
    };
    let p = ctx.player_mut(player).ok_or(PacketError::NotNow)?;
    if p.progress().auto_revive.of(kind) != toggle.on {
        let auto = &mut p.progress_mut().auto_revive;
        match kind {
            CompanionKind::Pet => auto.pets = toggle.on,
            CompanionKind::Partner => auto.partners = toggle.on,
        }
    }
    crate::messages::middle(ctx, player, text);
    Ok(())
}

/// The effects a companion's level up shows to its map.
///
/// Source: reference server, the mate level-up event (effect types `NormalLevelUp` 6 and `NormalLevelUpSubEffect`
/// 198, in range).
pub const LEVEL_UP_EFFECTS: [u32; 2] = [6, 198];

/// `PET_SHOUTMESSAGE_LEVEL_UP` (reference server, English; `{0}`: its name).
pub const PET_LEVEL_UP: &str = "Your NosMate {0} has leveled up!";

/// `PARTNER_SHOUTMESSAGE_LEVEL_UP`.
pub const PARTNER_LEVEL_UP: &str = "Your Partner {0} has leveled up!";

/// On [`Event::CompanionProgressed`]: a level up first rebuilds its sheet (on a map), fills its HP and MP to the new
/// maxima, resets its skills' cooldowns, sends the party list (`pinit`, `pst`), the effects to its map and the message
/// in the middle of the screen; then its window (`sc_p` or `sc_n`) in every case.
///
/// Source: reference server, the mate's experience event (its window after each gain) and the mate level-up event
/// (statistics refreshed, the party, HP and MP to the maxima, the two effects in range, the message, the window, the
/// skills' cooldowns reset).
pub fn on_progressed(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::CompanionProgressed {
        player,
        companion,
        levels,
    } = *event
    else {
        return;
    };
    if levels > 0 {
        level_up(ctx, player, companion);
    }
    look::send_window(ctx, player, companion);
}

fn level_up(ctx: &mut Ctx<'_>, player: PlayerKey, at: CompanionRef) {
    crate::sheet::rebuild_companion(ctx, player, at);
    let shown = crate::sheet::numbers(ctx, player, at);
    let Some(record) = ctx.player_mut(player).and_then(|p| p.companions_mut().get_mut(at)) else {
        return;
    };
    record.hp = shown.hp_max.max(1);
    record.mp = shown.mp_max;
    record.live.skill_ready_at = [None; game_api::COMPANION_SKILLS];
    let mate = record.mate();
    let mate = mate.filter(|&mate| ctx.mate(mate).is_some());
    if let Some(mate) = mate {
        if let Some(m) = ctx.mate_mut(mate) {
            m.fight.skill_ready = GameTime::ZERO;
        }
        look::send_party(ctx, player);
        let id = ctx.mate(mate).map_or(0, |m| m.client_id().get());
        if let Some(audience) = ctx.player(player).and_then(|p| owner_audience(p, player)) {
            for effect in LEVEL_UP_EFFECTS {
                ctx.broadcast(
                    audience,
                    &EntityEffect {
                        entity: EntityRef::npc(id),
                        effect,
                    },
                );
            }
        }
    }
    let name = ctx
        .player(player)
        .and_then(Player::companions)
        .and_then(|c| c.get(at))
        .map(|record| look::name(ctx.view::<Reads>(), record).replace('^', " "))
        .unwrap_or_default();
    let text = match at.kind {
        CompanionKind::Pet => PET_LEVEL_UP,
        CompanionKind::Partner => PARTNER_LEVEL_UP,
    };
    tell(ctx, player, &text.replace("{0}", &name), false);
}

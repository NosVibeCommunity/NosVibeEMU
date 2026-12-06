//! A companion's skills (task 6.5; `docs/spec/companions/partner-cards.md` §4–§5): the checks of the client's skill
//! orders (`u_ps` in [`crate::cards`], `u_pet` here), a pet's one skill (`petski`, `pet_cool2`, `petsr`), its owner's
//! buffs while it is in the team, and the seam the hit goes through ([`cast`], task 6.6 fills it).

use crate::{Reads, look};
use content::{CellPos, Decimal, SkillAffects, SkillAttack, SkillDef, SkillKind, View};
use game_api::{CompanionKind, Ctx, Entity, EntityKind, Event, MateKey, MonsterKey, PacketError, Player, PlayerKey};
use ids::{CardId, MonsterVnum, SkillVnum};
use packets::companions::{PetSkill, PetSkillCooldown, PetSkillUse};
use rules::position::octile_distance;

/// The client's entity kind of a player in a skill order.
pub const PLAYER_TARGET: u8 = 1;

/// The client's entity kind of a mate (drawn as an NPC) in a skill order.
pub const MATE_TARGET: u8 = 2;

/// The client's entity kind of a monster in a skill order.
pub const MONSTER_TARGET: u8 = 3;

/// Cells a companion's skill reaches past its range when aimed at a monster (and the monster's cell size: the reach
/// of `suctl`, [`crate::fight::in_reach`]) or an ally.
///
/// Source: reference server, the `u_pet` and `u_ps` handlers' range check (`range + 3` and the target's cell size).
pub const MONSTER_SLACK: u32 = 3;

/// Cells a dash may land past its skill's range.
///
/// Source: reference server, the skill handler (`range + 2` for the dash's cell).
pub const DASH_SLACK: u32 = 2;

/// What a checked skill order aims at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    /// A living monster of the mate's instance.
    Monster(MonsterKey),
    /// A dash: the monster it hits (checked within reach) and the walkable cell it lands on first.
    Dash {
        /// The monster.
        target: MonsterKey,
        /// The cell.
        cell: CellPos,
    },
    /// The ally a skill that buffs allies was aimed at: the mate's owner or one of its owner's mates.
    Ally(Entity),
    /// The mate itself (a skill aimed at its user).
    User,
}

/// A companion's skill order that passed its checks: what the hit needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cast {
    /// The mate that casts.
    pub mate: MateKey,
    /// The skill.
    pub skill: SkillVnum,
    /// What it aims at.
    pub aim: Aim,
    /// A partner card skill's rank (1 to 7); `None` for a pet's skill.
    pub rank: Option<u8>,
    /// The scale of the skill's effect values at that rank (`companions.toml` `[partner_cards].ranks`; 1 for a pet):
    /// applied where the effects are resolved (plan §8.4, D123), and a ranked buff card is
    /// [`content::Companions::ranked_card`].
    pub scale: Decimal,
}

/// The hit of a checked companion skill (task 6.6, `docs/spec/companions/combat.md` §2): its cooldown has started;
/// here its MP is taken (nothing more happens when the companion lacks it), a dash moves the companion to its cell
/// first (`mv 2` to the map at its sheet's speed), and combat's dispatcher lands it ([`Event::MateAttacks`], the one
/// hit path) by what the skill affects: on its monster (a dash's, its landing cell named), its ally, or the companion
/// itself, its amounts scaled by its rank.
///
/// Source: reference server, a mate's skill execution (the MP taken when the skill is used, a dash moving its caster
/// to its cell and hitting its target, the hit on its target or around it).
pub fn cast(ctx: &mut Ctx<'_>, cast: Cast) {
    let Some(def) = ctx.view::<Reads>().skill(cast.skill) else {
        return;
    };
    let cost = u32::from(def.mp_cost);
    let Some((owner, at)) = look::owner_of(ctx.world(), cast.mate) else {
        return;
    };
    let Some(record) = ctx
        .player_mut(owner)
        .and_then(|p| p.companions_mut().get_mut(at))
        .filter(|record| record.is_alive() && record.mp >= cost)
    else {
        return;
    };
    record.mp -= cost;
    let (target, dash) = match cast.aim {
        Aim::Monster(monster) => (Entity::Monster(monster), None),
        Aim::Ally(ally) => (ally, None),
        Aim::User => (Entity::Mate(cast.mate), None),
        Aim::Dash { target, cell } => {
            if ctx.move_mate(cast.mate, cell).is_err() {
                return;
            }
            let id = ctx.mate(cast.mate).map_or(0, |m| m.client_id().get());
            let speed = crate::sheet::numbers(ctx, owner, at).speed;
            if let Some(audience) = ctx.player(owner).and_then(|p| crate::team::owner_audience(p, owner)) {
                let walk = packets::movement::Moved {
                    entity: packets::entity::EntityRef::npc(id),
                    x: cell.x,
                    y: cell.y,
                    speed,
                };
                ctx.broadcast(audience, &walk);
            }
            (Entity::Monster(target), Some(cell))
        }
    };
    look::send_gauges(ctx, owner, cast.mate);
    ctx.emit(Event::MateAttacks {
        mate: cast.mate,
        target,
        skill: Some(cast.skill),
        rank: cast.rank.unwrap_or(0),
        scale: cast.scale,
        effect: None,
        dash,
    });
}

/// Where a companion skill order aims, if the server's state allows it:
///
/// - a skill aimed at its user: the mate itself;
/// - a skill that buffs allies: the ally named (entity kind [`PLAYER_TARGET`]: its owner; [`MATE_TARGET`]: a living
///   mate of its owner) within its range + [`MONSTER_SLACK`];
/// - else a living monster of the mate's instance, not of the fixed race (entity kind [`MONSTER_TARGET`]), within its
///   range + [`MONSTER_SLACK`] + its cell size; a dash also lands on a walkable cell within its range +
///   [`DASH_SLACK`], carried with the monster.
///
/// Source: reference server, the `u_ps` and `u_pet` handlers (the target always named and checked: gone, dead or of
/// the fixed race refused; an ally for a skill that buffs a selected ally, an enemy else; a dash's cell not blocked
/// and within reach; the target within `range + 3 +` its cell size).
#[must_use]
pub fn aim(ctx: &Ctx<'_>, mate: MateKey, def: &SkillDef, kind: u8, target: u64, (x, y): (u16, u16)) -> Option<Aim> {
    let at = ctx.mate(mate)?.cell();
    if def.target == content::SkillTarget::User {
        return Some(Aim::User);
    }
    let id = u32::try_from(target).ok()?;
    if def.affects == SkillAffects::BuffForAllies {
        let ally = match kind {
            PLAYER_TARGET => {
                let owner = ctx.mate(mate)?.owner();
                (ctx.player(owner)?.character().get() == u64::from(id)).then_some(Entity::Player(owner))?
            }
            MATE_TARGET => {
                ctx.world()
                    .entity_by_client_id(mate.instance(), EntityKind::Mate, game_api::ClientId::new(id))?
            }
            _ => return None,
        };
        let cell = match ally {
            Entity::Player(player) => ctx.player(player)?.location()?.cell,
            Entity::Mate(other) => ctx.mate(other)?.cell(),
            _ => return None,
        };
        let near = octile_distance(at, cell) <= u32::from(def.range) + MONSTER_SLACK;
        return (near && ally_of(ctx, mate, ally)).then_some(Aim::Ally(ally));
    }
    if kind != MONSTER_TARGET {
        return None;
    }
    let monster = crate::fight::living_enemy(ctx, mate.instance(), id)?;
    if !crate::fight::in_reach(ctx, mate, Entity::Monster(monster), def.range) {
        return None;
    }
    if def.attack == SkillAttack::Dash {
        let cell = CellPos::new(x, y);
        let map = ctx.world().instance(mate.instance())?.map();
        let walkable = ctx.view::<Reads>().grid(map).is_some_and(|grid| grid.is_walkable(cell));
        return (walkable && octile_distance(at, cell) <= u32::from(def.range) + DASH_SLACK)
            .then_some(Aim::Dash { target: monster, cell });
    }
    Some(Aim::Monster(monster))
}

/// Whether `ally` is the owner of `mate` (alive) or a living mate of its owner.
fn ally_of(ctx: &Ctx<'_>, mate: MateKey, ally: Entity) -> bool {
    let Some(owner) = ctx.mate(mate).map(game_api::Mate::owner) else {
        return false;
    };
    match ally {
        Entity::Player(player) => player == owner && ctx.player(player).is_some_and(|p| !p.fight.is_dead()),
        Entity::Mate(other) => ctx
            .world()
            .mate_record(other)
            .is_some_and(|(m, record)| m.owner() == owner && record.is_alive()),
        _ => false,
    }
}

/// A pet's skill: the first of its monster's skills that is a partner skill.
///
/// Source: reference server, a mate's pet skill (its skills of type partner skill).
#[must_use]
pub fn pet_skill(view: View<'_, Reads>, vnum: MonsterVnum) -> Option<&SkillDef> {
    view.monster(vnum)?
        .skills
        .iter()
        .filter_map(|skill| view.skill(skill.skill))
        .find(|def| def.kind == SkillKind::Partner)
}

/// `u_pet <mate> <target kind> <target> 0`: a pet uses its skill.
///
/// Checked before anything is paid, in the reference server's order: the mate is the player's own pet on its map; its
/// owner alive and visible, the pet alive, not resting, no state keeping it from attacking (then its `cond 2`:
/// [`crate::fight::may_attack`]); loyalty above 0 (D124); it has a skill; its cooldown is over; it has the skill's
/// MP; the aim as [`aim`]. Accepted, the cooldown starts and the hit goes to combat ([`cast`]).
///
/// Source: reference server, the `u_pet` handler (a pet without loyalty does not attack: plan D124).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `u_pet`; [`PacketError::NotNow`] for every refusal.
pub fn use_pet_skill(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: PetSkillUse = game_api::decode(line)?;
    let mate = look::own_mate(ctx.world(), player, packet.mate).ok_or(PacketError::NotNow)?;
    let at = ctx
        .mate(mate)
        .map(game_api::Mate::companion)
        .ok_or(PacketError::NotNow)?;
    if at.kind != CompanionKind::Pet || !crate::fight::may_attack(ctx, player, mate) {
        return Err(PacketError::NotNow);
    }
    let (vnum, loyal, ready, mp) = ctx
        .world()
        .mate_record(mate)
        .map(|(_, r)| (r.vnum, r.loyalty > 0, r.live.skill_ready_at[0], r.mp))
        .ok_or(PacketError::NotNow)?;
    if !loyal {
        return Err(PacketError::NotNow);
    }
    let now = ctx.now();
    let view = ctx.view::<Reads>();
    let def = pet_skill(view, vnum).ok_or(PacketError::NotNow)?;
    if ready.is_some_and(|ready| ready > now) {
        return Err(PacketError::NotNow);
    }
    if mp < u32::from(def.mp_cost) {
        return Err(PacketError::NotNow);
    }
    let aim = aim(ctx, mate, def, packet.target_kind, packet.target, (0, 0)).ok_or(PacketError::NotNow)?;
    let (skill, cooldown) = (def.id, u64::from(def.cooldown) * 100);
    if let Some(live) = ctx.player_mut(player).and_then(|p| p.companion_live_mut(at)) {
        live.skill_ready_at[0] = Some(now.plus_millis(cooldown));
    }
    cast(
        ctx,
        Cast {
            mate,
            skill,
            aim,
            rank: None,
            scale: Decimal::from_ten_thousandths(Decimal::ONE),
        },
    );
    Ok(())
}

/// `petski` of `player`'s team pet standing on its map (`petski -2` without a skill), then `pet_cool2` with what is
/// left of its cooldown in tenths of a second.
///
/// Source: reference server, the pet skill packets and their generators.
pub fn send_pet_skill(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some((vnum, ready)) = ctx
        .player(player)
        .and_then(Player::companions)
        .and_then(|c| c.team(CompanionKind::Pet))
        .filter(|record| record.mate().is_some())
        .map(|record| (record.vnum, record.live.skill_ready_at[0]))
    else {
        return;
    };
    let skill = pet_skill(ctx.view::<Reads>(), vnum).map(|def| u32::from(def.id.get()));
    ctx.send(player, &PetSkill::of(skill));
    if skill.is_some() {
        let left = ready.map_or(0, |ready| ready.millis_since(ctx.now()));
        ctx.send(
            player,
            &PetSkillCooldown {
                unknown_0: packets::companions::Empty,
                tenths: u32::try_from(left / 100).unwrap_or(u32::MAX),
                unknown_2: 0,
                unknown_3: 0,
            },
        );
    }
}

/// `petski -2` and `pet_cool2 0`: `player`'s pet left the team, its skill leaves the bar.
///
/// Source: reference server, the mate leave team event (the pet's skill packet of no skill and its cooldown at 0).
pub fn clear_pet_skill(ctx: &mut Ctx<'_>, player: PlayerKey) {
    ctx.send(player, &PetSkill::of(None));
    ctx.send(
        player,
        &PetSkillCooldown {
            unknown_0: packets::companions::Empty,
            tenths: 0,
            unknown_2: 0,
            unknown_3: 0,
        },
    );
}

/// The buffs a pet gives its owner while in the team (`companions.toml` `[[pet_buffs]]`).
fn owner_cards(ctx: &Ctx<'_>, vnum: MonsterVnum) -> OwnerCards {
    OwnerCards::of(ctx.view::<Reads>().companions().pet_buffs(vnum))
}

/// The most buffs a team grants its owner at once: its pet's and its partner card's one.
const TEAM_CARDS: usize = OWNER_CARDS + 1;

/// The most companion-granted buffs [`sync_owner_buffs`] ends at once (those of a team before a reload included).
const RUNNING_CARDS: usize = 2 * TEAM_CARDS;

/// The cards `player`'s team grants it now: each living team member whose monster is defined gives its own — a pet
/// its owner buffs (`[[pet_buffs]]`), a transformed partner its card's buff (`[[partner_card]]` by the average rank).
fn granted(ctx: &Ctx<'_>, player: PlayerKey) -> [Option<CardId>; TEAM_CARDS] {
    let mut cards = [None; TEAM_CARDS];
    let mut count = 0;
    let mut add = |card: CardId| {
        if let Some(slot) = cards.get_mut(count) {
            *slot = Some(card);
            count += 1;
        }
    };
    let view = ctx.view::<Reads>();
    let Some(companions) = ctx.player(player).and_then(Player::companions) else {
        return cards;
    };
    for record in companions.team_members() {
        if !record.is_alive() || view.monster(record.vnum).is_none() {
            continue;
        }
        match record.at().kind {
            CompanionKind::Pet => owner_cards(ctx, record.vnum).iter().for_each(&mut add),
            CompanionKind::Partner if record.live.transformed => {
                if let Some(card) = crate::cards::owner_buff(ctx, player, record.at()) {
                    add(card);
                }
            }
            CompanionKind::Partner => {}
        }
    }
    cards
}

/// The cards `player`'s team grants it now (the reconciler's checker).
pub fn granted_cards(ctx: &Ctx<'_>, player: PlayerKey) -> impl Iterator<Item = CardId> {
    granted(ctx, player).into_iter().flatten()
}

/// Keeps the buffs `player`'s team grants it in step with its team (D123, D124): each buff a companion granted that
/// no living team member grants any more ends; each one it grants that does not run lands, at the owner's level, for
/// as long as the companion stays (`while_companion`: no end, not saved). Called whenever what the team grants may
/// have changed: a member placed (an entry, a summon, a revival), leaving the team, falling, a partner transforming or
/// turning back, a reload of the companion tables.
///
/// Source: reference server, the pet and partner buffs (no duration; added when the pet joins the team or the
/// partner uses its card, removed when it leaves, falls or turns back).
pub fn sync_owner_buffs(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let wanted = granted(ctx, player);
    let holder = Entity::Player(player);
    let mut running = [None::<CardId>; RUNNING_CARDS];
    if let Some(effects) = ctx.effects(holder) {
        let granted = effects.buffs().iter().filter(|buff| buff.while_companion);
        for (slot, buff) in running.iter_mut().zip(granted) {
            *slot = Some(buff.card);
        }
    }
    for card in running.into_iter().flatten() {
        if !wanted.contains(&Some(card)) {
            ctx.emit(Event::CardEndRequested { target: holder, card });
        }
    }
    let level = ctx.player(player).map_or(1, |p| p.levels.level);
    for card in wanted.into_iter().flatten() {
        if !running.contains(&Some(card)) {
            ctx.emit(Event::CardApplied {
                target: holder,
                card,
                caster: Some(holder),
                level,
                while_transformed: false,
                while_companion: true,
            });
        }
    }
}

/// At most this many owner buffs a pet gives (the reference data's pets give one).
const OWNER_CARDS: usize = 4;

/// A pet's few owner buffs, copied out of the view so the context can be changed while they are given.
struct OwnerCards([Option<CardId>; OWNER_CARDS]);

impl OwnerCards {
    fn of(cards: impl Iterator<Item = CardId>) -> Self {
        let mut out = [None; OWNER_CARDS];
        for (slot, card) in out.iter_mut().zip(cards) {
            *slot = Some(card);
        }
        Self(out)
    }

    fn iter(&self) -> impl Iterator<Item = CardId> + '_ {
        self.0.iter().flatten().copied()
    }
}

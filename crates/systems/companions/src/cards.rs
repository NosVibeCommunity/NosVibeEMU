//! Partner cards (task 6.5, D123; `docs/spec/companions/partner-cards.md`): a partner's specialist card transforms it
//! (`psl`, a bar, `pdelay`), gives its three learned skills (`pski`) and its look (`c_mode 2`, `in 2` again), and its
//! owner a buff by the skills' average rank; `psl 0` again turns it back (`psd`, `dpski`, its own look). A skill is
//! learned at agility 100 (`ps_op`, a bar, a rank rolled with the shard's generator); a transformed partner uses its
//! skills (`u_ps`): the checks are here, the hit is combat's ([`crate::skills::cast`]).
//!
//! The state is the record's ([`game_api::CompanionLive`]): never saved, kept across map changes. The card's progress
//! (agility, the learned skills with their ranks) is the card's (`items.lines`, D106).

use crate::{Reads, look, messages, skills, team};
use content::SkillKind;
use content::{Companions, ItemStats, Rank, View};
use game_api::items::{ItemEvent, ItemEventKind, ItemPlace, PartnerProgress, PartnerSkill};
use game_api::{CompanionBar, CompanionRef, Ctx, GameTime, MateKey, PacketError, Player, PlayerKey};
use ids::{CardId, ItemVnum, PartnerPart};
use packets::companions::{
    CardCooldown, CardSkillList, CardSkills, ClearCardSkills, MateBar, MateDance, MateMode, PartnerLearn,
    PartnerSkillUse, PartnerTransform,
};
use packets::entity::EntityRef;
use packets::monsters::NpcTag;
use packets::world::EntityOut;

/// The place of partner `slot`'s card.
#[must_use]
pub const fn card_place(slot: u8) -> ItemPlace {
    ItemPlace::Partner {
        mate: slot,
        part: PartnerPart::Specialist,
    }
}

/// The rank a roll in `0 .. Σ chance` falls on: the first rank whose running sum of chances is above it.
///
/// Source: reference server, the partner skill rank roll (a weighted bag of the ranks' chances).
#[must_use]
pub fn rank_of_roll(ranks: &[Rank], roll: u64) -> u8 {
    let mut sum = 0u64;
    for rank in ranks {
        sum += u64::from(rank.chance);
        if roll < sum {
            return rank.rank;
        }
    }
    ranks.last().map_or(1, |rank| rank.rank)
}

/// Rolls a rank with the shard's generator.
pub fn roll_rank(ctx: &mut Ctx<'_>, rules: &Companions) -> u8 {
    let ranks = &rules.doc().partner_cards.ranks;
    let total: u64 = ranks.iter().map(|rank| u64::from(rank.chance)).sum();
    let roll = ctx.rng().below(total.max(1));
    rank_of_roll(ranks, roll)
}

/// The card a skill's buff names at a rank ([`Companions::ranked_card`]: combat lands it so).
#[must_use]
pub fn ranked_card(card: CardId, rank: u8, rules: &Companions) -> CardId {
    rules.ranked_card(card, rank)
}

/// The skill a card of `upgrade_type` teaches in `slot`: the partner skill whose `upgrade_type` is the card's morph
/// and whose cast ID is the slot (the first by number).
///
/// Source: reference server, partner skill learning (`SkillType.PartnerSkill`, `UpgradeType` the card's morph,
/// `CastId` the slot).
#[must_use]
pub fn skill_of_slot(view: View<'_, Reads>, upgrade_type: u16, slot: u8) -> Option<ids::SkillVnum> {
    view.all_skills()
        .find(|skill| {
            skill.kind == SkillKind::Partner && skill.upgrade_type == upgrade_type && skill.cast_id == u16::from(slot)
        })
        .map(|skill| skill.id)
}

/// The team partner of `player`, its record's live state, its card and its mate.
struct Partner {
    at: CompanionRef,
    alive: bool,
    level: u8,
    transformed: bool,
    bar: Option<CompanionBar>,
    card_ready_at: Option<GameTime>,
    card: Option<(ItemVnum, PartnerProgress)>,
    mate: Option<MateKey>,
}

fn team_partner(ctx: &Ctx<'_>, player: PlayerKey) -> Option<Partner> {
    let p = ctx.player(player)?;
    let record = p.companions()?.team(game_api::CompanionKind::Partner)?;
    let at = record.at();
    let card = p
        .items()
        .get(card_place(at.slot))
        .map(|card| (card.vnum, card.partner()));
    Some(Partner {
        at,
        alive: record.is_alive(),
        level: record.level,
        transformed: record.live.transformed,
        bar: record.live.bar,
        card_ready_at: record.live.card_ready_at,
        card,
        mate: record.mate().filter(|&mate| ctx.mate(mate).is_some()),
    })
}

/// The record's live state (never saved: changing it does not mark the companions for the next save).
fn live_mut<'a>(ctx: &'a mut Ctx<'_>, player: PlayerKey, at: CompanionRef) -> Option<&'a mut game_api::CompanionLive> {
    ctx.player_mut(player)?.companion_live_mut(at)
}

/// The card's definition when it is a partner's card.
fn card_stats<'v>(view: View<'v, Reads>, vnum: ItemVnum) -> Option<&'v ItemStats> {
    view.item(vnum)
        .filter(|stats| stats.specialist.is_some_and(|card| card.partner))
}

/// Whole seconds from `now` until `ready`, rounded up (0 once it passed).
fn seconds_until(now: GameTime, ready: Option<GameTime>) -> u64 {
    ready.map_or(0, |ready| ready.millis_since(now).div_ceil(1000))
}

/// `psl <step>`: `0` starts the bar of the team partner's card (`pdelay`, the partner dances) or turns a transformed
/// partner back; `1` after the bar transforms it.
///
/// Refused, in the reference server's order: no partner in the team (nothing); no card ("Your partner is not wearing
/// a Specialist Card."); dead (nothing); the card's cooldown after turning back ("Partner Specialist Card is in
/// cooldown - n sec."). `1` without a bar that is over does nothing.
///
/// Source: reference server, the `psl` handler (its checks, `pdelay` with the transform guri type and `#psl^1`, the
/// mate dance) and the delayed action (the bar must be over).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `psl`; [`PacketError::NotNow`] for every refusal.
pub fn transform_request(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: PartnerTransform = game_api::decode(line)?;
    let partner = team_partner(ctx, player).ok_or(PacketError::NotNow)?;
    if partner.card.is_none() {
        messages::middle(ctx, player, messages::NO_CARD);
        return Err(PacketError::NotNow);
    }
    if !partner.alive {
        return Err(PacketError::NotNow);
    }
    let now = ctx.now();
    let cooling = seconds_until(now, partner.card_ready_at);
    if cooling > 0 {
        messages::middle(ctx, player, &messages::card_cooldown(cooling));
        return Err(PacketError::NotNow);
    }
    let mate = partner.mate.ok_or(PacketError::NotNow)?;
    if packet.step == 0 {
        if partner.transformed {
            turn_back(ctx, player, partner.at);
            return Ok(());
        }
        let bar_ms = ctx.view::<Reads>().companions().doc().partner_cards.bar_ms;
        let ready_at = now.plus_millis(u64::from(bar_ms));
        if let Some(live) = live_mut(ctx, player, partner.at) {
            live.bar = Some(CompanionBar::Transform { ready_at });
        }
        send_bar(ctx, player, mate, bar_ms, MateBar::TRANSFORMING, "#psl^1");
        return Ok(());
    }
    let over = matches!(partner.bar, Some(CompanionBar::Transform { ready_at }) if ready_at <= now);
    if !over || partner.transformed {
        return Err(PacketError::NotNow);
    }
    transform(ctx, player, partner.at, mate);
    Ok(())
}

/// `pdelay` to the owner and the mate's dance to the map.
fn send_bar(ctx: &mut Ctx<'_>, player: PlayerKey, mate: MateKey, delay_ms: u32, kind: u8, answer: &str) {
    ctx.send(player, &MateBar { delay_ms, kind, answer });
    let id = ctx.mate(mate).map_or(0, |m| m.client_id().get());
    if let Some(audience) = ctx.player(player).and_then(|p| team::owner_audience(p, player)) {
        ctx.broadcast(audience, &MateDance::of(id));
    }
}

/// Transforms `player`'s partner `at` standing as `mate` with its card: its skills' cooldowns reset, its sheet with the
/// card, `cond`, `c_mode 2` to the map, `pski`, its window, `out 2` and `in 2` again (its card's form), the party
/// list; its owner gets the card's buff by the average rank of its learned skills.
///
/// Source: reference server, the mate specialist transform event (that order; the owner buff `card + average rank −
/// 1`, the average of the three ranks at least 1).
fn transform(ctx: &mut Ctx<'_>, player: PlayerKey, at: CompanionRef, mate: MateKey) {
    if let Some(live) = live_mut(ctx, player, at) {
        live.transformed = true;
        live.bar = None;
        live.skill_ready_at = [None; game_api::COMPANION_SKILLS];
    }
    crate::sheet::rebuild(ctx, mate);
    redraw(ctx, player, at, mate);
    send_card_skills(ctx, player, at);
    look::send_window(ctx, player, at);
    look::send_party(ctx, player);
    skills::sync_owner_buffs(ctx, player);
}

/// The owner's buff of `player`'s partner `at`'s card: `[[partner_card]]` by the card's look, by the average rank.
pub(crate) fn owner_buff(ctx: &Ctx<'_>, player: PlayerKey, at: CompanionRef) -> Option<CardId> {
    let card = ctx.player(player)?.items().get(card_place(at.slot))?;
    let view = ctx.view::<Reads>();
    let morph = u16::try_from(view.item_attributes(card.vnum)?.morph).ok()?;
    let ranks: u16 = card
        .partner()
        .skills
        .iter()
        .flatten()
        .map(|skill| u16::from(skill.rank))
        .sum();
    view.companions().partner_owner_buff(morph, ranks)
}

/// `cond`, `c_mode 2` to the map, `out 2` and `in 2` again (its new form).
fn redraw(ctx: &mut Ctx<'_>, player: PlayerKey, at: CompanionRef, mate: MateKey) {
    team::send_condition(ctx, player, mate);
    let Some(id) = ctx.mate(mate).map(|m| m.client_id().get()) else {
        return;
    };
    let morph = look_of(ctx, player, at);
    let Some(audience) = ctx.player(player).and_then(|p| team::owner_audience(p, player)) else {
        return;
    };
    ctx.broadcast(
        audience,
        &MateMode {
            kind: NpcTag,
            id,
            morph,
            unknown_3: 0,
            unknown_4: 0,
        },
    );
    ctx.broadcast(
        audience,
        &EntityOut {
            entity: EntityRef::npc(id),
        },
    );
    look::send_in(ctx, audience, mate);
}

/// The form a partner shows: its card's look while transformed, else its skin, else `-1`.
#[must_use]
pub fn look_of(ctx: &Ctx<'_>, player: PlayerKey, at: CompanionRef) -> i32 {
    let Some(p) = ctx.player(player) else {
        return -1;
    };
    let Some(record) = p.companions().and_then(|c| c.get(at)) else {
        return -1;
    };
    if record.live.transformed
        && let Some(card) = p.items().get(card_place(at.slot))
        && let Some(attributes) = ctx.view::<Reads>().item_attributes(card.vnum)
        && attributes.morph > 0
    {
        return attributes.morph;
    }
    look::morph(record)
}

/// `pski` with the learned skills of `player`'s partner `at`'s card (by slot).
pub fn send_card_skills(ctx: &mut Ctx<'_>, player: PlayerKey, at: CompanionRef) {
    let progress = ctx
        .player(player)
        .and_then(|p| p.items().get(card_place(at.slot)))
        .map(game_api::items::ItemInstance::partner)
        .unwrap_or_default();
    let mut skills = [0u32; game_api::COMPANION_SKILLS];
    let mut count = 0;
    for skill in progress.skills.iter().flatten() {
        if let Some(entry) = skills.get_mut(count) {
            *entry = u32::from(skill.skill.get());
            count += 1;
        }
    }
    ctx.send(
        player,
        &CardSkills {
            skills: CardSkillList(skills.get(..count).unwrap_or_default()),
        },
    );
}

/// Turns `player`'s transformed partner `at` back: its owner's card buff ends, the card's cooldown starts (`psd`),
/// "Partner Specialist transformation in cooldown: n sec." in red, `cond`, `c_mode 2 -1`, `dpski`, its window, `out 2`
/// and `in 2`, the party list. Its own skills stay (the reference server's turning back clears them: not copied).
///
/// Source: reference server, the mate specialist untransform event (that order, the 30 s cooldown: content).
pub fn turn_back(ctx: &mut Ctx<'_>, player: PlayerKey, at: CompanionRef) {
    turn_back_with(ctx, player, at, true);
}

/// Turns `player`'s transformed partner `at` back ([`turn_back`]: its owner's buff ends, its card's skills leave the
/// bar) when the card it wears is no longer a partner card (a reload changed or removed it). Whether it turned back.
///
/// Source: reference server, the partner card taken off (the partner turned back); D67 (live state follows a reload).
pub fn turn_back_without_card(ctx: &mut Ctx<'_>, player: PlayerKey, at: CompanionRef) -> bool {
    let transformed = ctx
        .player(player)
        .and_then(Player::companions)
        .and_then(|c| c.get(at))
        .is_some_and(|record| record.live.transformed);
    if !transformed || wears_card(ctx, player, at) {
        return false;
    }
    turn_back(ctx, player, at);
    true
}

/// Whether `player`'s partner `at` wears a card the version defines as a partner card.
#[must_use]
pub fn wears_card(ctx: &Ctx<'_>, player: PlayerKey, at: CompanionRef) -> bool {
    ctx.player(player)
        .and_then(|p| p.items().get(card_place(at.slot)))
        .is_some_and(|card| card_stats(ctx.view::<Reads>(), card.vnum).is_some())
}

/// [`turn_back`]; `redraw` false when the partner is leaving the team: neither its sheet, `cond`, `c_mode`, `out 2` and
/// `in 2` nor its window and the party list (the leave sends its single `out 2`, the windows and the party list, so
/// the partner does not flash back on the map before it goes).
fn turn_back_with(ctx: &mut Ctx<'_>, player: PlayerKey, at: CompanionRef, redraw_it: bool) {
    let cooldown_ms = ctx.view::<Reads>().companions().doc().partner_cards.cooldown_ms;
    let ready_at = ctx.now().plus_millis(u64::from(cooldown_ms));
    let Some(live) = live_mut(ctx, player, at) else {
        return;
    };
    if !live.transformed {
        return;
    }
    live.transformed = false;
    live.bar = None;
    live.card_ready_at = Some(ready_at);
    live.skill_ready_at = [None; game_api::COMPANION_SKILLS];
    skills::sync_owner_buffs(ctx, player);
    let seconds = cooldown_ms.div_ceil(1000);
    team::tell_chat(ctx, player, &messages::stay_time(seconds));
    let mate = ctx
        .player(player)
        .and_then(Player::companions)
        .and_then(|c| c.get(at))
        .and_then(game_api::Companion::mate)
        .filter(|&mate| ctx.mate(mate).is_some());
    if redraw_it && let Some(mate) = mate {
        crate::sheet::rebuild(ctx, mate);
        redraw(ctx, player, at, mate);
    }
    ctx.send(player, &ClearCardSkills { mode: 0 });
    if redraw_it {
        look::send_window(ctx, player, at);
        if mate.is_some() {
            look::send_party(ctx, player);
        }
    }
    ctx.send(player, &CardCooldown { seconds });
}

/// `ps_op <partner slot> <skill slot> <option>`: option `0` starts the learning bar of the card skill of `slot`
/// (`pdelay` with `#ps_op^<partner>^<slot>^1`); `1` after the bar learns it: the skill of the slot at a rank rolled
/// with the shard's generator, the card's agility back to 0, `pski`, the window, "Your partner has learned a new
/// skill!".
///
/// Refused (a message box), in the reference server's order: the partner not in the team ("You don't have a partner
/// with you."); dead, a slot above 2 (nothing); no card ("Your partner is not wearing a Specialist Card."); transformed
/// ("Your partner is already wearing a Specialist Card!"); below the learning level ("Your partner level is too
/// low!"); agility below its most, but for a game master ("Your partner needs more agility points!"); the slot
/// learned already (nothing).
///
/// Source: reference server, the partner specialist skill event and its packet handler.
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `ps_op`; [`PacketError::NotNow`] for every refusal.
pub fn learn(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: PartnerLearn = game_api::decode(line)?;
    let partner = team_partner(ctx, player)
        .filter(|partner| partner.at.slot == packet.partner)
        .ok_or_else(|| {
            messages::modal(ctx, player, messages::NO_PARTNER);
            PacketError::NotNow
        })?;
    if !partner.alive || usize::from(packet.slot) >= game_api::COMPANION_SKILLS {
        return Err(PacketError::NotNow);
    }
    let Some((vnum, progress)) = partner.card else {
        messages::modal(ctx, player, messages::NO_CARD);
        return Err(PacketError::NotNow);
    };
    if partner.transformed {
        messages::modal(ctx, player, messages::WEARING_CARD);
        return Err(PacketError::NotNow);
    }
    let view = ctx.view::<Reads>();
    let cards = &view.companions().doc().partner_cards;
    if partner.level < cards.learn_level {
        messages::modal(ctx, player, messages::LEVEL_TOO_LOW);
        return Err(PacketError::NotNow);
    }
    let gm = ctx.player(player).is_some_and(|p| p.role().is_game_master());
    if progress.agility < cards.max_agility && !gm {
        messages::modal(ctx, player, messages::NEED_AGILITY);
        return Err(PacketError::NotNow);
    }
    if progress
        .skills
        .get(usize::from(packet.slot))
        .is_some_and(Option::is_some)
    {
        return Err(PacketError::NotNow);
    }
    let now = ctx.now();
    if packet.option == 0 {
        let bar_ms = cards.learn_bar_ms;
        let ready_at = now.plus_millis(u64::from(bar_ms));
        if let Some(live) = live_mut(ctx, player, partner.at) {
            live.bar = Some(CompanionBar::Learn {
                slot: packet.slot,
                ready_at,
            });
        }
        let mate = partner.mate.ok_or(PacketError::NotNow)?;
        let answer = format!("#ps_op^{}^{}^1", packet.partner, packet.slot);
        send_bar(ctx, player, mate, bar_ms, MateBar::IDENTIFYING, &answer);
        return Ok(());
    }
    let over =
        matches!(partner.bar, Some(CompanionBar::Learn { slot, ready_at }) if slot == packet.slot && ready_at <= now);
    if !over {
        return Err(PacketError::NotNow);
    }
    if let Some(live) = live_mut(ctx, player, partner.at) {
        live.bar = None;
    }
    let upgrade_type = card_stats(view, vnum)
        .and_then(|stats| stats.specialist)
        .map_or(0, |card| card.morph);
    let skill = skill_of_slot(view, upgrade_type, packet.slot).ok_or(PacketError::NotNow)?;
    let rank = roll_rank(ctx, view.companions());
    let mut learned = progress;
    if let Some(entry) = learned.skills.get_mut(usize::from(packet.slot)) {
        *entry = Some(PartnerSkill { skill, rank });
    }
    learned.agility = 0;
    write_progress(ctx, player, partner.at.slot, learned, "client ps_op");
    // Untransformed: `dpski` (the reference server's skill list of a partner not using its card).
    ctx.send(player, &ClearCardSkills { mode: 0 });
    look::send_window(ctx, player, partner.at);
    messages::modal(ctx, player, messages::NEW_SKILL);
    Ok(())
}

/// Writes partner `slot`'s card progress and logs its item event (`changed`).
pub fn write_progress(ctx: &mut Ctx<'_>, player: PlayerKey, slot: u8, progress: PartnerProgress, source: &str) {
    let now = ctx.now();
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    let Some(card) = p.items_mut().get_mut(card_place(slot)) else {
        return;
    };
    card.set_partner(progress);
    let (item, vnum, amount) = (card.id, card.vnum, card.amount);
    let ranks: Vec<String> = progress
        .skills
        .iter()
        .map(|skill| skill.map_or_else(|| "null".to_owned(), |s| format!("[{},{}]", s.skill.get(), s.rank)))
        .collect();
    p.items_mut().log(ItemEvent {
        at: now,
        kind: ItemEventKind::Changed,
        item: Some(item),
        vnum,
        amount,
        source: source.into(),
        detail: Some(format!("{{\"agility\":{},\"skills\":[{}]}}", progress.agility, ranks.join(",")).into()),
    });
}

/// `u_ps <mate> <target kind> <target> <slot> <x> <y>`: a transformed partner uses its card skill of `slot`.
///
/// Checked here before anything is paid (D116: the client's order, the server's state), in the reference server's
/// order: a slot of the card's three; the mate is the player's own partner on its map, transformed; its owner alive
/// and visible, the partner alive, not resting, no state keeping it from attacking (then its `cond 2`:
/// [`crate::fight::may_attack`]); the card it wears still a partner card, its slot holding a learned skill whose
/// definition the content has; its cooldown is
/// over; the partner has its MP; the aim ([`skills::aim`]: a living monster not of the fixed race within reach, with a
/// dash's walkable cell; an ally for a skill that buffs allies). Accepted, the skill's cooldown starts and the hit
/// goes to combat ([`skills::cast`]) with the rank's scale of its effect values.
///
/// Source: reference server, the `u_ps` handler (its checks and their order; the MP paid once accepted).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `u_ps`; [`PacketError::NotNow`] for every refusal.
pub fn use_skill(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: PartnerSkillUse = game_api::decode(line)?;
    let slot = usize::from(packet.slot);
    if slot >= game_api::COMPANION_SKILLS {
        return Err(PacketError::NotNow);
    }
    let mate = look::own_mate(ctx.world(), player, packet.mate).ok_or(PacketError::NotNow)?;
    let (at, transformed) = ctx
        .world()
        .mate_record(mate)
        .map(|(_, record)| (record.at(), record.live.transformed))
        .ok_or(PacketError::NotNow)?;
    if at.kind != game_api::CompanionKind::Partner || !transformed || !crate::fight::may_attack(ctx, player, mate) {
        return Err(PacketError::NotNow);
    }
    let (ready, mp) = ctx
        .world()
        .mate_record(mate)
        .map(|(_, record)| (record.live.skill_ready_at, record.mp))
        .ok_or(PacketError::NotNow)?;
    // The card still a partner card (`live.transformed` alone is not trusted).
    let learned = ctx
        .player(player)
        .and_then(|p| p.items().get(card_place(at.slot)))
        .filter(|card| card_stats(ctx.view::<Reads>(), card.vnum).is_some())
        .and_then(|card| card.partner().skills.get(slot).copied().flatten())
        .ok_or(PacketError::NotNow)?;
    let now = ctx.now();
    if ready.get(slot).copied().flatten().is_some_and(|ready| ready > now) {
        return Err(PacketError::NotNow);
    }
    let view = ctx.view::<Reads>();
    let def = view.skill(learned.skill).ok_or(PacketError::NotNow)?;
    if mp < u32::from(def.mp_cost) {
        return Err(PacketError::NotNow);
    }
    let aim = skills::aim(ctx, mate, def, packet.target_kind, packet.target, (packet.x, packet.y))
        .ok_or(PacketError::NotNow)?;
    let scale = view
        .companions()
        .rank(learned.rank)
        .map_or(content::Decimal::from_ten_thousandths(content::Decimal::ONE), |rank| {
            rank.scale
        });
    let cooldown = u64::from(def.cooldown) * 100;
    if let Some(entry) = live_mut(ctx, player, at).and_then(|live| live.skill_ready_at.get_mut(slot)) {
        *entry = Some(now.plus_millis(cooldown));
    }
    skills::cast(
        ctx,
        skills::Cast {
            mate,
            skill: learned.skill,
            aim,
            rank: Some(learned.rank),
            scale,
        },
    );
    Ok(())
}

/// The cooldowns of `player`'s team partner that are over: `psr <slot>` for each, cleared.
///
/// Source: reference server, a partner skill's cooldown reset packet.
pub fn send_ready(ctx: &mut Ctx<'_>, player: PlayerKey, at: CompanionRef, now: GameTime) {
    let Some(live) = live_mut(ctx, player, at) else {
        return;
    };
    let mut over = [false; game_api::COMPANION_SKILLS];
    for (entry, done) in live.skill_ready_at.iter_mut().zip(over.iter_mut()) {
        if entry.is_some_and(|ready| ready <= now) {
            *entry = None;
            *done = true;
        }
    }
    let kind = at.kind;
    for (slot, done) in (0u8..).zip(over) {
        if !done {
            continue;
        }
        match kind {
            game_api::CompanionKind::Partner => {
                ctx.send(player, &packets::companions::CardSkillReady { slot });
            }
            game_api::CompanionKind::Pet => {
                ctx.send(player, &packets::companions::PetSkillReady { unknown_0: 0 });
            }
        }
    }
}

/// `player`'s partner leaves the team transformed (sent back, removed, fallen to the kennel): it turns back first, so a
/// kennel partner is never transformed, without being drawn again (the leave takes it off the map).
///
/// Source: reference server, the mate leave team event (the mate off the map first, then its card taken off).
pub fn on_leave_team(ctx: &mut Ctx<'_>, player: PlayerKey, at: CompanionRef) {
    let transformed = ctx
        .player(player)
        .and_then(Player::companions)
        .and_then(|c| c.get(at))
        .is_some_and(|record| record.live.transformed);
    if transformed {
        turn_back_with(ctx, player, at, false);
    }
}

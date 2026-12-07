//! `sl`: the bar, transforming and turning back (`docs/spec/specialists/transformation.md`).

use crate::{Reads, messages, points, timing};
use content::{Element, ItemAttributes, ItemStats, View};
use game_api::items::ItemInstance;
use game_api::{Audience, Ctx, Entity, Event, PacketError, Player, PlayerKey, Transformation};
use ids::{CardId, EquipSlot, ItemKind};
use packets::chat::ChatColor;
use packets::entity::EntityRef;
use packets::monsters::EntityEffect;
use packets::movement::RestState;
use packets::specialists::{Delay, DrainMark, EntityAnimation, SpecialistCooldown, SpecialistRequest, TransformBar};

/// Why a transformation ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// `sl 0` while transformed.
    Asked,
    /// Both point pools are empty (the drain).
    NoPoints,
    /// The card it transformed with is no longer worn (a game master's command, a reload).
    CardGone,
    /// An effect's `AbortTransformation`, a game master, a reconciler.
    Aborted,
}

/// A refusal of `sl 0` or `sl 1`: what the player is told, and whether the map sees the dancing end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Nothing is said or sent.
    Silent,
    /// The dancing ends (`guri 6`), nothing is said.
    EndDancing,
    /// A message in the middle of the screen, then the dancing ends.
    Middle(&'static str, bool),
    /// A chat line, then the dancing ends.
    Chat(&'static str, bool),
    /// The cooldown's message with its seconds, then (at `sl 1`) the dancing ends.
    Cooldown(u64, bool),
}

/// What a transformation needs to know of the worn card's definition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CardDef<'c> {
    /// Its stats.
    pub stats: &'c ItemStats,
    /// Its attributes.
    pub attributes: &'c ItemAttributes,
}

/// The worn card, if any, and its definition when it is a player's specialist card of the content.
fn worn_card<'p, 'c>(view: View<'c, Reads>, player: &'p Player) -> Option<(&'p ItemInstance, Option<CardDef<'c>>)> {
    let card = player.items().worn_in(EquipSlot::Specialist)?;
    let def = view
        .item(card.vnum)
        .zip(view.item_attributes(card.vnum))
        .filter(|(stats, _)| stats.kind == ItemKind::Specialist && stats.specialist.is_some())
        .map(|(stats, attributes)| CardDef { stats, attributes });
    Some((card, def))
}

/// The look a card gives: its item `morph` (D108). `None` for one that gives none (negative or 0, or past `u16`).
#[must_use]
pub fn card_morph(attributes: &ItemAttributes) -> Option<u16> {
    u16::try_from(attributes.morph).ok().filter(|&morph| morph > 0)
}

/// Whether `player` holds a debuff.
fn has_debuff(ctx: &Ctx<'_>, player: PlayerKey) -> bool {
    ctx.effects(Entity::Player(player))
        .is_some_and(|effects| effects.buffs().iter().any(|buff| buff.bad))
}

/// The player's reputation icon, when the world knows it. Reputation ranks are game data of a later phase (presence
/// sends icon 0): until then the card's reputation level is not checked (`transformation.md`, question 1).
const fn reputation_icon(_player: &Player) -> Option<u8> {
    None
}

/// The seconds left of the cooldown after turning back, as the reference server shows them (whole seconds, rounded
/// down).
fn cooldown_left(player: &Player, now: game_api::GameTime) -> Option<u64> {
    player
        .fight
        .specialist_ready
        .filter(|&ready| ready > now)
        .map(|ready| ready.millis_since(now) / 1000)
}

/// The checks `sl 0` and `sl 1` share, after the card and life (reference server, the transform packet handler, in its
/// order): a debuff held; on a vehicle (none yet); morphed by something else (none yet). Sitting is not a refusal:
/// the player stands up first.
fn shared_checks(ctx: &Ctx<'_>, player: PlayerKey) -> Result<(), Refusal> {
    if has_debuff(ctx, player) {
        return Err(Refusal::Middle(messages::DEBUFF, true));
    }
    Ok(())
}

/// The checks of `sl 1` once its bar is over (reference server, the transform event handler, in its order): casting
/// (silent); a partner's card; a skill still cooling down; the reputation level; the fairy's element; the cooldown.
///
/// # Errors
/// The [`Refusal`].
pub fn transform_checks(
    player: &Player,
    card: CardDef<'_>,
    fairy: Option<Element>,
    now: game_api::GameTime,
) -> Result<(), Refusal> {
    if player.fight.cast.is_some() {
        return Err(Refusal::Silent);
    }
    let specialist = card.stats.specialist.unwrap_or_default();
    if specialist.partner {
        return Err(Refusal::EndDancing);
    }
    if player.fight.cooldowns.iter().any(|cooldown| cooldown.ready > now) {
        return Err(Refusal::Middle(messages::SKILLS_LOADING, true));
    }
    if reputation_icon(player).is_some_and(|icon| icon < card.stats.reputation_level) {
        return Err(Refusal::Middle(messages::LOW_REPUTATION, true));
    }
    if fairy.is_some_and(|fairy| !specialist.accepts_fairy(fairy)) {
        return Err(Refusal::Middle(messages::FAIRY_ELEMENT, true));
    }
    if let Some(seconds) = cooldown_left(player, now) {
        return Err(Refusal::Cooldown(seconds, true));
    }
    Ok(())
}

/// The element of the fairy `player` wears, if it wears one the content knows.
fn fairy_element(view: View<'_, Reads>, player: &Player) -> Option<Element> {
    let fairy = player.items().worn_in(EquipSlot::Fairy)?;
    view.item(fairy.vnum)
        .and_then(|stats| stats.element)
        .map(|element| element.element)
}

/// `sl <type> ...` (see [`SpecialistRequest`]).
///
/// Source: reference server, the transform packet handler: no card worn (message); dead or sealed (silent); `sl 10`
/// spends points; sitting stands up; a debuff (message, dancing ends); a vehicle; another morph; transformed: casting or
/// a skill in the last 3 s (silent), else turn back; the cooldown (message); a skill in the last 2 s (silent); `sl 1`
/// transforms once the bar is over ([`transform_checks`] first), `sl 0` starts the bar (`delay` to the player, `guri
/// 2` to the map).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not an `sl`; [`PacketError::NotNow`] for a player on no map and every
/// refusal.
pub fn request(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: SpecialistRequest = game_api::decode(line)?;
    let now = ctx.now();
    let view = ctx.view::<Reads>();
    let times = *view.specialists().transform();
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    let instance = p.instance().ok_or(PacketError::NotNow)?;
    let Some((card, def)) = worn_card(view, p) else {
        messages::middle(ctx, player, messages::NO_CARD);
        return Err(PacketError::NotNow);
    };
    let (card_id, vnum, destroyed) = (card.id, card.vnum, card.specialist().destroyed);
    if p.fight.is_dead() {
        return Err(PacketError::NotNow);
    }
    if packet.kind == SpecialistRequest::SPEND {
        return spend_points(ctx, player, &packet);
    }
    if p.flags.sitting {
        stand_up(ctx, player, instance);
    }
    if let Err(refusal) = shared_checks(ctx, player) {
        refuse(ctx, player, &refusal);
        return Err(PacketError::NotNow);
    }
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    let since_skill = p.fight.last_skill.map(|at| now.millis_since(at));
    let within = |ms: u64| since_skill.is_some_and(|since| since < ms);
    if p.specialist.is_some() {
        if p.fight.cast.is_some() || within(u64::from(times.turn_back_after_skill_ms)) {
            return Err(PacketError::NotNow);
        }
        turn_back(ctx, player, Why::Asked);
        return Ok(());
    }
    // A destroyed card (D138) never transforms: neither its bar nor `sl 1` (ours: the reference cannot wear one).
    if destroyed {
        refuse(ctx, player, &Refusal::Middle(messages::CARD_DESTROYED, true));
        return Err(PacketError::NotNow);
    }
    if let Some(seconds) = cooldown_left(p, now) {
        refuse(ctx, player, &Refusal::Cooldown(seconds, false));
        return Err(PacketError::NotNow);
    }
    if since_skill.is_some_and(|since| since <= u64::from(times.after_skill_ms)) {
        return Err(PacketError::NotNow);
    }
    if packet.kind == SpecialistRequest::TRANSFORM {
        let over = p
            .fight
            .specialist_bar
            .is_some_and(|started| now.millis_since(started) >= u64::from(times.bar_ms));
        if !over {
            return Err(PacketError::NotNow);
        }
        // The bar is spent once `sl 1` comes after it, transformed or refused: a later `sl 1` needs a new bar.
        //
        // Source: reference server, the bar's delayed action (it runs once).
        if let Some(p) = ctx.player_mut(player) {
            p.fight.specialist_bar = None;
        }
        let Some(p) = ctx.player(player) else {
            return Err(PacketError::NotNow);
        };
        let Some(def) = def else {
            // An inert card (its definition removed, or no longer a player's card): nothing to transform into.
            refuse(ctx, player, &Refusal::EndDancing);
            return Err(PacketError::NotNow);
        };
        let fairy = fairy_element(view, p);
        if let Err(refusal) = transform_checks(p, def, fairy, now) {
            refuse(ctx, player, &refusal);
            return Err(PacketError::NotNow);
        }
        let Some(morph) = card_morph(def.attributes) else {
            refuse(ctx, player, &Refusal::EndDancing);
            return Err(PacketError::NotNow);
        };
        transform(ctx, player, card_id, vnum, morph);
        return Ok(());
    }
    if packet.kind != SpecialistRequest::BAR {
        return Err(PacketError::NotNow);
    }
    start_bar(ctx, player, instance, times.bar_ms);
    Ok(())
}

/// The bar starts: `delay <ms> 3 #sl^1` to the player, `guri 2 1 <id> 0` to the map.
fn start_bar(ctx: &mut Ctx<'_>, player: PlayerKey, instance: game_api::MapInstanceId, ms: u32) {
    let now = ctx.now();
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    p.fight.specialist_bar = Some(now);
    let character = p.character();
    let seen = crate::points::is_seen(p);
    ctx.send(
        player,
        &Delay {
            ms,
            kind: Delay::TRANSFORMING,
            argument: Delay::TRANSFORM_ARGUMENT,
        },
    );
    let audience = if seen {
        Audience::Map(instance)
    } else {
        Audience::Player(player)
    };
    ctx.broadcast(audience, &TransformBar::of(character));
}

/// The player stands up before the bar (reference server: the transform handler's rest).
fn stand_up(ctx: &mut Ctx<'_>, player: PlayerKey, instance: game_api::MapInstanceId) {
    let now = ctx.now();
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    p.flags.sitting = false;
    p.set_rested_at(Some(now));
    let state = RestState {
        entity: EntityRef::player(p.character()),
        sitting: false,
    };
    let audience = if p.flags.invisible {
        Audience::Player(player)
    } else {
        Audience::Map(instance)
    };
    ctx.broadcast(audience, &state);
}

/// Tells the player why `sl` was refused, and ends the dancing on its map when the refusal does.
fn refuse(ctx: &mut Ctx<'_>, player: PlayerKey, refusal: &Refusal) {
    let end_dancing = match refusal {
        Refusal::Silent => false,
        Refusal::EndDancing => true,
        Refusal::Middle(text, end) => {
            messages::middle(ctx, player, text);
            *end
        }
        Refusal::Chat(text, end) => {
            messages::say(ctx, player, ChatColor::YELLOW, text);
            *end
        }
        Refusal::Cooldown(seconds, end) => {
            messages::middle(ctx, player, messages::in_cooldown(*seconds).as_str());
            *end
        }
    };
    if end_dancing {
        broadcast_end_dancing(ctx, player);
    }
}

/// `guri 6 1 <id> 0 0` to the player's map: its dancing ends.
fn broadcast_end_dancing(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(p) = ctx.player(player) else {
        return;
    };
    let packet = EntityAnimation::end_dancing(p.character());
    if let Some(audience) = crate::points::audience(p, player) {
        ctx.broadcast(audience, &packet);
    }
}

/// `sl 10 0 0 <card> <attack> <defence> <element> <hp>`: spends points on the worn card it is transformed with
/// (`docs/spec/specialists/points.md` §4). Refused untransformed or for another card (the transport number `slinfo`
/// sent: the card's instance number) with the reference's message; refused silently for a negative value or more
/// points than the card has free (its level's and upgrade's, `specialists.toml` `[free_points]`, less what it spent).
/// Spent: the card's progress, its item event `changed`, [`Event::ItemChanged`] (the sheet rebuilt with the new
/// levels, `slinfo`), then "Points set." in the middle of the screen.
///
/// Source: reference server, the transform packet handler's type 10 (its checks in that order; the points added to
/// what the card spent; the sheet, `slinfo` and the message).
///
/// # Errors
/// [`PacketError::NotNow`] for every refusal.
pub fn spend_points(ctx: &mut Ctx<'_>, player: PlayerKey, packet: &SpecialistRequest) -> Result<(), PacketError> {
    let rules = ctx.view::<Reads>().specialists();
    let now = ctx.now();
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    let card = p.specialist.as_deref().and_then(|t| {
        p.items()
            .worn_in(EquipSlot::Specialist)
            .filter(|card| card.id == t.card)
    });
    let card = card.filter(|card| packet.card.and_then(|n| u64::try_from(n).ok()) == Some(card.id.get()));
    let Some(card) = card else {
        messages::middle(ctx, player, messages::USE_NEEDED);
        return Err(PacketError::NotNow);
    };
    let wanted = [packet.attack, packet.defence, packet.element, packet.hp].map(|value| value.unwrap_or(0));
    if wanted.iter().any(|&value| value < 0) {
        return Err(PacketError::NotNow);
    }
    let wanted = wanted.map(|value| u16::try_from(value).unwrap_or(0));
    let mut progress = card.specialist();
    let free = rules
        .free_points(progress.level, card.upgrade)
        .saturating_sub(progress.spent_total());
    let asked: u32 = wanted.iter().map(|&value| u32::from(value)).sum();
    if asked > free {
        return Err(PacketError::NotNow);
    }
    for (spent, add) in progress.points.iter_mut().zip(wanted) {
        *spent = spent.saturating_add(add);
    }
    let (instance, vnum, amount) = (card.id, card.vnum, card.amount);
    let Some(p) = ctx.player_mut(player) else {
        return Err(PacketError::NotNow);
    };
    if let Some(card) = p
        .items_mut()
        .get_mut(game_api::items::ItemPlace::Worn(EquipSlot::Specialist))
    {
        card.set_specialist(progress);
    }
    let [a, d, e, h] = progress.points;
    p.items_mut().log(game_api::items::ItemEvent {
        at: now,
        kind: game_api::items::ItemEventKind::Changed,
        item: Some(instance),
        vnum,
        amount,
        source: "packet sl 10".into(),
        detail: Some(format!("{{\"points\":[{a},{d},{e},{h}]}}").into()),
    });
    ctx.emit(Event::ItemChanged { player, instance });
    messages::middle(ctx, player, messages::POINTS_SET);
    Ok(())
}

/// Transforms `player` with its worn card `card` (definition `vnum`, look `morph`): the bar ends, the transformation
/// starts, `sp`, then [`Event::Transformed`] (presence's `c_mode`, this system's animation and effect, the sheet, the
/// skill list, the buffs of a specialist change, the wings' buff).
///
/// Source: reference server, the transform event handler (its packet order: `sp`, `c_mode`, the end of the dancing,
/// `lev`, the effect, `stat`, `sc`, `cond`, `ski`, the quick list, the wings).
pub fn transform(ctx: &mut Ctx<'_>, player: PlayerKey, card: ids::ItemInstanceId, vnum: ids::ItemVnum, morph: u16) {
    let now = ctx.now();
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    p.fight.specialist_bar = None;
    p.specialist = Some(Box::new(Transformation::new(card, vnum, morph, now)));
    points::send(ctx, player);
    ctx.emit(Event::Transformed { player });
}

/// Turns `player` back: the transformation ends (its drain with it), the cooldown starts, then
/// [`Event::TurnedBack`] (the look, the sheet, the skill list, the buffs) and the cooldown's `sd`.
///
/// Source: reference server, the untransform event handler (`scp 0` while draining; the chat line and `sd 10`;
/// `c_mode` and the animation to the map).
pub fn turn_back(ctx: &mut Ctx<'_>, player: PlayerKey, why: Why) {
    let now = ctx.now();
    let cooldown = u64::from(ctx.view::<Reads>().specialists().transform().cooldown_ms);
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    let Some(transformation) = p.specialist.take() else {
        return;
    };
    p.fight.specialist_ready = Some(now.plus_millis(cooldown));
    if transformation.drain_at.is_some() {
        ctx.send(player, &DrainMark { draining: false });
        points::send(ctx, player);
    }
    if why == Why::NoPoints {
        messages::middle(ctx, player, messages::NO_POINTS);
    }
    ctx.emit(Event::TurnedBack { player });
}

/// On [`Event::Transformed`]: the end of the dancing and the transform effect to the map, then the buffs its card
/// gives while transformed ([`kept_cards`]: its wings design's, D114; its upgrade's at +18 to +20 and the +20
/// blessing, D139), cast by the player at its level, lasting while it stays transformed (no end, kept on death, ended
/// on turning back); they land after the buffs a specialist change ends ([`Event::CardApplied`] follows every
/// subscriber of this event).
///
/// Source: reference server, the transform handler (the end of the dancing, the effect, the blessing's BCards, the
/// upgrade's buff, then the wings' buffs last, permanent: removed on turning back).
pub fn on_transformed(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::Transformed { player } = *event else {
        return;
    };
    broadcast_end_dancing(ctx, player);
    let Some(p) = ctx.player(player) else {
        return;
    };
    let effect = EntityEffect {
        entity: EntityRef::player(p.character()),
        effect: timing::TRANSFORM_EFFECT,
    };
    if let Some(audience) = crate::points::audience(p, player) {
        ctx.broadcast(audience, &effect);
    }
    land_kept(ctx, player);
}

/// On [`Event::ItemChanged`] of the card a player is transformed with (a wings item, a gem, `sp.set`): the buffs it
/// gives while transformed that do not run yet land; the buffs system ends those it no longer gives.
pub fn on_card_changed_progress(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::ItemChanged { player, instance } = *event else {
        return;
    };
    if ctx
        .player(player)
        .and_then(|p| p.specialist.as_deref())
        .is_some_and(|t| t.card == instance)
    {
        land_kept(ctx, player);
    }
}

/// The most buffs a transformation keeps running (a wings design's, the upgrade's, the blessing) that land at once.
pub const KEPT_CARDS: usize = 10;

/// The buffs `player`'s transformation keeps running: those of `Specialists::transformed_cards` for the card it
/// transformed with (its wings design, upgrade and gem), each once, on the stack. Empty when it is not transformed.
#[must_use]
pub fn kept_cards(view: View<'_, Reads>, player: &Player) -> [Option<CardId>; KEPT_CARDS] {
    let mut cards = [None; KEPT_CARDS];
    let Some(card) = player.specialist.as_deref().and_then(|t| {
        player
            .items()
            .worn_in(EquipSlot::Specialist)
            .filter(|card| card.id == t.card)
    }) else {
        return cards;
    };
    let progress = card.specialist();
    let mut len = 0;
    for kept in view
        .specialists()
        .transformed_cards(progress.wings, card.upgrade, progress.gem_code())
    {
        if len < KEPT_CARDS && !cards[..len].contains(&Some(kept)) {
            cards[len] = Some(kept);
            len += 1;
        }
    }
    cards
}

/// The kept buffs of `player` that do not run yet land, lasting while transformed.
pub fn land_kept(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let view = ctx.view::<Reads>();
    let Some(p) = ctx.player(player) else {
        return;
    };
    let level = p.levels.level;
    let kept = kept_cards(view, p);
    let me = Entity::Player(player);
    for card in kept.into_iter().flatten() {
        let running = ctx
            .effects(me)
            .is_some_and(|effects| effects.buffs().iter().any(|b| b.card == card && b.while_transformed));
        if running {
            continue;
        }
        ctx.emit(Event::CardApplied {
            target: me,
            card,
            caster: Some(me),
            level,
            while_transformed: true,
            while_companion: false,
        });
    }
}

/// The buffs `player` runs while transformed that its card no longer gives end ([`Event::CardEndRequested`]): a reload
/// changed the wings, upgrade buff or blessing tables.
pub fn end_stale(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let view = ctx.view::<Reads>();
    let Some(p) = ctx.player(player) else {
        return;
    };
    let kept = kept_cards(view, p);
    let me = Entity::Player(player);
    let mut stale = [None; KEPT_CARDS];
    if let Some(effects) = ctx.effects(me) {
        let running = effects
            .buffs()
            .iter()
            .filter(|b| b.while_transformed && !kept.contains(&Some(b.card)))
            .map(|b| b.card);
        for (slot, card) in stale.iter_mut().zip(running) {
            *slot = Some(card);
        }
    }
    for card in stale.into_iter().flatten() {
        ctx.emit(Event::CardEndRequested { target: me, card });
    }
}

/// On [`Event::TurnedBack`]: the end of the dancing to the map, then the cooldown's chat line and `sd`.
///
/// Source: reference server, the untransform handler (its `guri 6` is sent for entity 0 of kind 0, which animates
/// nothing: we send the end of the dancing for the player, `transformation.md` question 3).
pub fn on_turned_back(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::TurnedBack { player } = *event else {
        return;
    };
    broadcast_end_dancing(ctx, player);
    let seconds = u64::from(ctx.view::<Reads>().specialists().transform().cooldown_ms) / 1000;
    messages::say(ctx, player, ChatColor::RED, messages::stay_time(seconds).as_str());
    ctx.send(
        player,
        &SpecialistCooldown {
            seconds: u32::try_from(seconds).unwrap_or(u32::MAX),
        },
    );
}

/// On [`Event::TakenOff`] and [`Event::Equipped`] of the specialist slot: a transformed player whose card is no
/// longer the one it transformed with turns back (taking it off is refused while transformed: this is a game master's
/// command or a reconciler).
pub fn on_card_changed(ctx: &mut Ctx<'_>, event: &Event) {
    let (Event::TakenOff { player, slot } | Event::Equipped { player, slot }) = *event else {
        return;
    };
    if slot != EquipSlot::Specialist {
        return;
    }
    let Some(p) = ctx.player(player) else {
        return;
    };
    let Some(transformation) = p.specialist.as_deref() else {
        return;
    };
    let worn = p.items().worn_in(EquipSlot::Specialist).map(|card| card.id);
    if worn != Some(transformation.card) {
        turn_back(ctx, player, Why::CardGone);
    }
}

/// On [`Event::LeavingWorld`]: the transformation is dropped silently (never saved: a login starts untransformed,
/// D107); the bar and the cooldown go with the player's row.
pub fn on_leaving(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::LeavingWorld { player } = *event else {
        return;
    };
    if let Some(p) = ctx.player_mut(player) {
        p.specialist = None;
        p.fight.specialist_bar = None;
    }
}

/// On [`Event::LeftMap`]: a bar not finished is dropped (the client drops it too when the map changes); the
/// transformation, its drain and the cooldown go on (reference server: a map change keeps the specialist).
pub fn on_left_map(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::LeftMap { player, .. } = *event else {
        return;
    };
    if let Some(p) = ctx.player_mut(player) {
        p.fight.specialist_bar = None;
    }
}

/// On [`Event::TurnBackRequested`] (an effect's `AbortTransformation`): a transformed player turns back, its cooldown
/// starting; nothing for one not transformed.
pub fn on_turn_back_requested(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::TurnBackRequested { player } = *event else {
        return;
    };
    if ctx.player(player).is_some_and(|p| p.specialist.is_some()) {
        turn_back(ctx, player, Why::Aborted);
    }
}

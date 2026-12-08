//! `buy`: an item row or a skill of an NPC's shop (D135, D136; `docs/spec/shops/shops.md` §3, §4).

use crate::items::{self, give, lands_new};
use crate::listing::shop_of;
use crate::messages::{self, memo_error};
use crate::{Reads, listing, price};
use content::{ItemFlag, ShopDef, SkillKind, View};
use game_api::items::ItemInstance;
use game_api::skills;
use game_api::{Ctx, Event, NpcKey, OpenWindow, PacketError, Player, PlayerKey, WindowKind};
use ids::{EquipSlot, ItemInstanceId, Rarity, SkillVnum};
use packets::chat::ChatColor;
use packets::entity::EntityRef;
use packets::shops::{Buy, Reputation, Sound, memo_kind};
use packets::ui::{DialogAnswer, Question};
use rules::items::rarity;
use std::borrow::Cow;
use std::fmt::Write as _;

/// A shop window as listed: its tab, the dignity tax and the content version it was listed under.
#[derive(Clone, Copy)]
pub(crate) struct Listed {
    pub tab: u8,
    pub tax: u16,
    pub version: content::ContentVersion,
}

/// The shop window `player` has open at `npc`, as listed.
pub(crate) fn shop_window(ctx: &Ctx<'_>, player: PlayerKey, npc: NpcKey) -> Option<Listed> {
    match ctx.player(player)?.window() {
        Some(&OpenWindow {
            window: WindowKind::Shop { tab, tax },
            npc: Some(at),
            version,
            ..
        }) if at == npc => Some(Listed { tab, tax, version }),
        _ => None,
    }
}

/// The shop window `player` has open at `npc` ([`shop_window`]) if the shop still allows it in the content the step
/// reads: the NPC still has an item or skill shop with the listed tab ([`shop_of`], as `shopping` checks it). A
/// window a reload took away (the shop or its tab removed, the menu changed) is closed (council P7A N9): nothing is
/// listed again or sold under it.
pub(crate) fn allowed_window(ctx: &mut Ctx<'_>, player: PlayerKey, npc: NpcKey) -> Option<Listed> {
    let listed = shop_window(ctx, player, npc)?;
    if shop_of(ctx, npc).is_some_and(|(shop, _)| shop.has_tab(listed.tab)) {
        return Some(listed);
    }
    if let Some(p) = ctx.player_mut(player) {
        p.close_window();
    }
    None
}

/// `buy 2 <npc> <slot> <amount>`: the NPC within reach with its shop window open (`shopping` listed a tab of it) and
/// still allowed ([`allowed_window`]: else the window is closed). A listing older than the content the step reads (a
/// reload in between), or listed with another dignity tax than the player's now (PR #18 F5), is listed again and the
/// buy refused: the player pays only for what it was shown. Then an item
/// shop sells the row at `slot` of the listed tab ([`buy_item`]), a skill shop teaches the skill `slot` names
/// ([`buy_skill`]). Refused while a durable answer is held (D141). A
/// player's shop (`buy 1 …`) is Phase 8's.
///
/// Source: reference server, the `buy` handler and the NPC shop's purchase (the reach 5, its menu types); the open
/// window, the listing's version and the busy state are ours (D135: the reference sells without a window and keeps a
/// per-player memory of the prices shown).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `buy`; [`PacketError::NotNow`] for a refused request.
pub fn buy(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: Buy = game_api::decode(line)?;
    if packet.kind != Buy::NPC_SHOP {
        return Err(PacketError::NotNow);
    }
    let npc = ctx.npc_at_hand(player, packet.owner).map_err(|_| PacketError::NotNow)?;
    if let Some(shop) = crate::family::shop_of(ctx, npc) {
        let Listed { tab, version, .. } = shop_window(ctx, player, npc).ok_or(PacketError::NotNow)?;
        if ctx.busy(player) {
            messages::memo_busy(ctx, player);
            return Ok(());
        }
        // A listing older than the content the step reads: listed again, nothing bought (D136, R1-9).
        if ctx.view::<Reads>().version() != version {
            return crate::family::list(ctx, player, npc, tab);
        }
        let slot = u16::try_from(packet.slot).map_err(|_| PacketError::NotNow)?;
        return crate::family::buy(ctx, player, shop, tab, slot);
    }
    let Listed { tab, tax, version } = allowed_window(ctx, player, npc).ok_or(PacketError::NotNow)?;
    if ctx.busy(player) {
        messages::memo_busy(ctx, player);
        return Ok(());
    }
    let view = ctx.view::<Reads>();
    let dignity = ctx.player(player).map_or(0, |p| p.progress().standing().dignity);
    // Another content or another dignity tax (a dignity change since: `player.dignity`, a fight) than the listing's:
    // listed again, nothing spent (PR #18 F5).
    if view.version() != version || view.world().economy().tax_percent(dignity) != tax {
        return listing::list(ctx, player, npc, tab);
    }
    let (shop, placement) = shop_of(ctx, npc).ok_or(PacketError::NotNow)?;
    if shop.is_skill_shop() {
        let skill = u16::try_from(packet.slot).map_err(|_| PacketError::NotNow)?;
        buy_skill(
            ctx,
            player,
            (shop, npc, placement, tab),
            SkillVnum::new(skill),
            packet.amount == 1,
        )
    } else {
        let slot = u16::try_from(packet.slot).map_err(|_| PacketError::NotNow)?;
        buy_item(ctx, player, (shop, placement, tab), slot, packet.amount)
    }
}

/// Sells the row at `slot` of the listed `tab`: `amount` from 1 to the item's stack size (equipment and every other
/// item that does not stack: one, **charged once** whatever amount the client sent); the price the row's own or the
/// item's, with the dignity tax, times the amount ([`price`]); an item priced in reputation costs reputation instead
/// (no tax), rolls its rarity ([`rarity::reputation_rarity`], wearable items only) and is bound to the buyer (owner
/// question 4, `Assumed`). Each check before anything changes: the gold or reputation (`s_memo 3`), the room
/// (`s_memo 3`). Then the gold (through the gold path) or the reputation (`fd`, a red chat line) and the item change
/// together: the item made with the row's rarity and upgrade and its rarity bonus rolled (`rules::items::rarity`),
/// logged `created` (or `changed` onto an equal stack) with source `npc shop <placement> buy`; `s_memo 1`, `gold`,
/// the slot's `ivn`.
///
/// Source: reference server, the NPC shop's item purchase (its checks and their order, its texts, its rarity draw and
/// binding of reputation items); every refusal before anything changes, equipment charged once, the room for the
/// whole amount, are ours (D135, D136).
fn buy_item(
    ctx: &mut Ctx<'_>,
    player: PlayerKey,
    (shop, placement, tab): (&ShopDef, u32, u8),
    slot: u16,
    amount: i32,
) -> Result<(), PacketError> {
    let view = ctx.view::<Reads>();
    let row = *shop
        .item_at(slot)
        .filter(|row| row.tab == tab)
        .ok_or(PacketError::NotNow)?;
    let stats = view.item(row.item).ok_or(PacketError::NotNow)?;
    let attributes = view.item_attributes(row.item).ok_or(PacketError::NotNow)?;
    let stack = if stats.kind.is_wearable() {
        1
    } else {
        attributes.stack.max(1)
    };
    if amount <= 0 {
        return Err(PacketError::NotNow);
    }
    let amount = if stack == 1 {
        1
    } else {
        u16::try_from(amount)
            .ok()
            .filter(|&amount| amount <= stack)
            .ok_or(PacketError::NotNow)?
    };
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    let character = p.character();
    let by_reputation = attributes.flags.contains(&ItemFlag::PriceInReputation);
    let unit = price::unit(row.price, attributes.price);
    let tax = view.world().economy().tax_percent(p.progress().standing().dignity);
    let cost = if by_reputation {
        price::total(unit, amount)
    } else {
        price::total(price::taxed(unit, tax), amount)
    };
    if by_reputation {
        let reputation = u64::try_from(p.progress().standing().reputation).unwrap_or(0);
        if cost == 0 || cost > reputation {
            memo_error(ctx, player, messages::NOT_ENOUGH_REPUTATION);
            return Ok(());
        }
    } else if cost > p.progress().gold() {
        memo_error(ctx, player, messages::NOT_ENOUGH_GOLD);
        return Ok(());
    }
    // The item as it will be made (its number and rarity come after the checks): stacking and room depend on its
    // values, which a reputation item's binding changes.
    let mut item = ItemInstance::new(ItemInstanceId::new(0), row.item, amount);
    item.upgrade = row.upgrade;
    item.rarity = Rarity::new(row.rarity).unwrap_or(Rarity::NORMAL);
    if by_reputation {
        item.bound = Some(character);
    }
    let Some(new) = lands_new(p, &item, attributes.pocket, stack) else {
        memo_error(ctx, player, messages::NO_ROOM);
        return Ok(());
    };
    if new {
        item.id = ctx.new_item_id(row.item).map_err(|_| PacketError::NotNow)?;
    }
    // Every check passed: from here nothing refuses.
    if by_reputation && stats.kind.is_wearable() {
        item.rarity = Rarity::new(rarity::reputation_rarity(ctx.rng())).unwrap_or(Rarity::NORMAL);
    }
    if matches!(
        stats.slot,
        Some(EquipSlot::MainWeapon | EquipSlot::SecondaryWeapon | EquipSlot::Armor)
    ) {
        item.bonus = rarity::roll(stats, item.rarity.get(), ctx.rng());
    }
    let mut source = String::new();
    let _ = write!(source, "npc shop {placement} buy");
    if by_reputation {
        spend_reputation(ctx, player, cost);
    } else {
        let detail = format!(
            "{{\"slot\":{slot},\"item\":{},\"amount\":{amount},\"tax\":{tax}}}",
            row.item.get()
        );
        let delta = i64::try_from(cost).map_err(|_| PacketError::NotNow)?;
        if ctx.change_gold(player, -delta, &source, Some(&detail)).is_err() {
            // Checked above: the gold cannot have changed since.
            memo_error(ctx, player, messages::NOT_ENOUGH_GOLD);
            return Ok(());
        }
    }
    let detail = format!(
        "{{\"rarity\":{},\"upgrade\":{},\"price\":{cost},\"reputation\":{by_reputation}}}",
        item.rarity.get(),
        item.upgrade
    );
    give(ctx, player, item, (attributes.pocket, stack), &source, detail);
    let line = messages::bought(items::name(view, row.item), amount);
    messages::memo(ctx, player, memo_kind::BALANCE, &line);
    if !by_reputation {
        items::send_gold(ctx, player);
    }
    Ok(())
}

/// Takes `cost` reputation (checked: the player holds it): `fd` and a red chat line.
fn spend_reputation(ctx: &mut Ctx<'_>, player: PlayerKey, cost: u64) {
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    let mut standing = p.progress().standing();
    standing.reputation = standing
        .reputation
        .saturating_sub(i64::try_from(cost).unwrap_or(i64::MAX));
    p.progress_mut().set_standing(standing);
    send_standing(ctx, player);
    messages::say(ctx, player, ChatColor::RED, &messages::reputation_spent(cost));
}

/// `fd`: the reputation and dignity, after either changed. The reputation icon is 0 until the reputation ranks are
/// content (`docs/spec/world/entry.md`, the reputation icon).
///
/// Source: reference server, the `fd` packet (reputation, its icon, dignity, the dignity icon).
pub fn send_standing(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(standing) = ctx.player(player).map(|p| p.progress().standing()) else {
        return;
    };
    ctx.send(
        player,
        &Reputation {
            reputation: standing.reputation,
            reputation_icon: 0,
            dignity: standing.dignity,
            dignity_icon: standing.dignity_icon(),
        },
    );
}

/// The skills always known that no shop takes back: the classes' basic attacks and second base skills.
///
/// Source: reference server, the sell handler's basic skills (200, 201, 220, 221, 240, 241, 260, 261, 1525, 1529).
pub const BASIC_SKILLS: [u16; 10] = [200, 201, 220, 221, 240, 241, 260, 261, 1525, 1529];

/// The capture skills a class change gives, which no shop takes back either.
///
/// Source: reference server, the sell handler's capture skills (209, 235, 236, 237, 1565).
pub const CAPTURE_SKILLS: [u16; 5] = [209, 235, 236, 237, 1565];

/// The level a passive skill needs for `p`'s class: its adventurer level when no other class has one, else the
/// class's (a martial artist reads the swordsman's); 0: the class cannot learn it.
///
/// Source: reference server, the skill shop's passive skills.
fn passive_level(def: &content::SkillDef, p: &Player) -> u8 {
    let levels = def.class_levels.unwrap_or_default();
    if levels.swordsman == 0 && levels.archer == 0 && levels.mage == 0 {
        return levels.adventurer;
    }
    match p.appearance.class {
        ids::Class::Adventurer => levels.adventurer,
        ids::Class::Swordsman | ids::Class::MartialArtist => levels.swordsman,
        ids::Class::Archer => levels.archer,
        ids::Class::Mage => levels.mage,
    }
}

/// What learning a skill does once every check passed: the skills it forgets, then the skill learned.
struct Lesson {
    /// The skills forgotten first: lower passive skills of its cast ID, or the upgrade it replaces.
    forgets: Vec<SkillVnum>,
}

/// Teaches `skill`, a skill of the shop: in the reference's order of checks, each refusal with its text before
/// anything changes: transformed; a skill cooling down or a cast in progress ([`skills_in_use`]); known already; the gold; the class points (not for a passive
/// skill: [`skills::class_points`]); a passive skill's level by class and a higher one of its cast ID known; an active
/// skill's class and job level; an upgrade's base skill, and an upgrade of the same kind known: a question first
/// (`qna` whose Yes sends `buy 2 <npc> <skill> 1`), replaced once confirmed. Then the gold (source `npc shop
/// <placement> skill`), the skills forgotten and learned (`Event::SkillsTaught`: combat sends `ski`), `msg`, the
/// sound, `gold`.
///
/// Source: reference server, the skill shop's purchase (its checks, their order and texts, the confirmation, the
/// passive skill replaced by a higher one, the sound 1326).
fn buy_skill(
    ctx: &mut Ctx<'_>,
    player: PlayerKey,
    (shop, npc, placement, tab): (&ShopDef, NpcKey, u32, u8),
    skill: SkillVnum,
    confirmed: bool,
) -> Result<(), PacketError> {
    let view = ctx.view::<Reads>();
    shop.skill(skill)
        .filter(|row| row.tab == tab)
        .ok_or(PacketError::NotNow)?;
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    let lesson = match check_lesson(ctx, view, p, skill, confirmed) {
        Ok(lesson) => lesson,
        Err(Refusal::Middle(text)) => {
            messages::middle(ctx, player, text);
            return Ok(());
        }
        Err(Refusal::Say(text)) => {
            messages::say(ctx, player, ChatColor::YELLOW, text);
            return Ok(());
        }
        Err(Refusal::Ask) => {
            let id = ctx.npc(npc).map_or(0, |npc| i64::from(npc.client_id().get()));
            let arguments = [i64::from(Buy::NPC_SHOP), id, i64::from(skill.get()), 1];
            ctx.send(
                player,
                &Question {
                    answer: DialogAnswer {
                        header: "buy",
                        arguments: Cow::Borrowed(&arguments),
                    },
                    message: packets::chat::ChatText::new(messages::REPLACE_UPGRADE),
                },
            );
            return Ok(());
        }
        Err(Refusal::Nothing) => return Err(PacketError::NotNow),
    };
    let price = view.skill(skill).map_or(0, |def| def.price);
    let source = format!("npc shop {placement} skill");
    let detail = format!("{{\"skill\":{}}}", skill.get());
    if ctx
        .change_gold(player, -i64::from(price), &source, Some(&detail))
        .is_err()
    {
        messages::middle(ctx, player, messages::NOT_ENOUGH_GOLD);
        return Ok(());
    }
    let p = ctx.player_mut(player).ok_or(PacketError::NotNow)?;
    let progress = p.progress_mut();
    for old in lesson.forgets {
        progress.forget(old);
    }
    progress.learn(skill);
    let character = p.character();
    ctx.emit(Event::SkillsTaught { player });
    messages::middle(ctx, player, messages::LEARNED);
    ctx.send(
        player,
        &Sound {
            kind: Sound::KIND,
            entity: EntityRef::player(character),
            sound: Sound::SKILL_LEARNED,
            unknown_4: 0,
        },
    );
    items::send_gold(ctx, player);
    Ok(())
}

/// Whether `p`'s skills are in use: one cooling down, or a cast in progress (it lands with the skills known then, so
/// none is bought or sold under it: PR #18 F3). Both refuse a skill purchase or sale with the cooldown text.
///
/// Source: reference server, the skill shop's and the sell handler's cooldown check; the cast in progress is ours (its
/// cast lands at once).
pub(crate) fn skills_in_use(ctx: &Ctx<'_>, p: &Player) -> bool {
    let now = ctx.now();
    p.fight.cast.is_some() || p.fight.cooldowns.iter().any(|cooldown| cooldown.ready > now)
}

/// Why a skill is not taught, and how the player is told.
enum Refusal {
    /// A message in the middle of the screen.
    Middle(&'static str),
    /// A yellow chat line.
    Say(&'static str),
    /// The replacement question.
    Ask,
    /// Nothing (a skill the content lacks).
    Nothing,
}

/// The checks of [`buy_skill`], in the reference's order; what learning it forgets.
fn check_lesson(
    ctx: &Ctx<'_>,
    view: View<'_, Reads>,
    p: &Player,
    skill: SkillVnum,
    confirmed: bool,
) -> Result<Lesson, Refusal> {
    // Read first, refused in the reference's place below: every purchase reads the skill (`ReadAtUse`).
    let def = view.skill(skill);
    if p.specialist.is_some() {
        return Err(Refusal::Middle(messages::REMOVE_CARD));
    }
    if skills_in_use(ctx, p) {
        return Err(Refusal::Middle(messages::COOLDOWN));
    }
    let def = def.ok_or(Refusal::Nothing)?;
    let progress = p.progress();
    // The class's base skills are always known, never stored (`game_api::skills::knows`).
    if skills::knows(p, skill) {
        return Err(Refusal::Say(messages::ALREADY_LEARNT));
    }
    if p.progress().gold() < u64::from(def.price) {
        return Err(Refusal::Middle(messages::NOT_ENOUGH_GOLD));
    }
    let passive = def.kind == SkillKind::Passive;
    // The upgrade of the same base and type a new upgrade replaces: its class points come back with the swap, so the
    // check counts them as free (PR #18 F2).
    let replaced = def.upgrade_of.and_then(|base| {
        progress.skills().iter().copied().find(|&known| {
            view.skill(known)
                .is_some_and(|other| other.upgrade_of == Some(base) && other.upgrade_type == def.upgrade_type)
        })
    });
    let freed = replaced
        .and_then(|old| view.skill(old))
        .filter(|old| old.kind != SkillKind::Passive)
        .map_or(0, |old| i64::from(old.cp_cost));
    if !passive && skills::class_points(p, |known| view.skill(known)) + freed < i64::from(def.cp_cost) {
        return Err(Refusal::Middle(messages::NOT_ENOUGH_CP));
    }
    let mut forgets = Vec::new();
    if passive {
        let needed = passive_level(def, p);
        if needed == 0 {
            return Err(Refusal::Middle(messages::CANT_LEARN));
        }
        if p.levels.level < needed {
            return Err(Refusal::Middle(messages::LOW_LEVEL));
        }
        let same_cast = |known: &SkillVnum| {
            view.skill(*known)
                .is_some_and(|other| other.kind == SkillKind::Passive && other.cast_id == def.cast_id)
        };
        if progress
            .skills()
            .iter()
            .filter(|known| same_cast(known))
            .any(|&known| known > skill)
        {
            return Err(Refusal::Middle(messages::CANT_LEARN));
        }
        forgets.extend(progress.skills().iter().copied().filter(|known| same_cast(known)));
        return Ok(Lesson { forgets });
    }
    if def.class != p.appearance.class.code() {
        return Err(Refusal::Middle(messages::CANT_LEARN));
    }
    if p.levels.job < def.level {
        return Err(Refusal::Middle(messages::LOW_JOB));
    }
    if let Some(base) = def.upgrade_of {
        if !skills::knows(p, base) {
            return Err(Refusal::Say(messages::NEED_BASE));
        }
        if let Some(old) = replaced {
            if !confirmed {
                return Err(Refusal::Ask);
            }
            forgets.push(old);
        }
    }
    Ok(Lesson { forgets })
}

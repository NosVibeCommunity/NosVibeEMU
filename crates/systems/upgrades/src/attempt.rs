//! The shape every attempt follows (D144, `docs/spec/upgrades/equipment.md` §2): **check** (every refusal before
//! anything is spent), **spend** ([`Cost::spend`]: gold through the gold path, materials as item events), **roll**
//! ([`roll`], [`draw`]: the shard's generator, or a forced outcome), **apply** (the item's change and its event:
//! [`changed`], [`destroyed`]), **answer** through the hold ([`Answer`]). Nothing here allocates but the item events
//! (their source and detail are stored text).
//!
//! The shells, runes, tattoos and specialist cards (tasks 7.6, 7.7) use the same pieces.

use crate::Reads;
use content::{Lang, Material, RATE_UNIT};
use game_api::items::{Inventory, ItemEvent, ItemEventKind, ItemInstance, ItemPlace};
use game_api::{Audience, Ctx, ForcedOutcome, PlayerKey};
use ids::{ItemVnum, Pocket, TextKey, TextTable};
use packets::chat::{ChatColor, ChatText, MessageKind, ScreenMessage, Speech};
use packets::entity::EntityRef;
use packets::items::{PocketEntry, PocketSlot};
use packets::monsters::EntityEffect;
use packets::rewards::Gold;
use packets::specialists::EntityAnimation;
use packets::upgrades::ShopEnd;
use std::fmt::Write as _;

/// The most kinds of items one attempt spends (its materials, scroll and the like).
pub const MAX_PARTS: usize = 8;

/// The sub-type of the equipment items whose `ivn` line carries their binding (the inventory listing's rule).
///
/// Source: reference server, inventory add packet of the equipment pocket (`ItemSubType == 7`).
const BOUND_MARK_SUB_KIND: u8 = 7;

/// An event's detail (a JSON object's text): written on the stack while it fits [`Detail::CAPACITY`] bytes, moved to
/// the heap past it (a shell of many lines), so it is never cut into invalid JSON (council P7B U1). The event boxes it
/// once, so a detail costs one allocation, two when it passes the capacity.
#[derive(Clone)]
pub struct Detail {
    bytes: [u8; Detail::CAPACITY],
    len: usize,
    /// The whole text once it passed the capacity.
    spilled: Option<String>,
}

impl Detail {
    /// The most bytes a detail holds on the stack.
    pub const CAPACITY: usize = 256;

    /// An empty detail.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            bytes: [0; Self::CAPACITY],
            len: 0,
            spilled: None,
        }
    }

    /// Its text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match &self.spilled {
            Some(text) => text,
            None => core::str::from_utf8(&self.bytes[..self.len]).unwrap_or(""),
        }
    }

    /// Appends a character.
    pub fn push(&mut self, c: char) {
        let _ = core::fmt::Write::write_char(self, c);
    }
}

impl Default for Detail {
    fn default() -> Self {
        Self::new()
    }
}

impl core::fmt::Write for Detail {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        if let Some(spilled) = &mut self.spilled {
            spilled.push_str(text);
            return Ok(());
        }
        let end = self.len + text.len();
        if let Some(room) = self.bytes.get_mut(self.len..end) {
            room.copy_from_slice(text.as_bytes());
            self.len = end;
            return Ok(());
        }
        let mut spilled = String::with_capacity(end * 2);
        spilled.push_str(core::str::from_utf8(&self.bytes[..self.len]).unwrap_or(""));
        spilled.push_str(text);
        self.spilled = Some(spilled);
        Ok(())
    }
}

/// What an attempt spends, gathered and checked before any of it is spent (D144: no partial spending).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cost {
    gold: u64,
    parts: [(ItemVnum, u32); MAX_PARTS],
    /// The pocket slot each part is taken from first, when the request names one (the item the player chose).
    places: [Option<ItemPlace>; MAX_PARTS],
    len: usize,
}

/// What a [`Cost`] lacks: the first missing part, in the order the reference checks (gold, then each item).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    /// Not enough gold.
    Gold,
    /// Not enough of an item: the item and how many the attempt needs.
    Item(ItemVnum, u32),
}

impl Cost {
    /// Nothing but `gold`.
    #[must_use]
    pub const fn gold(gold: u64) -> Self {
        Self {
            gold,
            parts: [(ItemVnum::new(0), 0); MAX_PARTS],
            places: [None; MAX_PARTS],
            len: 0,
        }
    }

    /// The gold it takes.
    #[must_use]
    pub const fn gold_amount(&self) -> u64 {
        self.gold
    }

    /// Adds `amount` of `item` (an item named twice adds up). Item 0 or amount 0 adds nothing.
    ///
    /// # Panics
    /// When more than [`MAX_PARTS`] kinds of items are added: the content's tables have fewer (the content checks the
    /// materials of a row), so this is a bug of the caller; the panic is contained as any fault of a handler.
    pub fn add(&mut self, item: ItemVnum, amount: u32) {
        self.add_part(item, amount, None);
    }

    /// Adds `amount` of `item`, taken first from the pocket slot `place` (the stack the player chose: a cellon, a used
    /// item), the rest from the other stacks in order. [`Cost::check`] then also requires `place` to hold `item`.
    ///
    /// # Panics
    /// As [`Cost::add`].
    pub fn add_at(&mut self, place: ItemPlace, item: ItemVnum, amount: u32) {
        self.add_part(item, amount, Some(place));
    }

    fn add_part(&mut self, item: ItemVnum, amount: u32, place: Option<ItemPlace>) {
        if item.get() == 0 || amount == 0 {
            return;
        }
        let len = self.len;
        if let Some(index) = self.parts[..len].iter().position(|(vnum, _)| *vnum == item) {
            self.parts[index].1 += amount;
            if place.is_some() {
                self.places[index] = place;
            }
            return;
        }
        assert!(
            self.len < MAX_PARTS,
            "an attempt spends more than {MAX_PARTS} kinds of items"
        );
        self.parts[self.len] = (item, amount);
        self.places[self.len] = place;
        self.len += 1;
    }

    /// Adds a table's materials, each scaled by `percent` (rounded down; 100 for all of it).
    pub fn add_materials(&mut self, materials: &[Material], percent: impl Fn(ItemVnum) -> u32) {
        for material in materials {
            let item = ItemVnum::new(material.item);
            self.add(item, u32::from(material.amount) * percent(item) / 100);
        }
    }

    /// The items it takes, with their amounts.
    #[must_use]
    pub fn items(&self) -> &[(ItemVnum, u32)] {
        &self.parts[..self.len]
    }

    /// Whether `player` carries all of it.
    ///
    /// # Errors
    /// [`Missing`]: the first part it lacks.
    pub fn check(&self, ctx: &Ctx<'_>, player: PlayerKey) -> Result<(), Missing> {
        let p = ctx.player(player).ok_or(Missing::Gold)?;
        if p.progress().gold() < self.gold {
            return Err(Missing::Gold);
        }
        for (&(item, amount), place) in self.items().iter().zip(self.places) {
            let chosen = place.is_none_or(|place| {
                matches!(place, ItemPlace::Pocket(..)) && p.items().get(place).is_some_and(|held| held.vnum == item)
            });
            if !chosen || carried(p.items(), item) < amount {
                return Err(Missing::Item(item, amount));
            }
        }
        Ok(())
    }

    /// Spends it: the gold through the gold path (a gold event of `source`), each item taken from its chosen slot first
    /// ([`Cost::add_at`]), then from the player's pocket stacks in pocket and slot order (a `changed` event when some is left, else `destroyed`, of `source`, with
    /// `{"spent":n}`), each changed slot's `ivn` and the gold held for the answer. Call it after [`Cost::check`]
    /// and every other check of the attempt: a part it cannot take is a bug, and it takes what it can.
    pub fn spend(&self, ctx: &mut Ctx<'_>, player: PlayerKey, source: &str) {
        if self.gold > 0 {
            let delta = i64::try_from(self.gold).unwrap_or(i64::MAX);
            if let Ok(gold) = ctx.change_gold(player, -delta, source, None) {
                ctx.hold(player).send(&Gold { gold, bank: 0 });
            }
        }
        for (&(item, amount), place) in self.items().iter().zip(self.places) {
            take(ctx, player, item, amount, place, source);
        }
    }
}

/// How many of `item` the pockets hold (worn items do not count).
#[must_use]
pub fn carried(items: &Inventory, item: ItemVnum) -> u32 {
    items
        .items()
        .filter(|(place, held)| matches!(place, ItemPlace::Pocket(..)) && held.vnum == item)
        .map(|(_, held)| u32::from(held.amount))
        .sum()
}

/// Takes `amount` of `item` from the pockets: from `chosen` first (when it holds the item), then stack after stack.
fn take(
    ctx: &mut Ctx<'_>,
    player: PlayerKey,
    item: ItemVnum,
    mut amount: u32,
    mut chosen: Option<ItemPlace>,
    source: &str,
) {
    let now = ctx.now();
    while amount > 0 {
        let Some(p) = ctx.player_mut(player) else { return };
        let items = p.items_mut();
        let first = chosen.take().filter(|&place| {
            matches!(place, ItemPlace::Pocket(..)) && items.get(place).is_some_and(|held| held.vnum == item)
        });
        let Some(place) = first.or_else(|| {
            items
                .items()
                .find(|(place, held)| matches!(place, ItemPlace::Pocket(..)) && held.vnum == item)
                .map(|(place, _)| place)
        }) else {
            return;
        };
        let Some(stack) = items.get(place) else { return };
        let here = u32::from(stack.amount).min(amount);
        let (id, left) = (stack.id, u32::from(stack.amount) - here);
        let mut detail = Detail::new();
        let _ = write!(detail, "{{\"spent\":{here}}}");
        if left == 0 {
            items.remove(place);
        } else if let Some(stack) = items.get_mut(place) {
            stack.amount = u16::try_from(left).unwrap_or(u16::MAX);
        }
        items.log(ItemEvent {
            at: now,
            kind: if left == 0 {
                ItemEventKind::Destroyed
            } else {
                ItemEventKind::Changed
            },
            item: Some(id),
            vnum: item,
            amount: u16::try_from(if left == 0 { here } else { left }).unwrap_or(u16::MAX),
            source: source.into(),
            detail: Some(detail.as_str().into()),
        });
        amount -= here;
        Answer::new(ctx, player).slot(place);
    }
}

/// How an attempt's outcome was decided: forced by a game master (`upgrade.force`, D143), or a number drawn from the
/// shard's generator in `0..RATE_UNIT`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Roll {
    /// A forced outcome (not a value).
    Forced(ForcedOutcome),
    /// A number in `0..RATE_UNIT`: drawn, or forced as a value (`upgrade.force 9999`).
    Drawn(u32),
}

impl Roll {
    /// The number, for the event's detail; `-1` for a forced outcome.
    #[must_use]
    pub fn value(self) -> i64 {
        match self {
            Self::Forced(_) => -1,
            Self::Drawn(value) => i64::from(value),
        }
    }

    /// Which of the rates it falls in: `0` for `rates[0]` (the first `rates[0]` numbers), `1` for the next, ...;
    /// `rates.len()` for the rest (success, D143). For a [`Roll::Forced`] outcome: `None`, the caller maps it.
    #[must_use]
    pub fn band(self, rates: &[u32]) -> Option<usize> {
        let Self::Drawn(value) = self else { return None };
        let mut top = 0;
        for (index, &rate) in rates.iter().enumerate() {
            top += rate;
            if value < top {
                return Some(index);
            }
        }
        Some(rates.len())
    }
}

/// The attempt's outcome roll, first of its draws (D143): the player's next forced outcome, whatever it is (a value
/// forces the number), else a number of the shard's generator.
pub fn roll(ctx: &mut Ctx<'_>, player: PlayerKey) -> Roll {
    match ctx.take_forced(player) {
        Some(ForcedOutcome::Value(value)) => Roll::Drawn(value.min(u32::from(RATE_UNIT) - 1)),
        Some(outcome) => Roll::Forced(outcome),
        None => Roll::Drawn(u32::try_from(ctx.rng().below(u64::from(RATE_UNIT))).unwrap_or(0)),
    }
}

/// One of an attempt's later draws, in `0..bound` (`0` when `bound` is `0`): the player's next forced outcome when it is
/// a value (capped below `bound`), else the shard's generator. A forced outcome that is not a value stays for the next
/// attempt.
pub fn draw(ctx: &mut Ctx<'_>, player: PlayerKey, bound: u32) -> u32 {
    if bound == 0 {
        return 0;
    }
    let forced = ctx
        .player(player)
        .and_then(|p| p.interaction())
        .and_then(|interaction| interaction.forced().next())
        .is_some_and(|(outcome, _)| matches!(outcome, ForcedOutcome::Value(_)));
    if forced && let Some(ForcedOutcome::Value(value)) = ctx.take_forced(player) {
        return value.min(bound - 1);
    }
    u32::try_from(ctx.rng().below(u64::from(bound))).unwrap_or(0)
}

/// Logs that the item at `place` changed (its values are already changed), with `detail` (a JSON object's text).
pub fn changed(ctx: &mut Ctx<'_>, player: PlayerKey, place: ItemPlace, source: &str, detail: &Detail) {
    log(ctx, player, place, ItemEventKind::Changed, source, detail);
}

/// Destroys the item at `place` and logs it, with `detail`; its slot's `ivn` is held. The item it was, if any.
pub fn destroyed(
    ctx: &mut Ctx<'_>,
    player: PlayerKey,
    place: ItemPlace,
    source: &str,
    detail: &Detail,
) -> Option<ItemInstance> {
    log(ctx, player, place, ItemEventKind::Destroyed, source, detail);
    let item = ctx.player_mut(player)?.items_mut().remove(place);
    Answer::new(ctx, player).slot(place);
    item
}

fn log(ctx: &mut Ctx<'_>, player: PlayerKey, place: ItemPlace, kind: ItemEventKind, source: &str, detail: &Detail) {
    let now = ctx.now();
    let Some(p) = ctx.player_mut(player) else { return };
    let items = p.items_mut();
    let Some(item) = items.get(place) else { return };
    let event = ItemEvent {
        at: now,
        kind,
        item: Some(item.id),
        vnum: item.vnum,
        amount: item.amount,
        source: source.into(),
        detail: Some(detail.as_str().into()),
    };
    items.log(event);
}

/// The answer of an attempt, held until the save that holds its outcome is stored (D141), and what it sends at once:
/// a refusal (nothing changed), and the map's and the shard's copies of an effect or a shout (others see them at
/// once; the player's own copy waits with the answer).
pub struct Answer<'c, 's> {
    ctx: &'c mut Ctx<'s>,
    player: PlayerKey,
}

impl<'c, 's> Answer<'c, 's> {
    /// The answer to `player`.
    pub const fn new(ctx: &'c mut Ctx<'s>, player: PlayerKey) -> Self {
        Self { ctx, player }
    }

    /// The pocket slot's `ivn` as it is now (an item there, changed, or emptied), held. Nothing for a worn place.
    pub fn slot(&mut self, place: ItemPlace) {
        let ItemPlace::Pocket(pocket, slot) = place else { return };
        let view = self.ctx.view::<Reads>();
        let Some(p) = self.ctx.player(self.player) else { return };
        let entry = p.items().get(place).map_or(PocketEntry::Empty { slot }, |item| {
            entry(pocket, slot, item, view.item(item.vnum).map(|stats| stats.sub_kind))
        });
        self.ctx.hold(self.player).send(&PocketSlot { pocket, entry });
    }

    /// The effect `effect` over the player: held for it, at once for the rest of its map.
    pub fn effect(&mut self, effect: u32) {
        let Some((character, instance)) = self.whom() else {
            return;
        };
        let packet = EntityEffect {
            entity: EntityRef::player(character),
            effect,
        };
        self.ctx.hold(self.player).send(&packet);
        self.ctx.broadcast(Audience::MapExcept(instance, self.player), &packet);
    }

    /// The end of the player's working animation (`guri 6 1 <id> 0`), held for it, at once for the rest of its map
    /// ([`Answer::stop`]); then `shop_end`.
    pub fn end(&mut self, window: ShopEnd) {
        self.stop();
        self.ctx.hold(self.player).send(&window);
    }

    /// The end of the player's working animation alone (the window stays open: rarity gambling).
    pub fn stop(&mut self) {
        if let Some((character, instance)) = self.whom() {
            let packet = EntityAnimation::end_dancing(character);
            self.ctx.hold(self.player).send(&packet);
            self.ctx.broadcast(Audience::MapExcept(instance, self.player), &packet);
        }
    }

    /// A chat line of the player itself in `color`, held.
    pub fn say(&mut self, color: ChatColor, text: &str) {
        let Some((character, _)) = self.whom() else { return };
        self.ctx.hold(self.player).send(&Speech {
            speaker: EntityRef::player(character),
            color,
            message: ChatText::new(text),
        });
    }

    /// A message in the middle of the screen, held.
    pub fn middle(&mut self, text: &str) {
        self.ctx.hold(self.player).send(&ScreenMessage {
            kind: MessageKind::Middle,
            message: ChatText::new(text),
        });
    }

    /// The same text in the middle of the screen and in the chat in `color`, held (the reference's pair of a result).
    pub fn both(&mut self, color: ChatColor, text: &str) {
        self.say(color, text);
        self.middle(text);
    }

    /// A shout to the shard (`msg 5`), held for the player, at once for everyone else on the shard.
    pub fn shout(&mut self, text: &str) {
        let packet = ScreenMessage {
            kind: MessageKind::BottomRed,
            message: ChatText::new(text),
        };
        self.ctx.hold(self.player).send(&packet);
        self.ctx.broadcast(Audience::ShardExcept(self.player), &packet);
    }

    /// The hold itself, for any other packet.
    pub fn hold(&mut self) -> game_api::Hold<'_, 's> {
        self.ctx.hold(self.player)
    }

    fn whom(&self) -> Option<(ids::CharacterId, game_api::MapInstanceId)> {
        let p = self.ctx.player(self.player)?;
        Some((p.character(), p.location()?.instance))
    }
}

/// A pocket slot's `ivn` line for `item` (the inventory listing's rule: an equipment pocket item carries its carved
/// rune level, a sub-type 7 item its binding; main and etc carry the amount; cards and costumes rarity and upgrade, a
/// card its perfections and, destroyed, rarity −2).
///
/// Source: reference server, the inventory add packet.
#[must_use]
pub fn entry(pocket: Pocket, slot: u8, item: &ItemInstance, sub_kind: Option<u8>) -> PocketEntry {
    match pocket {
        Pocket::Equipment => PocketEntry::Gear {
            slot,
            item: item.vnum,
            rarity: item.listed_rarity(),
            upgrade: u16::from(item.upgrade),
            extra: u8::from(item.bound.is_some() && sub_kind == Some(BOUND_MARK_SUB_KIND)),
            runes: Some(
                item.lines
                    .as_deref()
                    .and_then(|lines| lines.runes.as_ref())
                    .map_or(0, |runes| runes.level),
            ),
        },
        Pocket::Main | Pocket::Etc => PocketEntry::Stack {
            slot,
            item: item.vnum,
            amount: item.amount,
        },
        Pocket::Miniland => PocketEntry::Miniland {
            slot,
            item: item.vnum,
            amount: item.amount,
        },
        // A card's perfections and a destroyed card's −2 (council P7B U12).
        Pocket::Specialist => PocketEntry::Card {
            slot,
            item: item.vnum,
            rarity: item.listed_rarity(),
            upgrade: item.upgrade,
            extra: item.specialist().perfection.count,
        },
        Pocket::Costume => PocketEntry::Card {
            slot,
            item: item.vnum,
            rarity: item.rarity.get(),
            upgrade: item.upgrade,
            extra: 0,
        },
    }
}

/// Refusals: sent at once (nothing changed, nothing is held), as the reference answers them.
pub mod refuse {
    use super::{ChatColor, ChatText, Ctx, EntityRef, MessageKind, PlayerKey, ScreenMessage, Speech};
    use game_api::Audience;
    use packets::specialists::EntityAnimation;
    use packets::upgrades::ShopEnd;

    /// The end of the working animation (`guri 6 1 <id> 0`) to the player's map: what the reference answers a request
    /// it does nothing for.
    pub fn end_dancing(ctx: &mut Ctx<'_>, player: PlayerKey) {
        let Some(p) = ctx.player(player) else { return };
        let Some(at) = p.location() else { return };
        let packet = EntityAnimation::end_dancing(p.character());
        ctx.broadcast(Audience::Map(at.instance), &packet);
    }

    /// A chat line of the player itself in `color`.
    pub fn say(ctx: &mut Ctx<'_>, player: PlayerKey, color: ChatColor, text: &str) {
        let Some(character) = ctx.player(player).map(game_api::Player::character) else {
            return;
        };
        ctx.send(
            player,
            &Speech {
                speaker: EntityRef::player(character),
                color,
                message: ChatText::new(text),
            },
        );
    }

    /// A message in the middle of the screen.
    pub fn middle(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str) {
        ctx.send(
            player,
            &ScreenMessage {
                kind: MessageKind::Middle,
                message: ChatText::new(text),
            },
        );
    }

    /// `shop_end`.
    pub fn shop_end(ctx: &mut Ctx<'_>, player: PlayerKey, window: ShopEnd) {
        ctx.send(player, &window);
    }
}

/// An item's name for a message (`Lang::Uk`, the language the server writes in), or `""`.
#[must_use]
pub fn item_name<'c>(view: content::View<'c, Reads>, item: ItemVnum) -> &'c str {
    view.item_attributes(item)
        .and_then(|attributes| view.text(Lang::Uk, TextKey::new(TextTable::Item, attributes.name)))
        .unwrap_or("")
}

/// Tells the player what a [`Cost`] lacks, at once, in the reference's words (the chat in yellow), then ends the
/// working animation.
pub fn missing(ctx: &mut Ctx<'_>, player: PlayerKey, missing: Missing) {
    match missing {
        Missing::Gold => refuse::say(ctx, player, ChatColor::YELLOW, crate::messages::NOT_ENOUGH_GOLD),
        Missing::Item(item, amount) => {
            let name = item_name(ctx.view::<Reads>(), item);
            let mut line = String::new();
            let _ = write!(line, "Not enough items - {amount}x {name}.");
            refuse::say(ctx, player, ChatColor::YELLOW, &line);
        }
    }
    refuse::end_dancing(ctx, player);
}

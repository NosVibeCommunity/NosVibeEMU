//! [`Effects`]: the buffs running on one entity (`docs/spec/combat/buffs.md`): each card with its caster, level and
//! times ([`Buff`]), the effects of their slots resolved at application ([`BuffEffect`]), and a monster's overlay
//! sheet (D88). The buffs system's state; a player's lives on its row, a monster's in its instance's pool, so an
//! unbuffed entity costs one empty option.
//!
//! **The version a buff started with.** A running buff keeps the card as it was when it landed (plan D51): its slots'
//! decoded effects are copied here when it lands and read from here until it ends, so a reload that changes the card
//! changes only the buffs that land after it. The buff notes the version it was copied from. A copy, not a content
//! pin: the stats system reads a player's buffs into its sheet (it could not read the buffs system's pins), a
//! monster's buffs go with their instance without an event to let a pin go, and a recording carries the copy as data
//! (`buffs.md` §1).
//!
//! **No timers.** An end, a side-effect start and each periodic effect's next tick are times here that the buffs
//! system's map tick checks, as combat's deadlines are (`docs/spec/combat/skills.md` §5): a recording writes them down
//! and nothing has to be cancelled when a buff or its holder goes.

use crate::entity::Entity;
use crate::time::GameTime;
use content::effects::{Activation, Effect};
use content::{CardDef, ContentVersion};
use ids::CardId;
use rules::stats::{BuffSlot, Gear, StatSheet, StateSet, WornItem};

/// How many milliseconds one unit of a card slot's stored interval lasts: a periodic effect repeats every
/// `interval × 2` seconds.
///
/// Source: reference server, its card reader (a slot's tick period is twice its interval, in seconds). Assumed: to
/// check in game with one bleeding card (`docs/spec/combat/effects.md` question 27).
pub const MS_PER_INTERVAL: u64 = 2_000;

/// A card running on an entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Buff {
    /// The card.
    pub card: CardId,
    /// Its group (R1: one card of a group at a time).
    pub group: i32,
    /// The card's level (R1: the higher stays).
    pub card_level: u8,
    /// The level its values resolve with: its caster's.
    pub level: u8,
    /// Who cast it, if anyone.
    pub caster: Option<Entity>,
    /// When it landed (or was last refreshed).
    pub started: GameTime,
    /// When it ends; `None`: it runs until it is removed (a card whose duration the client writes negative).
    pub ends: Option<GameTime>,
    /// When its side effects start; `None` once they run, or when it has none.
    pub side_at: Option<GameTime>,
    /// Bad for its holder (`disposition = "bad"`): a debuff.
    pub bad: bool,
    /// Survives a logout (`saved`).
    pub saved: bool,
    /// Survives a death (`kept_on_death`).
    pub kept_on_death: bool,
    /// Survives a specialist change: transforming or turning back (`kept_on_specialist_change`, D114).
    pub kept_on_specialist_change: bool,
    /// Lasts while its holder stays transformed (a card's wings, D114): no end, kept on death, ended on turning back
    /// whatever its card's marks; never saved.
    pub while_transformed: bool,
    /// Lasts while a companion of its holder grants it (a team pet's owner buffs, a transformed partner's card buff,
    /// D123, D124): no end, kept on death and on a specialist change; the companions system ends it when the companion
    /// leaves the team, falls or turns back; never saved.
    pub while_companion: bool,
    /// The card that may follow it when it runs out, and the chance in percent (`on_expiry`).
    pub on_expiry: Option<(CardId, u8)>,
    /// The content version its slots were copied from.
    pub version: ContentVersion,
}

impl Buff {
    /// A buff of `def` landing at `now`, cast at `level` by `caster`, under `version`: its end from the card's
    /// duration (tenths of a second; a negative one never ends), its side effects after their delay (tenths too).
    ///
    /// Source: reference server, a buff's duration (`Duration × 100` ms; negative: never expires) and its second
    /// BCards' start (`SecondBCardsDelay × 100` ms after the start).
    #[must_use]
    pub fn new(def: &CardDef, level: u8, caster: Option<Entity>, now: GameTime, version: ContentVersion) -> Self {
        let ends = u64::try_from(def.duration)
            .ok()
            .map(|tenths| now.plus_millis(tenths * 100));
        let side_at = (!def.side_effects.is_empty()).then(|| now.plus_millis(u64::from(def.side_effects_delay) * 100));
        Self {
            card: def.id,
            group: def.group,
            card_level: def.level,
            level,
            caster,
            started: now,
            ends,
            side_at,
            bad: def.disposition == content::Disposition::Bad,
            saved: def.saved,
            kept_on_death: def.kept_on_death,
            kept_on_specialist_change: def.kept_on_specialist_change,
            while_transformed: false,
            while_companion: false,
            on_expiry: def.on_expiry,
            version,
        }
    }

    /// Its time left at `now` in tenths of a second, as `bf` shows it (0 for one without an end).
    #[must_use]
    pub fn tenths_left(&self, now: GameTime) -> u64 {
        self.ends.map_or(0, |ends| ends.millis_since(now) / 100)
    }
}

/// One decoded effect of a running buff's slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuffEffect {
    /// The card.
    pub card: CardId,
    /// The level its values resolve with (its buff's).
    pub level: u8,
    /// Its slot in the card: the effects from 0, then the side effects.
    pub slot: u8,
    /// Whether it acts: a side effect waits for its buff's [`Buff::side_at`].
    pub active: bool,
    /// The effect.
    pub effect: Effect,
    /// The slot's chance as stored (a periodic tick rolls it when it is not 0).
    pub chance: i32,
    /// How often a periodic effect repeats, in milliseconds; 0 for any other.
    pub every_ms: u64,
    /// When a periodic effect next acts.
    pub next: Option<GameTime>,
}

/// The buffs of one entity (see the module documentation). Both lists are in the order the buffs landed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Effects {
    buffs: Vec<Buff>,
    effects: Vec<BuffEffect>,
    /// A monster's overlay: its buffs' contributions as a sheet (D88), rebuilt by the buffs system on every change.
    pub overlay: Option<Box<StatSheet>>,
}

impl Effects {
    /// The running buffs, in the order they landed.
    #[must_use]
    pub fn buffs(&self) -> &[Buff] {
        &self.buffs
    }

    /// The effects of the running buffs, in the order their buffs landed, each buff's by slot.
    #[must_use]
    pub fn effects(&self) -> &[BuffEffect] {
        &self.effects
    }

    /// Whether no buff runs.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.buffs.is_empty()
    }

    /// The running buff of a card.
    #[must_use]
    pub fn get(&self, card: CardId) -> Option<&Buff> {
        self.buffs.iter().find(|buff| buff.card == card)
    }

    /// The running buff of a card, to change its times.
    pub fn get_mut(&mut self, card: CardId) -> Option<&mut Buff> {
        self.buffs.iter_mut().find(|buff| buff.card == card)
    }

    /// The running buff of a group.
    #[must_use]
    pub fn in_group(&self, group: i32) -> Option<&Buff> {
        self.buffs.iter().find(|buff| buff.group == group)
    }

    /// How many good and how many bad buffs run (the pipeline's "per buff" and "per debuff" conditions).
    #[must_use]
    pub fn counts(&self) -> (u8, u8) {
        let bad = self.buffs.iter().filter(|buff| buff.bad).count();
        let good = self.buffs.len() - bad;
        (
            u8::try_from(good).unwrap_or(u8::MAX),
            u8::try_from(bad).unwrap_or(u8::MAX),
        )
    }

    /// The states its active effects hold (cannot move, cannot attack, ...): the overlay's for a monster.
    #[must_use]
    pub fn states(&self) -> StateSet {
        self.overlay
            .as_ref()
            .map_or_else(StateSet::default, |sheet| sheet.states())
    }

    /// Adds `buff` with the slots of `def` (the card it was made of): every slot's decoded effects, a side effect
    /// active only once its delay is over, a periodic one due at once. A buff of the same card is replaced.
    ///
    /// Source: reference server, a periodic BCard acts on the first tick after its buff landed, then every period.
    pub fn insert(&mut self, buff: Buff, def: &CardDef) {
        self.remove(buff.card);
        let side_on = buff.side_at.is_none_or(|at| at <= buff.started);
        let mut buff = buff;
        if side_on {
            buff.side_at = None;
        }
        let slots = def
            .effects
            .iter()
            .map(|slot| (slot, true))
            .chain(def.side_effects.iter().map(|slot| (slot, side_on)));
        for (index, (slot, active)) in (0u8..).zip(slots) {
            for effect in slot.effect.decoded.effects() {
                let every_ms = match effect.when {
                    Activation::Periodic { every } => u64::from(every) * MS_PER_INTERVAL,
                    _ => 0,
                };
                self.effects.push(BuffEffect {
                    card: buff.card,
                    level: buff.level,
                    slot: index,
                    active,
                    effect: *effect,
                    chance: slot.chance,
                    every_ms,
                    next: (every_ms > 0 && active).then_some(buff.started),
                });
            }
        }
        self.buffs.push(buff);
    }

    /// Ends the buff of a card; it, if it ran.
    pub fn remove(&mut self, card: CardId) -> Option<Buff> {
        let at = self.buffs.iter().position(|buff| buff.card == card)?;
        let buff = self.buffs.remove(at);
        self.effects.retain(|effect| effect.card != card);
        Some(buff)
    }

    /// Starts the side effects of the buff of a card at `now`: they act from now on, a periodic one at once.
    pub fn start_side_effects(&mut self, card: CardId, now: GameTime) {
        if let Some(buff) = self.get_mut(card) {
            buff.side_at = None;
        }
        for effect in self
            .effects
            .iter_mut()
            .filter(|effect| effect.card == card && !effect.active)
        {
            effect.active = true;
            if effect.every_ms > 0 {
                effect.next = Some(now);
            }
        }
    }

    /// Refreshes the buff of a card: it starts again at `now` with `ends`, its periodic effects from now.
    pub fn refresh(&mut self, card: CardId, ends: Option<GameTime>, now: GameTime) {
        if let Some(buff) = self.get_mut(card) {
            buff.started = now;
            buff.ends = ends;
        }
        for effect in self
            .effects
            .iter_mut()
            .filter(|effect| effect.card == card && effect.next.is_some())
        {
            effect.next = Some(now);
        }
    }

    /// The periodic effects due at `now`: their index in [`Effects::effects`] goes to `out` (at most its length), and
    /// each one's next tick moves one period on. Returns how many.
    pub fn take_due(&mut self, now: GameTime, out: &mut [usize]) -> usize {
        let mut count = 0;
        for (index, effect) in self.effects.iter_mut().enumerate() {
            if count == out.len() {
                break;
            }
            let Some(next) = effect.next.filter(|&next| next <= now) else {
                continue;
            };
            effect.next = Some(next.plus_millis(effect.every_ms).max(now.plus_millis(1)));
            if let Some(slot) = out.get_mut(count) {
                *slot = index;
                count += 1;
            }
        }
        count
    }

    /// The earliest time something of these buffs is due: an end, a side effect, a periodic tick.
    #[must_use]
    pub fn next_due(&self) -> Option<GameTime> {
        let buffs = self.buffs.iter().flat_map(|buff| [buff.ends, buff.side_at]).flatten();
        let ticks = self.effects.iter().filter_map(|effect| effect.next);
        buffs.chain(ticks).min()
    }

    /// Puts back a buff a recording holds: `buff` with its slots from `def`, then the side effects' state and the
    /// periodic ticks as recorded (`next`, by effect of this buff in slot order).
    pub fn restore(&mut self, buff: Buff, def: &CardDef, next: &[Option<GameTime>]) {
        let started = buff.side_at.is_none();
        self.insert(buff, def);
        let card = buff.card;
        let mut times = next.iter();
        for effect in self.effects.iter_mut().filter(|effect| effect.card == card) {
            if started {
                effect.active = true;
            }
            effect.next = times.next().copied().flatten();
        }
        if let Some(restored) = self.get_mut(card) {
            restored.side_at = buff.side_at;
        }
    }

    /// Rebuilds a monster's overlay from its running buffs, for a holder of `level` (its kind's): kept when no buff
    /// runs, so its buffers stay warm for the next one.
    pub fn rebuild_overlay(&mut self, level: u8) {
        let mut overlay = self.overlay.take().unwrap_or_default();
        overlay.rebuild_overlay(level, self);
        self.overlay = Some(overlay);
    }

    /// The bytes it holds on the heap (its lists, the overlay).
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.buffs.capacity() * size_of::<Buff>()
            + self.effects.capacity() * size_of::<BuffEffect>()
            + self
                .overlay
                .as_ref()
                .map_or(0, |sheet| size_of::<StatSheet>() + sheet.heap_bytes())
    }
}

/// The running buffs as the sheet reads them: the active effects, in order.
impl Gear for Effects {
    fn worn(&self, _: ids::EquipSlot) -> Option<WornItem> {
        None
    }

    fn shell_line(&self, _: ids::EquipSlot, _: usize) -> Option<(ids::ShellOptionId, i32, u8)> {
        None
    }

    fn rune_line(&self, _: ids::EquipSlot, _: usize) -> Option<(ids::RuneId, u8)> {
        None
    }

    fn cellon_line(&self, _: ids::EquipSlot, _: usize) -> Option<(ids::CellonOptionId, i32)> {
        None
    }

    fn tattoo(&self, _: usize) -> Option<(ids::SkillVnum, u8)> {
        None
    }

    fn buff(&self, index: usize) -> Option<BuffSlot> {
        self.effects
            .iter()
            .filter(|effect| effect.active)
            .nth(index)
            .map(|effect| BuffSlot {
                card: effect.card,
                level: effect.level,
                slot: effect.slot,
                effect: effect.effect,
            })
    }
}

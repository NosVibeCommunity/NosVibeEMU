//! The equipment upgrade +1 to +10 (D146, `docs/spec/upgrades/equipment.md` §3): `up_gr 1` (unprotected), `20` (the
//! protection scroll), `43` (the gold scroll: protected, part of the gold and of some materials).

use crate::attempt::{self, Answer, Cost, Roll, refuse};
use crate::route::place;
use crate::{Reads, amulet, messages};
use game_api::items::ItemPlace;
use game_api::{Ctx, Event, ForcedOutcome, PacketError, PlayerKey};
use ids::{EquipSlot, ItemVnum, Pocket};
use packets::chat::ChatColor;
use packets::upgrades::{ShopEnd, UpgradeRequest, upgrade_type};
use std::fmt::Write as _;

/// The source of its events.
pub const SOURCE: &str = "upgrade equipment";

/// The effect of a success over the player.
///
/// Source: reference server, its effect type enum (`UpgradeSuccess` 3005).
pub const SUCCESS_EFFECT: u32 = 3005;

/// The effect of a failure the item survives, or of a fixed outcome.
///
/// Source: reference server, its effect type enum (`UpgradeFail` 3004).
pub const FAIL_EFFECT: u32 = 3004;

/// From this upgrade on, a success is shouted to the shard.
///
/// Source: reference server, the upgrade handler (the global shout at `Upgrade >= 10`).
pub const SHOUT_FROM: u8 = 10;

/// What an attempt does with a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Protection {
    /// Destroyed.
    None,
    /// Kept: the protection scroll (`up_gr 20`).
    Scroll,
    /// Kept, and part of the gold and materials: the gold scroll (`up_gr 43`).
    GoldScroll,
}

/// The outcome of an attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// One upgrade more.
    Success,
    /// The item becomes fixed (not an item already fixed: that share fails).
    Fixed,
    /// It fails: destroyed without protection, kept with it.
    Fail,
}

impl Outcome {
    /// Its name in the event's detail.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Fixed => "fixed",
            Self::Fail => "fail",
        }
    }

    /// The outcome a roll decides, with the row's rates: the first `fixed` numbers fix the item (fail for an item
    /// already fixed), the next `fail` fail it, the rest succeed. A forced outcome: `success`, `fixed` (fail on a fixed
    /// item), anything else fails.
    #[must_use]
    pub fn of(roll: Roll, fixed_rate: u16, fail_rate: u16, fixed: bool) -> Self {
        let (fixed_rate, fail_rate) = if fixed {
            (0, u32::from(fixed_rate) + u32::from(fail_rate))
        } else {
            (u32::from(fixed_rate), u32::from(fail_rate))
        };
        match roll {
            Roll::Forced(ForcedOutcome::Success) => Self::Success,
            Roll::Forced(ForcedOutcome::Fixed) if !fixed => Self::Fixed,
            Roll::Forced(_) => Self::Fail,
            Roll::Drawn(_) => match roll.band(&[fixed_rate, fail_rate]) {
                Some(0) => Self::Fixed,
                Some(1) => Self::Fail,
                _ => Self::Success,
            },
        }
    }
}

/// `up_gr 1|20|43 <pocket> <slot>`: the item of the equipment pocket at that slot, a main weapon, secondary weapon or
/// armour with a row in the table (normal or heroic, D146: the heroic table is read); a fixed item only with the
/// reinforcement amulet worn (a charge spent); gold and the row's materials (the gold scroll takes its percent of the
/// gold and of its listed materials), the scroll of a protected attempt. Then the roll and its outcome, the answer held.
///
/// Source: reference server, the upgrade packet handler and the upgrade item event handler.
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal.
pub fn request(ctx: &mut Ctx<'_>, player: PlayerKey, packet: &UpgradeRequest) -> Result<(), PacketError> {
    let protection = match packet.kind {
        upgrade_type::EQUIPMENT_SCROLL => Protection::Scroll,
        upgrade_type::EQUIPMENT_GOLD_SCROLL => Protection::GoldScroll,
        _ => Protection::None,
    };
    let Some(at @ ItemPlace::Pocket(Pocket::Equipment, _)) = place(packet.pocket, packet.slot) else {
        return refused(ctx, player);
    };
    let view = ctx.view::<Reads>();
    let rules = view.upgrade_rules();
    let Some(item) = ctx.player(player).and_then(|p| p.items().get(at)) else {
        return refused(ctx, player);
    };
    let (vnum, upgrade, fixed) = (item.vnum, item.upgrade, is_fixed(item));
    let Some(stats) = view.item(vnum) else {
        return refused(ctx, player);
    };
    if !matches!(
        stats.slot,
        Some(EquipSlot::MainWeapon | EquipSlot::SecondaryWeapon | EquipSlot::Armor)
    ) {
        return refused(ctx, player);
    }
    let Some(row) = rules.upgrade(stats.heroic, upgrade) else {
        return refused(ctx, player);
    };
    let protect = rules.protection();
    let reinforcement = ItemVnum::new(protect.reinforcement_amulet);
    if fixed && (reinforcement.get() == 0 || amulet::worn(ctx, player) != Some(reinforcement)) {
        refuse::say(ctx, player, ChatColor::YELLOW, messages::ITEM_FIXED);
        refuse::shop_end(ctx, player, ShopEnd::NPC);
        refuse::end_dancing(ctx, player);
        return Err(PacketError::NotNow);
    }
    let gold_scroll = &protect.gold_scroll;
    let (percent, scroll) = match protection {
        Protection::None => (100, ItemVnum::new(0)),
        Protection::Scroll => (100, ItemVnum::new(protect.scroll)),
        Protection::GoldScroll => (u32::from(gold_scroll.percent), ItemVnum::new(gold_scroll.item)),
    };
    if protection != Protection::None && scroll.get() == 0 {
        return refused(ctx, player);
    }
    let mut cost = Cost::gold(u64::from(row.gold) * u64::from(percent) / 100);
    cost.add_materials(&row.materials, |item| {
        if gold_scroll.materials.contains(&item.get()) {
            percent
        } else {
            100
        }
    });
    cost.add(scroll, 1);
    if let Err(missing) = cost.check(ctx, player) {
        attempt::missing(ctx, player, missing);
        return Err(PacketError::NotNow);
    }
    let (fixed_rate, fail_rate) = (row.fixed, row.fail);

    // Spend.
    cost.spend(ctx, player, SOURCE);
    if protection != Protection::None {
        let left = ctx.player(player).map_or(0, |p| attempt::carried(p.items(), scroll));
        Answer::new(ctx, player)
            .hold()
            .send(&if left == 0 { ShopEnd::ITEM } else { ShopEnd::PLAYER });
    }
    if fixed {
        amulet::spend_charge(ctx, player, SOURCE);
    }

    // Roll, apply, answer.
    let roll = attempt::roll(ctx, player);
    let outcome = Outcome::of(roll, fixed_rate, fail_rate, fixed);
    let after = if outcome == Outcome::Success {
        upgrade + 1
    } else {
        upgrade
    };
    let mut detail = attempt::Detail::new();
    let _ = write!(
        detail,
        "{{\"roll\":{},\"of\":{},\"outcome\":\"{}\",\"upgrade\":[{upgrade},{after}],\"protected\":{}}}",
        roll.value(),
        content::RATE_UNIT,
        outcome.name(),
        protection != Protection::None,
    );
    let destroyed = outcome == Outcome::Fail && protection == Protection::None;
    if destroyed {
        attempt::destroyed(ctx, player, at, SOURCE, &detail);
    } else {
        if let Some(item) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(at)) {
            match outcome {
                Outcome::Success => item.upgrade = after,
                Outcome::Fixed => item.lines.get_or_insert_with(Box::default).fixed = true,
                Outcome::Fail => {}
            }
        }
        attempt::changed(ctx, player, at, SOURCE, &detail);
        if let Some(id) = ctx.player(player).and_then(|p| p.items().get(at)).map(|item| item.id) {
            ctx.emit(Event::ItemChanged { player, instance: id });
        }
        Answer::new(ctx, player).slot(at);
    }
    if outcome == Outcome::Success {
        // The family history's (task 8.5): the families system logs equipment above +4.
        ctx.emit(Event::Upgraded {
            player,
            vnum,
            upgrade: after,
            specialist: false,
        });
    }
    let name = attempt::item_name(ctx.view::<Reads>(), vnum);
    let shout = (outcome == Outcome::Success && after >= SHOUT_FROM).then(|| {
        let who = ctx.player(player).map_or("", |p| &*p.name);
        messages::upgraded(who, name, after)
    });
    let mut answer = Answer::new(ctx, player);
    match (outcome, protection) {
        (Outcome::Success, _) => {
            answer.effect(SUCCESS_EFFECT);
            answer.both(ChatColor::GREEN, messages::UPGRADE_SUCCESS);
        }
        (Outcome::Fixed, _) => {
            answer.effect(FAIL_EFFECT);
            answer.both(ChatColor::RED, messages::FIXED);
        }
        (Outcome::Fail, Protection::None) => answer.both(ChatColor::RED, messages::UPGRADE_FAILED),
        (Outcome::Fail, _) => {
            answer.effect(FAIL_EFFECT);
            answer.say(ChatColor::RED, messages::SCROLL_USED);
            answer.middle(messages::UPGRADE_SAVED);
        }
    }
    if let Some(shout) = shout {
        answer.shout(&shout);
    }
    answer.end(ShopEnd::NPC);
    Ok(())
}

/// Whether an item rolled "fixed" (D145).
#[must_use]
pub fn is_fixed(item: &game_api::items::ItemInstance) -> bool {
    item.lines.as_deref().is_some_and(|lines| lines.fixed)
}

fn refused(ctx: &mut Ctx<'_>, player: PlayerKey) -> Result<(), PacketError> {
    refuse::end_dancing(ctx, player);
    Err(PacketError::NotNow)
}

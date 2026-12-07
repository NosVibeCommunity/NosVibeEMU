//! A member's family summary in its social cache (`world::social::FamilySummary`): what the realm's card says (the
//! family, its level, faction and upgrades, the member's rank and warehouse right) and what the content makes of the
//! upgrades (the attack and defence and potion percents, the members the family takes, the warehouse's slots). The
//! other systems read it without asking the realm (the stat sheet, the potions, the shop, the map's tags).

use crate::Reads;
use content::reload::ContentPart;
use content::{Diff, FamilyUpgradeKind, View};
use game_api::realm::families::{FamilyCard, FamilyLimits};
use game_api::social::FamilySummary;
use game_api::{Ctx, Event, MapInstanceId, PlayerKey, Registrar};
use ids::ItemVnum;
use std::collections::BTreeMap;

/// Registers the reconcilers of the family rules and of the items' attributes (an upgrade item's `family_upgrade`):
/// each member's summary worked out again.
pub fn register(r: &mut Registrar<'_>) {
    r.reconcile(ContentPart::FamilyRules, reconcile, None);
    r.reconcile(ContentPart::ItemAttributes, reconcile, None);
}

/// The highest level bought of each upgrade kind (the lower ones no longer apply: the client's texts).
///
/// Source: the client's Salim texts ("When you acquire higher level skills, lower level ones will no longer be
/// applied"); reference servers, the upgrade purchase (the value of the highest level replaces the lower one).
#[must_use]
pub fn levels(view: View<'_, Reads>, upgrades: &[u32]) -> BTreeMap<FamilyUpgradeKind, u8> {
    let mut levels = BTreeMap::new();
    for &vnum in upgrades {
        let Some(upgrade) = view
            .item_attributes(ItemVnum::new(vnum))
            .and_then(|attributes| attributes.family_upgrade)
        else {
            continue;
        };
        let level = levels.entry(upgrade.kind).or_insert(0);
        *level = (*level).max(upgrade.level);
    }
    levels
}

/// The summary of `card` under `view`.
#[must_use]
pub fn of(view: View<'_, Reads>, card: &FamilyCard) -> FamilySummary {
    let rules = view.family_rules();
    let levels = levels(view, &card.upgrades);
    let value = |kind| levels.get(&kind).and_then(|&level| rules.upgrade_value(kind, level));
    let percent = |kind| value(kind).map_or(0, |v| u8::try_from(v).unwrap_or(u8::MAX));
    let mut summary = FamilySummary::new(card.id, &card.name, card.level, card.authority.code());
    summary.faction = card.faction;
    summary.warehouse = card.warehouse;
    summary.upgrades = card.upgrades.clone();
    summary.attack_defence = percent(FamilyUpgradeKind::AttackDefence);
    summary.potion = percent(FamilyUpgradeKind::Potion);
    summary.capacity = value(FamilyUpgradeKind::Members).unwrap_or(rules.members().base_capacity);
    summary.stash = value(FamilyUpgradeKind::Warehouse).unwrap_or(0);
    summary
}

/// The summary `summary` worked out again under `view` (a reload of the rules or the items).
fn redone(view: View<'_, Reads>, summary: &FamilySummary) -> FamilySummary {
    let card = FamilyCard {
        id: summary.id,
        name: summary.name.clone(),
        level: summary.level,
        faction: summary.faction,
        authority: game_api::realm::families::Authority::from_code(summary.rank)
            .unwrap_or(game_api::realm::families::Authority::Member),
        upgrades: summary.upgrades.clone(),
        warehouse: summary.warehouse,
    };
    of(view, &card)
}

/// The limits a request sends (the realm reads no content): the family's capacity (its members upgrade, else the
/// base), the deputies, the rejoin cooldown, the histories' lengths.
#[must_use]
pub fn limits(view: View<'_, Reads>, family: Option<&FamilySummary>) -> FamilyLimits {
    let rules = view.family_rules();
    FamilyLimits {
        capacity: family.map_or(rules.members().base_capacity, |f| f.capacity),
        max_deputies: rules.members().max_deputies,
        cooldown: i64::from(rules.members().rejoin_cooldown_hours) * 3_600_000_000,
        max_logs: rules.history().max_entries,
        max_stash_logs: rules.history().max_warehouse_entries,
    }
}

/// `player`'s family summary, if it is in a family.
#[must_use]
pub fn family<'c>(ctx: &'c Ctx<'_>, player: PlayerKey) -> Option<&'c FamilySummary> {
    ctx.world().social().cache(player)?.family.as_ref()
}

/// Sets `player`'s summary; [`Event::FamilyChanged`] when it changed (the stat sheet, the directory's profile, the
/// map's tags follow).
pub fn set(ctx: &mut Ctx<'_>, player: PlayerKey, summary: Option<FamilySummary>) {
    let cache = ctx.social_mut().cache_mut(player);
    if cache.family == summary {
        return;
    }
    cache.family = summary;
    ctx.emit(Event::FamilyChanged { player });
}

/// The family rules or the items' attributes changed: each member of the instance has its summary worked out again
/// (its bonuses, capacity and warehouse slots), its sheet rebuilt when they changed ([`Event::FamilyChanged`]).
///
/// Source: ours (D163: the bonuses are content, reconciled like every derived value; R1-8).
pub fn reconcile(ctx: &mut Ctx<'_>, _diff: &Diff, instance: MapInstanceId) {
    let count = ctx.world().instance(instance).map_or(0, |open| open.players().len());
    let view = ctx.view::<Reads>();
    for index in 0..count {
        let Some(&player) = ctx
            .world()
            .instance(instance)
            .and_then(|open| open.players().get(index))
        else {
            break;
        };
        let Some(summary) = family(ctx, player) else {
            continue;
        };
        let again = redone(view, summary);
        set(ctx, player, Some(again));
    }
}

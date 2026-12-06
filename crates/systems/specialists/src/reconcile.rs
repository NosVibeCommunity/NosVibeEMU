//! The specialists system's reconcilers (`docs/spec/content/reload.md` §5; the reload table of `docs/plan/phase-6.md`,
//! D126): a transformation keeps its card's item `morph` (the look and the quick bar it uses), so a commit that changes
//! the card's definition repairs it on every open instance:
//!
//! - the card no longer a player's specialist card (removed, inert, another kind, a partner's, no look): the player
//!   turns back ([`crate::transform::Why::Aborted`]);
//! - its `morph` changed: the transformation takes the new one and the map gets the `c_mode` again
//!   ([`game_api::Event::Transformed`] is not raised: nothing else changed).
//!
//! The checker finds a transformed player whose card's definition does not give the morph it keeps.

use crate::Reads;
use crate::transform::{Why, card_morph, turn_back};
use content::View;
use content::reload::ContentPart;
use game_api::{Ctx, MapInstanceId, Player, Reconciler};
use ids::{EquipSlot, ItemKind};
use packets::world::CharacterMode;

/// The parts a transformation derives from, with the reconciler.
pub const RECONCILERS: [(ContentPart, Reconciler); 2] = [
    (ContentPart::ItemStats, |ctx, _, instance| run(ctx, instance)),
    (ContentPart::ItemAttributes, |ctx, _, instance| run(ctx, instance)),
];

/// The morph `player`'s transformation should have under `view`: `None` when its card no longer transforms.
fn expected_morph(view: View<'_, Reads>, player: &Player) -> Option<u16> {
    let t = player.specialist.as_deref()?;
    let card = player
        .items()
        .worn_in(EquipSlot::Specialist)
        .filter(|card| card.id == t.card)?;
    let stats = view.item(card.vnum)?;
    let player_card = stats.kind == ItemKind::Specialist && stats.specialist.is_some_and(|s| !s.partner);
    if !player_card {
        return None;
    }
    card_morph(view.item_attributes(card.vnum)?)
}

/// Every transformed player of the instance.
fn run(ctx: &mut Ctx<'_>, instance: MapInstanceId) {
    let view = ctx.view::<Reads>();
    let count = ctx.world().instance(instance).map_or(0, |open| open.players().len());
    let mut index = 0;
    while index < count {
        let Some(&player) = ctx
            .world()
            .instance(instance)
            .and_then(|open| open.players().get(index))
        else {
            break;
        };
        index += 1;
        let Some(p) = ctx.player(player) else {
            continue;
        };
        let Some(kept) = p.specialist.as_deref().map(|t| t.morph) else {
            continue;
        };
        match expected_morph(view, p) {
            None => turn_back(ctx, player, Why::Aborted),
            Some(morph) if morph != kept => {
                if let Some(t) = ctx.player_mut(player).and_then(|p| p.specialist.as_deref_mut()) {
                    t.morph = morph;
                }
                let Some(p) = ctx.player(player) else {
                    continue;
                };
                let packet: CharacterMode = mode(p, morph);
                if let Some(audience) = crate::points::audience(p, player) {
                    ctx.broadcast(audience, &packet);
                }
            }
            Some(_) => {}
        }
    }
}

/// `c_mode` of a transformed player with `morph`: presence's form, built here for the reconciler's one packet.
fn mode(player: &Player, morph: u16) -> CharacterMode {
    let card = player.items().worn_in(EquipSlot::Specialist);
    CharacterMode {
        entity: packets::entity::EntityRef::player(player.character()),
        morph: u32::from(morph),
        morph_upgrade: card.map_or(0, |card| card.upgrade),
        morph_upgrade_2: card.map_or(0, |card| card.specialist().wings),
        arena_winner: 0,
        size: SIZE,
        wings_morph: 0,
    }
}

/// The size a character is drawn at (presence's default: reference server, the player entity's default size).
const SIZE: u8 = 100;

/// Checks every transformed player of the shard: its card still transforms, with the morph it keeps.
pub fn check(ctx: &Ctx<'_>, violations: &mut Vec<String>) {
    let view = ctx.view::<Reads>();
    for (_, player) in ctx.world().players() {
        let Some(t) = player.specialist.as_deref() else {
            continue;
        };
        match expected_morph(view, player) {
            Some(morph) if morph == t.morph => {}
            Some(morph) => violations.push(format!(
                "{} is transformed with morph {} where its card gives {morph}",
                player.name, t.morph
            )),
            None => violations.push(format!(
                "{} is transformed with a card that no longer transforms",
                player.name
            )),
        }
    }
}

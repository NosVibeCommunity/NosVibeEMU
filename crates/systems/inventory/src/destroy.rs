//! Destroying an item: `b_i`, after two questions (`docs/spec/items/inventory.md` §3).

use crate::{listing, messages};
use game_api::items::{ItemEvent, ItemEventKind, ItemPlace};
use game_api::{Ctx, PacketError, PlayerKey};
use ids::Pocket;
use packets::items::DestroyItem;

/// The `b_i` step of the first Yes.
pub const FIRST_YES: u8 = 1;
/// The `b_i` step of the second Yes: the item is destroyed.
pub const DESTROY: u8 = 2;
/// The `b_i` step of a No.
pub const NO: u8 = 5;

/// `b_i <pocket> <slot> [step]`: without a step, the first question (`dlg`: Yes sends `b_i <pocket> <slot> 1`, No
/// `b_i 0 0 5`); step 1, the second (Yes `b_i <pocket> <slot> 2`, No `b_i <pocket> <slot> 5`); step 2 destroys the
/// whole item: the slot's `ivn` empties it, and the item event `destroyed` (source `client b_i`) goes into the next
/// save. Any other step does nothing.
///
/// Source: reference server, `b_i` handler (its two dialogs and their answers; the removal of the whole amount).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `b_i`; [`PacketError::NotNow`] for a code no pocket has, an
/// empty slot, a step that is not 1 or 2, a player on no map.
pub fn destroy(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: DestroyItem = game_api::decode(line)?;
    if crate::messages::trading(ctx, player) || crate::messages::busy(ctx, player) {
        return Err(PacketError::NotNow);
    }
    let pocket = Pocket::from_code(packet.pocket).ok_or(PacketError::NotNow)?;
    let place = ItemPlace::Pocket(pocket, packet.slot);
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    p.location().ok_or(PacketError::NotNow)?;
    p.items().get(place).ok_or(PacketError::NotNow)?;
    let (code, slot) = (i64::from(packet.pocket), i64::from(packet.slot));
    match packet.step {
        None => {
            let yes = [code, slot, i64::from(FIRST_YES)];
            messages::dialog(
                ctx,
                player,
                ("b_i", &yes),
                ("b_i", &[0, 0, i64::from(NO)]),
                messages::ASK_DESTROY,
            );
            Ok(())
        }
        Some(FIRST_YES) => {
            let (yes, no) = ([code, slot, i64::from(DESTROY)], [code, slot, i64::from(NO)]);
            messages::dialog(ctx, player, ("b_i", &yes), ("b_i", &no), messages::SURE_DESTROY);
            Ok(())
        }
        Some(DESTROY) => {
            let now = ctx.now();
            let items = ctx.player_mut(player).ok_or(PacketError::NotNow)?.items_mut();
            let item = items.remove(place).ok_or(PacketError::NotNow)?;
            items.log(ItemEvent {
                at: now,
                kind: ItemEventKind::Destroyed,
                item: Some(item.id),
                vnum: item.vnum,
                amount: item.amount,
                source: "client b_i".into(),
                detail: None,
            });
            listing::send_slot(ctx, player, place);
            Ok(())
        }
        Some(_) => Err(PacketError::NotNow),
    }
}

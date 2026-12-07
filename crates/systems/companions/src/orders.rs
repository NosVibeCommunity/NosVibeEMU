//! The client's orders to its mates (`docs/spec/companions/entities.md` §5; D116: the client drives them, the server
//! checks each order): `ptctl` moves them, `say_p` makes one speak.

use crate::Reads;
use crate::team::owner_audience;
use game_api::{Audience, Ctx, PacketError, Player, PlayerKey};
use packets::chat::{ChatColor, ChatText, Speech};
use packets::companions::{MateSay, MoveMates};
use packets::entity::EntityRef;
use packets::movement::Moved;

/// The chat colour of a mate's line.
///
/// Source: reference server, chat colour "mate" (2).
pub const MATE_COLOR: ChatColor = ChatColor::new(2);

/// The most characters a mate's line keeps; the rest is cut.
///
/// Source: reference server, the `say_p` handler (cut at 60).
pub const SAY_MAX: usize = 60;

/// `ptctl <map> <n> {<id> <x> <y>}`: each of the player's own mates named goes to its cell, if it is alive, may move
/// (no `cannot_move` state on its sheet), the cell walkable, and at most `order_distance` cells (octile) from where it
/// stands; the owner gets the mate's `cond` (its sheet's speed and states) for each order it names, the others of the
/// map its `mv 2` at its sheet's speed (the client moved it already). An ID that is not one of the player's mates on
/// its map is skipped.
///
/// Source: reference server, the `ptctl` handler (the checks in its order: alive, may move, the cell not blocked,
/// distance at most 20; `cond` to the owner first; the walk to the map but the sender).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `ptctl`; [`PacketError::NotNow`] when the player stands on no
/// map.
pub fn move_mates(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let request: MoveMates = game_api::decode(line)?;
    let at = ctx
        .player(player)
        .and_then(Player::location)
        .ok_or(PacketError::NotNow)?;
    let view = ctx.view::<Reads>();
    let order_distance = u32::from(view.companions().limits().order_distance);
    let grid = view.grid(at.map).ok_or(PacketError::NotNow)?;
    for order in request.orders.iter() {
        let Some(mate) = crate::look::own_mate(ctx.world(), player, order.id) else {
            continue;
        };
        let Some((alive, from, at)) = ctx
            .world()
            .mate_record(mate)
            .map(|(m, record)| (record.is_alive(), m.cell(), record.at()))
        else {
            continue;
        };
        if !alive {
            continue;
        }
        let id = order.id;
        let shown = crate::sheet::numbers(ctx, player, at);
        let speed = shown.speed;
        ctx.send(player, &crate::team::condition(id, shown));
        let to = content::CellPos { x: order.x, y: order.y };
        if shown.cannot_move || !grid.is_walkable(to) || rules::position::octile_distance(from, to) > order_distance {
            continue;
        }
        if ctx.move_mate(mate, to).is_err() {
            continue;
        }
        let Some(audience) = ctx.player(player).and_then(|p| owner_audience(p, player)) else {
            continue;
        };
        let walk = Moved {
            entity: EntityRef::npc(id),
            x: to.x,
            y: to.y,
            speed,
        };
        if let Audience::Instance(instance) = audience {
            ctx.broadcast(Audience::InstanceExcept(instance, player), &walk);
        }
    }
    Ok(())
}

/// `say_p <id> <text>`: one of the player's mates says the text (its first [`SAY_MAX`] characters) to the map, the
/// player included (`say 2 <id> 2 <text>`). Nothing for an empty line or an ID not of its mates.
///
/// Source: reference server, the `say_p` handler (cut at 60 characters, the mate's `say` in the mate colour to the
/// map).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `say_p`; [`PacketError::NotNow`] when the player stands on no
/// map.
pub fn say(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let request: MateSay<'_> = game_api::decode(line)?;
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    let audience = owner_audience(p, player).ok_or(PacketError::NotNow)?;
    let raw = request.message.raw();
    if raw.is_empty() {
        return Ok(());
    }
    if ctx.is_muted(player) {
        crate::messages::middle(ctx, player, crate::messages::MUTED);
        return Ok(());
    }
    if crate::look::own_mate(ctx.world(), player, request.id).is_none() {
        return Ok(());
    }
    let end = raw.char_indices().nth(SAY_MAX).map_or(raw.len(), |(at, _)| at);
    let speech = Speech {
        speaker: EntityRef::npc(request.id).into(),
        color: MATE_COLOR,
        message: ChatText::new(raw.get(..end).unwrap_or(raw)),
    };
    ctx.broadcast(audience, &speech);
    Ok(())
}

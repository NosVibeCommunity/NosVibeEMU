//! The map join slots that draw the joiner's own character and its map (`docs/spec/world/entry.md` §2).
//!
//! Each contributor sends one packet to the player who joins. What the world does not hold yet (reputation) is sent
//! as the reference server sends it for a level-1 character (plan D29); `entry.md` lists each such value as an open
//! question until its system exists. The levels (`lev`) are the rewards system's (task 5.8). What it wears is [`crate::look`]'s; the character window
//! (`stat`, `cond`, `sc`) is the stats system's, from the stat sheet (task 4.7).

use crate::Reads;
use content::{MapAttributesRef, View};
use game_api::{Ctx, Location, Player, PlayerKey, World};
use packets::world::{CharacterInfo, ClientMap, MapArrival};

/// The size a character is drawn at unless something changed it (reference server: player entity's default size).
pub const DEFAULT_SIZE: u8 = packets::world::CharacterScale::PLAYER_NORMAL;

/// The size `player` is drawn at in `in`, `c_mode` and `char_sc`: a game master's `player.size` while set (D175),
/// else [`DEFAULT_SIZE`].
///
/// Source: reference server, the player `in` and `c_mode` generators (both write the player entity's size, 100 by
/// default, which its `size` command changes).
#[must_use]
pub fn shown_size(world: &World, player: PlayerKey) -> u8 {
    world.gm_overrides().size(player).unwrap_or(DEFAULT_SIZE)
}

/// The direction `at` always gives (reference server: `at` generation, which never sets it).
pub const ARRIVAL_DIRECTION: u8 = 2;

/// The reputation icon of a character whose rank the reputation table does not give: `0` (reference server: the
/// icon is the rank of the reputation table, `0` when no rank matches; the table is game data of a later phase).
pub const REPUTATION_ICON: i16 = 0;

/// `c_info`: who the character is.
///
/// Source: reference server, `c_info` generation.
pub fn send_info(ctx: &mut Ctx<'_>, player: PlayerKey) {
    ctx.send_with(player, |world, out| {
        let Some(p) = world.player(player) else {
            return;
        };
        let form = crate::look::form(p);
        // The family and the player's rank in it: `<family>.-1 <name>(<rank>)`, or `-1 -` (task 8.5).
        let family = crate::visibility::family_of(world, player);
        let family_name = family.map_or_else(|| "-".to_owned(), |f| format!("{}({})", f.name, rank_name(f.rank)));
        out.packet(&CharacterInfo {
            name: &p.name,
            unknown_1: "-",
            group: Default::default(),
            family: crate::visibility::family_ref(family),
            family_name: &family_name,
            character: p.character(),
            authority: if p.role().is_game_master() { 3 } else { 0 },
            gender: p.appearance.gender,
            hair_style: p.appearance.hair_style,
            hair_color: p.appearance.hair_color,
            class: p.appearance.class,
            reputation_icon: REPUTATION_ICON,
            compliment: 0,
            morph: u32::from(form.morph),
            invisible: p.flags.invisible,
            family_level: family.map_or(0, |f| f.level),
            specialist_upgrade: form.upgrade,
            morph_upgrade: form.upgrade,
            arena_winner: 0,
        });
    });
}

/// A family rank's name as `c_info` and `gidx` show it (the client's authority codes: head 0, deputy 1, keeper 2,
/// member 3).
///
/// Source: reference servers, the family authority enum and the `c_info` family field (research 2 §1.4).
#[must_use]
pub const fn rank_name(rank: u8) -> &'static str {
    match rank {
        0 => "Head",
        1 => "Deputy",
        2 => "Keeper",
        _ => "Member",
    }
}

/// `c_mode`: the form the character is drawn as ([`crate::look::mode`]).
///
/// Source: reference server, `c_mode` generation.
pub fn send_mode(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let size = shown_size(ctx.world(), player);
    let Some(packet) = ctx.player(player).map(|p| crate::look::mode(p, size)) else {
        return;
    };
    ctx.send(player, &packet);
}

/// `at`: the map to load (the client map it is drawn as) and the cell the character stands on.
///
/// Source: reference server, `at` generation.
pub fn send_arrival(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let view = ctx.view::<Reads>();
    let Some((p, at, map)) = standing(ctx, view, player) else {
        return;
    };
    let Some(client_map) = view.client_map(at.map) else {
        return;
    };
    let packet = MapArrival {
        character: p.character(),
        map: client_map,
        x: at.cell.x,
        y: at.cell.y,
        direction: ARRIVAL_DIRECTION,
        gm_flag: gm_flag(p),
        music: map.music(),
        unknown_7: -1,
    };
    ctx.send(player, &packet);
}

/// `c_map`: the name of the map entered.
///
/// Source: reference server, `c_map` generation (`entering` = 1 on a join).
pub fn send_map_name(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let view = ctx.view::<Reads>();
    let Some((_, _, map)) = standing(ctx, view, player) else {
        return;
    };
    let packet = ClientMap {
        unknown_0: 0,
        name_id: map.name_id(),
        entering: true,
    };
    ctx.send(player, &packet);
}

/// `2` for a game master, `0` otherwise, as `at` and `in` carry it (reference server: `at` and `in` generation).
#[must_use]
pub fn gm_flag(player: &Player) -> u8 {
    if player.role().is_game_master() { 2 } else { 0 }
}

/// The player, where it stands and its map's definition, when it stands on a map of the content.
fn standing<'c, 'w>(
    ctx: &'w Ctx<'_>,
    view: View<'c, Reads>,
    key: PlayerKey,
) -> Option<(&'w Player, Location, MapAttributesRef<'c>)> {
    let player = ctx.player(key)?;
    let at = player.location()?;
    let map = view.map(at.map)?;
    Some((player, at, map))
}

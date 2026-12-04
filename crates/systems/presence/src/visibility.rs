//! Who sees whom on a map (`docs/spec/world/visibility.md`): the audience is the whole map instance (plan D19), and an
//! invisible game master is in no one's view.

use crate::character::{DEFAULT_SIZE, REPUTATION_ICON, gm_flag};
use game_api::{Audience, Ctx, Event, Location, Player, PlayerKey};
use packets::entity::EntityRef;
use packets::world::{ClientMap, EntityOut, MapLeft, PlayerIn, PlayerTag, UpgradeRarity, WornItems};

/// `in`'s entry effect field when the joiner is told of a player already there: `0`.
///
/// Source: reference server, map join (the joiner receives each present player's `in` with the effect shown, `0`;
/// each present player receives the joiner's without it, `1`). The field's meaning is the reference server's comment
/// ("0 when the in effect is shown"); `visibility.md` keeps it as an open question.
pub const PRESENT_TO_JOINER: bool = false;

/// `in`'s entry effect field when the players present are told of the joiner: `1` (see [`PRESENT_TO_JOINER`]).
pub const JOINER_TO_PRESENT: bool = true;

/// Whether the other players see `player`: everyone but an invisible game master.
///
/// Source: reference server, map join and leave (an invisible game master's `in` and `out` are never sent, and the
/// players it would see are still sent to it).
#[must_use]
pub const fn is_seen(player: &Player) -> bool {
    !player.flags.invisible
}

/// The map join slot of the players present: the joiner gets an `in` for each player already on the map that it may
/// see, in the order they arrived.
pub fn send_players_present(ctx: &mut Ctx<'_>, joiner: PlayerKey) {
    let Some(instance) = ctx.player(joiner).and_then(Player::instance) else {
        return;
    };
    let present = ctx.world().instance(instance).map_or(0, |map| map.players().len());
    // By index, not over a copy of the list: each `in` borrows its player's name from the world while it is sent.
    for index in 0..present {
        ctx.send_with(joiner, |world, out| {
            let Some(&other) = world.instance(instance).and_then(|map| map.players().get(index)) else {
                return;
            };
            if other == joiner {
                return;
            }
            if let Some((player, at)) = visible(world.player(other)) {
                out.packet(&player_in(player, at, PRESENT_TO_JOINER));
            }
        });
    }
}

/// On [`Event::JoinedMap`]: every other player of the map gets the joiner's `in`, unless the joiner is invisible.
pub fn announce_arrival(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::JoinedMap { player } = *event else {
        return;
    };
    let Some(instance) = ctx.player(player).and_then(Player::instance) else {
        return;
    };
    ctx.broadcast_with(Audience::MapExcept(instance, player), |world, out| {
        if let Some((joiner, at)) = visible(world.player(player)) {
            out.packet(&player_in(joiner, at, JOINER_TO_PRESENT));
        }
    });
}

/// On [`Event::LeftMap`]: the leaver gets `c_map` (leaving) and `mapout`; every player left on the map gets its
/// `out`, unless it is invisible.
///
/// Source: reference server, map leave event.
pub fn announce_departure(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::LeftMap { player, from } = *event else {
        return;
    };
    let Some((character, seen)) = ctx.player(player).map(|p| (p.character(), is_seen(p))) else {
        return;
    };
    if let Some(map) = ctx.content().map(from.map) {
        let leaving = ClientMap {
            unknown_0: 0,
            name_id: map.name_id(),
            entering: false,
        };
        ctx.send(player, &leaving);
    }
    ctx.send(player, &MapLeft);
    if seen {
        let out = EntityOut {
            entity: EntityRef::player(character),
        };
        ctx.broadcast(Audience::Map(from.instance), &out);
    }
}

/// A player and where it stands, when it stands on a map and others may see it.
fn visible(player: Option<&Player>) -> Option<(&Player, Location)> {
    let player = player.filter(|p| is_seen(p))?;
    Some((player, player.location()?))
}

/// A player's `in`: how it looks without items, where it stands and which way it faces.
///
/// Source: reference server, player `in` generation; the values the world does not hold yet are those of a
/// character without items, family, group, fairy or form (plan D29).
#[must_use]
pub fn player_in(player: &Player, at: Location, no_entry_effect: bool) -> PlayerIn<'_> {
    PlayerIn {
        kind: PlayerTag,
        name: &player.name,
        unknown_2: "-",
        character: player.character(),
        x: at.cell.x,
        y: at.cell.y,
        direction: player.direction,
        gm_flag: gm_flag(player),
        gender: player.appearance.gender,
        hair_style: player.appearance.hair_style,
        hair_color: player.appearance.hair_color,
        class: player.appearance.class,
        worn: WornItems::default(),
        hp_percent: percent(player.hp),
        mp_percent: percent(player.mp),
        sitting: player.flags.sitting,
        group: Default::default(),
        fairy_flag: 0,
        fairy_element: 0,
        fairy_boosted: false,
        fairy_morph: 0,
        no_entry_effect,
        morph: 0,
        main_weapon: UpgradeRarity::NONE,
        armor: UpgradeRarity::NONE,
        family: Default::default(),
        family_name: "-",
        reputation_icon: REPUTATION_ICON,
        // The reference server's `in` carries the non-game-master invisibility only (a skill's); a game master's is
        // never sent.
        invisible: false,
        morph_upgrade: 0,
        faction: 0,
        morph_upgrade_2: 0,
        level: player.levels.level,
        family_level: 0,
        unknown_33: "0|0|0",
        arena_winner: 0,
        compliment: 0,
        size: DEFAULT_SIZE,
        hero_level: player.levels.hero,
        title: ids::ItemVnum::new(0),
    }
}

/// HP or MP in percent of the maximum: the stored value is both until stat sheets exist (plan D29), so `100`, or `0`
/// at none.
const fn percent(value: u32) -> u8 {
    if value == 0 { 0 } else { 100 }
}

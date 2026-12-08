//! Who sees whom on a map (`docs/spec/world/visibility.md`): the audience is the whole map instance and its linked
//! instance (plan D19), and an invisible game master is in no one's view.

use crate::Reads;
use crate::character::{REPUTATION_ICON, gm_flag};
use crate::look::{fairy, marks};
use content::View;
use game_api::World;
use game_api::social::FamilySummary;
use game_api::{Audience, Ctx, Event, Location, MapInstanceId, Player, PlayerKey};
use ids::EquipSlot;
use packets::companions::Nullable;
use packets::entity::EntityRef;
use packets::world::{ClientMap, EntityOut, FamilyRef, Invisibility, MapLeft, PlayerIn, PlayerTag};

/// `in`'s entry effect field when the joiner is told of a player already there: `0`.
///
/// Source: reference server, map join (the joiner receives each present player's `in` with the effect shown, `0`;
/// each present player receives the joiner's without it, `1`). The field's meaning is the reference server's comment
/// ("0 when the in effect is shown"); `visibility.md` keeps it as an open question.
pub const PRESENT_TO_JOINER: bool = false;

/// `in`'s entry effect field when the players present are told of the joiner: `1` (see [`PRESENT_TO_JOINER`]).
pub const JOINER_TO_PRESENT: bool = true;

/// `in`'s entry effect field across a link, both ways (the joiner told of the linked map's players, and they of the
/// joiner): `0`, the effect shown.
///
/// Source: reference server, map join (its branch for the town and its sea twin sends each side the other's `in`
/// with the in-effect shown, then the forced `cl`, in both directions).
pub const ACROSS_THE_LINK: bool = false;

/// Whether the other players see `player`: everyone but an invisible game master.
///
/// Source: reference server, map join and leave (an invisible game master's `in` and `out` are never sent, and the
/// players it would see are still sent to it).
#[must_use]
pub const fn is_seen(player: &Player) -> bool {
    !player.flags.invisible
}

/// The map join slot of the players present: the joiner gets an `in` for each player already on the map that it may
/// see, in the order they arrived, then for each player of the linked map's instance an `in` (effect shown, field
/// `0`) followed by a `cl` that draws it as invisible (`visibility.md` §1-2).
///
/// Source: reference server, map join (the players of the town and its sea twin: `in`, then the forced `cl`).
pub fn send_players_present(ctx: &mut Ctx<'_>, joiner: PlayerKey) {
    let view = ctx.view::<Reads>();
    let Some(instance) = ctx.player(joiner).and_then(Player::instance) else {
        return;
    };
    let linked = ctx.linked_instance::<crate::Reads>(instance);
    for (heard, across) in [(Some(instance), false), (linked, true)] {
        let Some(heard) = heard else {
            continue;
        };
        let present = ctx.world().instance(heard).map_or(0, |map| map.players().len());
        // By index, not over a copy of the list: each `in` borrows its player's name from the world while it is sent.
        for index in 0..present {
            let Some(&other) = ctx.world().instance(heard).and_then(|map| map.players().get(index)) else {
                continue;
            };
            if other == joiner {
                continue;
            }
            let effect = if across { ACROSS_THE_LINK } else { PRESENT_TO_JOINER };
            ctx.send_with(joiner, |world, out| {
                if let Some((player, at)) = visible(world.player(other)) {
                    out.packet(&player_in(
                        view,
                        player,
                        at,
                        effect,
                        family_of(world, other),
                        crate::character::shown_size(world, other),
                    ));
                }
            });
            if across && let Some(player) = ctx.player(other).filter(|p| is_seen(p)) {
                let mark = across_the_link(player);
                ctx.send(joiner, &mark);
            }
        }
    }
}

/// On [`Event::JoinedMap`]: every other player of the map gets the joiner's `in` with the entry effect left out
/// (field `1`); every player of its linked instance gets it with the effect shown (field `0`), then its `cl`, drawing
/// it as invisible. Nothing when the joiner is invisible.
///
/// Source: reference server, map join (the joiner's `in` to the map without the effect; to the players of the linked
/// map `in` with the effect and the forced `cl`).
pub fn announce_arrival(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::JoinedMap { player } = *event else {
        return;
    };
    let view = ctx.view::<Reads>();
    let Some(instance) = ctx.player(player).and_then(Player::instance) else {
        return;
    };
    ctx.broadcast_with(Audience::InstanceExcept(instance, player), |world, out| {
        if let Some((joiner, at)) = visible(world.player(player)) {
            out.packet(&player_in(
                view,
                joiner,
                at,
                JOINER_TO_PRESENT,
                family_of(world, player),
                crate::character::shown_size(world, player),
            ));
        }
    });
    if let Some(linked) = ctx.linked_instance::<crate::Reads>(instance) {
        ctx.broadcast_with(Audience::Instance(linked), |world, out| {
            if let Some((joiner, at)) = visible(world.player(player)) {
                out.packet(&player_in(
                    view,
                    joiner,
                    at,
                    ACROSS_THE_LINK,
                    family_of(world, player),
                    crate::character::shown_size(world, player),
                ));
            }
        });
    }
    mark_across_the_link(ctx, instance, player);
}

/// Sends the players of `instance`'s linked instance the `cl` that draws `player` as invisible, unless the other
/// players do not see it (an invisible game master): written once for all of them. Called after its `in` went across.
pub fn mark_across_the_link(ctx: &mut Ctx<'_>, instance: MapInstanceId, player: PlayerKey) {
    let Some(linked) = ctx.linked_instance::<crate::Reads>(instance) else {
        return;
    };
    let Some(mark) = ctx.player(player).filter(|p| is_seen(p)).map(across_the_link) else {
        return;
    };
    ctx.broadcast(Audience::Instance(linked), &mark);
}

/// On [`Event::Linked`] (a commit linked two open instances' maps, `docs/spec/content/reload.md` §5): each side's
/// players are drawn to the other's as a join across the link draws them: every player of one instance that others
/// see gets an `in` (effect shown, field `0`) then its `cl` to every player of the other, both ways.
///
/// Source: reference server, map join (its branch for the town and its sea twin: each side gets the other's `in`
/// with the effect shown, then the forced `cl`), which is what the new link would have sent at each join.
pub fn draw_across_a_new_link(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::Linked { instance, linked } = *event else {
        return;
    };
    let view = ctx.view::<Reads>();
    for (from, to) in [(instance, linked), (linked, instance)] {
        let present = ctx.world().instance(from).map_or(0, |map| map.players().len());
        // By index, not over a copy of the list: each `in` borrows its player's name from the world while it is sent.
        for index in 0..present {
            let Some(&player) = ctx.world().instance(from).and_then(|map| map.players().get(index)) else {
                continue;
            };
            ctx.broadcast_with(Audience::Instance(to), |world, out| {
                if let Some((shown, at)) = visible(world.player(player)) {
                    out.packet(&player_in(
                        view,
                        shown,
                        at,
                        ACROSS_THE_LINK,
                        family_of(world, player),
                        crate::character::shown_size(world, player),
                    ));
                }
            });
            if let Some(mark) = ctx.player(player).filter(|p| is_seen(p)).map(across_the_link) {
                ctx.broadcast(Audience::Instance(to), &mark);
            }
        }
    }
}

/// The `cl` a player of a linked map is shown with: drawn as invisible.
///
/// Source: reference server, the forced invisibility packet of the map join's linked maps.
#[must_use]
pub fn across_the_link(player: &Player) -> Invisibility {
    Invisibility {
        character: player.character(),
        invisible: true,
        gm_invisible: player.flags.invisible,
    }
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
    if let Some(map) = ctx.view::<crate::Reads>().map(from.map) {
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

/// The family summary of `player` in the world's social cache (task 8.5): what `in` and `c_info` show of it.
#[must_use]
pub fn family_of(world: &World, player: PlayerKey) -> Option<&FamilySummary> {
    world.social().cache(player)?.family.as_ref()
}

/// The family as `in` and `c_info` name it: `<family>.-1`, or `-1` without one.
#[must_use]
pub fn family_ref(family: Option<&FamilySummary>) -> Nullable<FamilyRef> {
    Nullable(family.map(|f| FamilyRef {
        family: f.id.get(),
        unknown_1: -1,
    }))
}

/// A player's `in`: how it looks (what it wears, its fairy), where it stands and which way it faces, its family
/// (`<family>.-1 <name> … <family level>`, task 8.5) and its `size` ([`crate::character::shown_size`]: 100, or a game
/// master's `player.size`).
///
/// Source: reference server, player `in` generation; the values the world does not hold yet are those of a
/// character without group or form (plan D29).
#[must_use]
pub fn player_in<'p>(
    view: View<'_, Reads>,
    player: &'p Player,
    at: Location,
    no_entry_effect: bool,
    family: Option<&'p FamilySummary>,
    size: u8,
) -> PlayerIn<'p> {
    let items = player.items();
    let fairy = fairy(view, items);
    let form = crate::look::form(player);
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
        worn: crate::look::shown_items(player),
        hp_percent: percent(player.hp, player.stats.sheet.vitals().hp_max),
        mp_percent: percent(player.mp, player.stats.sheet.vitals().mp_max),
        sitting: player.flags.sitting,
        group: Default::default(),
        fairy_flag: fairy.flag,
        fairy_element: fairy.element,
        fairy_boosted: false,
        fairy_morph: u32::from(fairy.morph),
        no_entry_effect,
        morph: u32::from(form.morph),
        main_weapon: marks(items, EquipSlot::MainWeapon),
        armor: marks(items, EquipSlot::Armor),
        family: family_ref(family),
        family_name: family.map_or("-", |f| &f.name),
        reputation_icon: REPUTATION_ICON,
        // The reference server's `in` carries the non-game-master invisibility only (a skill's); a game master's is
        // never sent.
        invisible: false,
        morph_upgrade: form.upgrade,
        faction: faction_shown(
            family,
            player.role().is_game_master(),
            view.map(at.map).is_some_and(|map| map.flags().is_faction()),
        ),
        morph_upgrade_2: form.wings,
        level: player.levels.level,
        family_level: family.map_or(0, |f| f.level),
        unknown_33: "0|0|0",
        arena_winner: 0,
        compliment: 0,
        size,
        hero_level: player.levels.hero,
        title: ids::ItemVnum::new(0),
    }
}

/// The faction a player's `in` shows (R1-13): on a map of the factions ([`content::MapFlag::Faction`]) its family's
/// (its own: D163), 3 angel, 4 demon; a game master's and anyone's elsewhere 0.
///
/// Source: reference server, the player `in` (`3` angel, `4` demon on Act 4's faction maps, never a game master's).
#[must_use]
pub fn faction_shown(family: Option<&FamilySummary>, game_master: bool, faction_map: bool) -> u8 {
    if game_master || !faction_map {
        return 0;
    }
    match family.map(|f| f.faction) {
        Some(1) => 3,
        Some(2) => 4,
        _ => 0,
    }
}

/// HP or MP in percent of the sheet's maximum, rounded down: `0` at none, at least `1` while any is left, at most
/// `100` (a current value above its maximum: the stored one at entry, open question 1 of `docs/spec/stats/api.md`).
/// A sheet not built yet (maximum `0`) shows `100` while any is left.
///
/// Source: reference server, the HP and MP percentages of `in` (`⌊current / maximum × 100⌋`, `0` at none or no
/// maximum, `1` instead of `0` while any is left); the cap and the unbuilt sheet are ours (council P4B, Y7).
#[must_use]
pub fn percent(current: u32, maximum: i32) -> u8 {
    let Ok(maximum) = u64::try_from(maximum) else {
        return if current == 0 { 0 } else { 100 };
    };
    if current == 0 {
        return 0;
    }
    if maximum == 0 {
        return 100;
    }
    let percent = (u64::from(current) * 100 / maximum).clamp(1, 100);
    u8::try_from(percent).unwrap_or(100)
}

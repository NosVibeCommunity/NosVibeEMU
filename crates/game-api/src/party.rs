//! The party list (`pinit`): one builder for the two systems that send it, the companions (a team member came, went
//! or changed) and the groups (a member joined or left), so the line is the same whoever sends it (D161;
//! `docs/spec/social/groups.md` §4). Both read the world only: neither depends on the other.

use crate::Ctx;
use packets::companions::{PartyList, PartyMate};
use packets::groups::{GROUP_SLOT_OFFSET, PartyEntries, PartyEntry, PartyMember};
use std::borrow::Cow;
use world::{Companion, MateKey, Player, PlayerKey, World};

/// The team members of `player` standing on its map, partner first.
#[must_use]
pub fn team_on_map(world: &World, player: PlayerKey) -> [Option<MateKey>; 2] {
    let mut team = [None; 2];
    if let Some(companions) = world.player(player).and_then(Player::companions) {
        for (slot, record) in team.iter_mut().zip(companions.team_members()) {
            *slot = record.mate().filter(|&mate| world.mate(mate).is_some());
        }
    }
    team
}

/// The group slot of `player` in its group: its place in join order + [`GROUP_SLOT_OFFSET`]; `None` outside a group.
///
/// Source: reference server, the group slot index (the pet's and partner's slots first, the members from 3).
#[must_use]
pub fn group_slot(world: &World, player: PlayerKey) -> Option<u8> {
    let social = world.social();
    let group = social.groups.get(social.groups.of(player)?)?;
    let place = u8::try_from(group.place(player)?).ok()?;
    Some(place.saturating_add(GROUP_SLOT_OFFSET))
}

/// The morph a player shows in its group's lines: its transformation's, else `0`.
#[must_use]
pub fn morph(player: &Player) -> u16 {
    player.specialist.as_deref().map_or(0, |t| t.morph)
}

/// Sends `pinit` to `player`: its team members on the map (partner first, each named by `name`), then, in a group,
/// every member in join order (the player too) with the group's number. `pinit 0` with neither.
///
/// Source: reference server, the party list generator (the mates by type, then the group's members; the member entry
/// of the pinned client: `groups.md` Q1).
pub fn send_list(ctx: &mut Ctx<'_>, player: PlayerKey, name: &dyn Fn(&Companion) -> String) {
    let team = team_on_map(ctx.world(), player);
    let names: [String; 2] = team.map(|mate| {
        mate.and_then(|mate| ctx.world().mate_record(mate))
            .map_or_else(String::new, |(_, record)| name(record))
    });
    ctx.send_with(player, |world, out| {
        let mut entries: Vec<PartyEntry<'_>> = Vec::with_capacity(5);
        for (mate, name) in team.iter().zip(&names) {
            let Some((m, record)) = mate.and_then(|mate| world.mate_record(mate)) else {
                continue;
            };
            entries.push(PartyEntry::Mate(PartyMate::new(
                m.client_id().get(),
                record.at().kind.code(),
                record.level,
                name,
                record.vnum.get(),
            )));
        }
        let social = world.social();
        if let Some((id, group)) = social
            .groups
            .of(player)
            .and_then(|id| Some((id, social.groups.get(id)?)))
        {
            for (place, &member) in group.members.iter().enumerate() {
                let Some(p) = world.player(member) else {
                    continue;
                };
                entries.push(PartyEntry::Member(PartyMember {
                    entity_kind: 1,
                    character: p.character().get(),
                    slot: u8::try_from(place).unwrap_or(0).saturating_add(GROUP_SLOT_OFFSET),
                    level: p.levels.level,
                    name: &p.name,
                    group: i64::from(id.get()),
                    gender: p.appearance.gender.code(),
                    class: p.appearance.class.code(),
                    morph: morph(p),
                    hero_level: p.levels.hero,
                    unknown_10: 0,
                }));
            }
        }
        out.packet(&PartyList {
            count: u8::try_from(entries.len()).unwrap_or(0),
            entries: (!entries.is_empty()).then(|| PartyEntries(Cow::Borrowed(&entries))),
        });
    });
}

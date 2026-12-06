//! How a companion is shown (`docs/spec/companions/entities.md` §4): its `in 2`, its gauges in the party list, the
//! party list, and its window.
//!
//! **IDs.** A mate on a map is known by its client ID (the instance's counter, D117): `in 2`, `ctl`, `pst`, `pinit`
//! and its window carry it. A companion in the kennel has no entity; its window carries a number of ours,
//! [`kennel_id`], that `n_run 4` reads back (the reference server numbers every mate from one counter for its life;
//! open question 1).

use crate::{Reads, sheet};
use content::{Lang, View};
use game_api::{
    Audience, Companion, CompanionKind, CompanionRef, Ctx, MapInstanceId, Mate, MateKey, PacketError, Player,
    PlayerKey, World,
};
use ids::{EquipSlot, PartnerPart, TextKey, TextTable};
use packets::companions::{
    ClearMates, MateGauges, MateSlots, MateWindowRequest, Nullable, PartnerCardMark, PartnerGear, PartnerSkillMark,
    PartnerSkillMarks, PartnerWindow, PartyList, PartyMate, PartyMates, PetWindow, PstBuff, PstBuffs, Zeros, mate_in,
};
use packets::monsters::NpcTag;

/// The first of the numbers a kennel companion's window carries: far above any client ID an instance gives in its
/// life, so `n_run 4` tells a kennel companion from a team member on the map, and below `i32::MAX` with every slot
/// added (the client reads entity IDs as signed 32-bit numbers).
pub const KENNEL_IDS: u32 = 0x7000_0000;

/// The number a companion in the kennel is known by in its window: [`KENNEL_IDS`] + kind × 256 + slot.
#[must_use]
pub fn kennel_id(at: CompanionRef) -> u32 {
    KENNEL_IDS + u32::from(at.kind.code()) * 256 + u32::from(at.slot)
}

/// The number a companion is known by in its window: its mate's client ID on the map, else its [`kennel_id`].
#[must_use]
pub fn window_id(world: &World, record: &Companion) -> u32 {
    record
        .mate()
        .and_then(|mate| world.mate(mate))
        .map_or_else(|| kennel_id(record.at()), |mate| mate.client_id().get())
}

/// The companion of `player` known by `id` (a mate's client ID on the player's map, or a kennel number).
#[must_use]
pub fn by_window_id(world: &World, player: PlayerKey, id: u32) -> Option<CompanionRef> {
    let companions = world.player(player)?.companions()?;
    companions
        .all()
        .iter()
        .find(|record| window_id(world, record) == id)
        .map(Companion::at)
}

/// A team member of `player` standing on its map, known by its client ID `id`.
#[must_use]
pub fn own_mate(world: &World, player: PlayerKey, id: u32) -> Option<MateKey> {
    let instance = world.player(player)?.instance()?;
    let entity = world.entity_by_client_id(instance, game_api::EntityKind::Mate, game_api::ClientId::new(id))?;
    let game_api::Entity::Mate(key) = entity else {
        return None;
    };
    (world.mate(key)?.owner() == player).then_some(key)
}

/// A companion's name in its windows: the name its owner gave it, else its monster's (English: the server's
/// translations are not built), `^` for every space; `@` (the client's own name of the monster) when the monster has
/// none here.
#[must_use]
pub fn name(view: View<'_, Reads>, record: &Companion) -> String {
    let text = record.name.as_deref().or_else(|| {
        let def = view.monster(record.vnum)?;
        view.text(Lang::Uk, TextKey::new(TextTable::Monster, def.name))
    });
    text.map_or_else(|| "@".to_owned(), |text| text.replace(' ', "^"))
}

/// HP or MP in percent of `maximum`, rounded down: `0` at none, at least `1` while any is left, at most `100`; `100`
/// with no maximum known.
///
/// Source: reference server, the percentages of a mate's `in` and `pst` (as a player's: presence's `percent`).
#[must_use]
pub fn percent(current: u32, maximum: u32) -> u8 {
    if current == 0 {
        return 0;
    }
    if maximum == 0 {
        return 100;
    }
    u8::try_from((u64::from(current) * 100 / u64::from(maximum)).clamp(1, 100)).unwrap_or(100)
}

/// The form a mate is drawn as: its skin, else `-1` (its own; a partner's card's morph: task 6.5).
///
/// Source: reference server, a mate's `in` (the card's morph while transformed, the skin, else −1).
#[must_use]
pub fn morph(record: &Companion) -> i32 {
    if record.skin == 0 { -1 } else { i32::from(record.skin) }
}

/// Sends `audience` the `in 2` of `mate`.
pub fn send_in(ctx: &mut Ctx<'_>, audience: Audience, mate: MateKey) {
    let Some((owner, at)) = owner_of(ctx.world(), mate) else {
        return;
    };
    let shown = sheet::numbers(ctx, owner, at);
    if let Some(card) = card_form(ctx, owner, at) {
        ctx.broadcast_with(audience, |world, out| {
            if let Some(packet) = card_in_packet(world, mate, shown, &card) {
                out.packet(&packet);
            }
        });
        return;
    }
    let morph = crate::cards::look_of(ctx, owner, at);
    ctx.broadcast_with(audience, |world, out| {
        if let Some(mut packet) = in_packet(world, mate, shown) {
            packet.morph = morph;
            out.packet(&packet);
        }
    });
}

/// What a transformed partner's `in 2` shows of its card: its look, its name, its learned skills and their rank S
/// markers.
struct CardForm {
    morph: i32,
    name: String,
    skills: [u32; 3],
    rank_s: [u32; 3],
}

fn card_form(ctx: &Ctx<'_>, owner: PlayerKey, at: CompanionRef) -> Option<CardForm> {
    let p = ctx.player(owner)?;
    if !p.companions()?.get(at)?.live.transformed {
        return None;
    }
    let card = p.items().get(crate::cards::card_place(at.slot))?;
    let view = ctx.view::<Reads>();
    let name = view
        .item_attributes(card.vnum)
        .and_then(|attributes| view.text(Lang::Uk, TextKey::new(TextTable::Item, attributes.name)))
        .map_or_else(|| "@".to_owned(), |text| text.replace(' ', "^"));
    let mut skills = [0; 3];
    let mut rank_s = [0; 3];
    for (index, skill) in card.partner().skills.iter().enumerate() {
        if let (Some(skill), Some(entry), Some(marker), Some(&mark)) = (
            skill,
            skills.get_mut(index),
            rank_s.get_mut(index),
            packets::companions::RANK_S_MARKERS.get(index),
        ) {
            *entry = u32::from(skill.skill.get());
            if skill.rank == content::MAX_RANK {
                *marker = mark;
            }
        }
    }
    Some(CardForm {
        morph: crate::cards::look_of(ctx, owner, at),
        name,
        skills,
        rank_s,
    })
}

/// A transformed partner's `in 2` (its card's form).
///
/// Source: reference server, the partner-with-card `in` packet.
fn card_in_packet<'a>(
    world: &World,
    key: MateKey,
    shown: sheet::Shown,
    card: &'a CardForm,
) -> Option<packets::companions::PartnerCardIn<'a>> {
    let (mate, record) = world.mate_record(key)?;
    let owner = world.player(mate.owner())?;
    let cell = mate.cell();
    Some(packets::companions::PartnerCardIn {
        kind: NpcTag,
        vnum: record.vnum.get(),
        id: mate.client_id().get(),
        x: cell.x,
        y: cell.y,
        direction: mate.direction,
        hp_percent: percent(record.hp, shown.hp_max),
        mp_percent: percent(record.mp, shown.mp_max),
        unknown_8: 0,
        faction: 0,
        owner_kind: packets::companions::OWNER_KIND,
        owner: owner.character().get(),
        unknown_12: 1,
        sitting: mate.sitting,
        morph: card.morph,
        name: &card.name,
        unknown_16: 1,
        unknown_17: 0,
        unknown_18: 1,
        skills: packets::companions::Three(card.skills),
        rank_s: packets::companions::Three(card.rank_s),
        unknown_23: 0,
        unknown_24: 0,
    })
}

/// A mate's `in 2`, borrowing its name from its record.
fn in_packet(world: &World, key: MateKey, shown: sheet::Shown) -> Option<packets::monsters::NpcIn<'_>> {
    let (mate, record) = world.mate_record(key)?;
    let owner = world.player(mate.owner())?;
    let cell = mate.cell();
    Some(mate_in(
        record.vnum.get(),
        mate.client_id().get(),
        (cell.x, cell.y),
        mate.direction,
        (percent(record.hp, shown.hp_max), percent(record.mp, shown.mp_max)),
        owner.character().get(),
        mate.sitting,
        morph(record),
        record.name.as_deref().filter(|name| !name.contains(' ')).unwrap_or("@"),
        record.at().kind.code(),
    ))
}

/// Sends `player` the `in 2` of every mate on `instance` it may see, in table order: not those of an invisible game
/// master but its own.
///
/// Source: reference server, map join (an invisible game master's mates are not sent to the others, as itself).
pub fn send_all_in(ctx: &mut Ctx<'_>, player: PlayerKey, instance: MapInstanceId) {
    let mut after = None;
    while let Some((key, mate)) = ctx.world().next_mate(instance, after) {
        after = Some(key);
        let owner = mate.owner();
        if owner != player && ctx.player(owner).is_some_and(|p| p.flags.invisible) {
            continue;
        }
        send_in(ctx, Audience::Player(player), key);
    }
}

/// The most running buffs a mate's `pst` lists (the first, in the order they landed).
pub const PST_BUFFS: usize = 32;

/// A mate's running buffs as `pst` lists them (`<card>.<caster level>`), copied into `out`; how many.
///
/// Source: reference server, the mate `pst` generator (every buff of the mate, its card and caster level).
pub fn pst_buffs(world: &World, mate: MateKey, out: &mut [PstBuff; PST_BUFFS]) -> usize {
    let buffs = world
        .effects(game_api::Entity::Mate(mate))
        .map_or(&[][..], game_api::Effects::buffs);
    let mut count = 0;
    for (slot, buff) in out.iter_mut().zip(buffs) {
        *slot = PstBuff {
            card: buff.card.get(),
            level: buff.level,
        };
        count += 1;
    }
    count
}

/// `pst 2` of a team member on the map, to its owner: its gauges and its running buffs.
pub fn send_gauges(ctx: &mut Ctx<'_>, player: PlayerKey, mate: MateKey) {
    let Some(at) = ctx.world().mate_record(mate).map(|(_, r)| r.at()) else {
        return;
    };
    let shown = sheet::numbers(ctx, player, at);
    ctx.send_with(player, |world, out| {
        let Some((m, record)) = world.mate_record(mate) else {
            return;
        };
        let mut buffs = [PstBuff { card: 0, level: 0 }; PST_BUFFS];
        let count = pst_buffs(world, mate, &mut buffs);
        out.packet(&MateGauges {
            kind: NpcTag,
            id: m.client_id().get(),
            mate_kind: at.kind.code(),
            hp_percent: percent(record.hp, shown.hp_max),
            mp_percent: percent(record.mp, shown.mp_max),
            hp: record.hp,
            mp: record.mp,
            unknown_7: 0,
            unknown_8: 0,
            unknown_9: 0,
            buffs: PstBuffs(buffs.get(..count).unwrap_or_default()),
        });
    });
}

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

/// `pinit` of `player`'s team members on the map (partner first), then `pst` of each.
///
/// Source: reference server, the party list (`pinit`: the team members by type; groups: Phase 8) and the mates'
/// `pst` after it.
pub fn send_party(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let team = team_on_map(ctx.world(), player);
    let view = ctx.view::<Reads>();
    let names: [String; 2] = team.map(|mate| {
        mate.and_then(|mate| ctx.world().mate_record(mate))
            .map_or_else(String::new, |(_, record)| name(view, record))
    });
    ctx.send_with(player, |world, out| {
        let mut entries = [PartyMate::new(0, 0, 0, "", 0); 2];
        let mut count = 0;
        for (mate, name) in team.iter().zip(&names) {
            let Some((m, record)) = mate.and_then(|mate| world.mate_record(mate)) else {
                continue;
            };
            if let Some(entry) = entries.get_mut(count) {
                *entry = PartyMate::new(
                    m.client_id().get(),
                    record.at().kind.code(),
                    record.level,
                    name,
                    record.vnum.get(),
                );
                count += 1;
            }
        }
        out.packet(&PartyList {
            count: u8::try_from(count).unwrap_or(0),
            entries: (count > 0).then(|| PartyMates(entries.get(..count).unwrap_or_default())),
        });
    });
    for mate in team.into_iter().flatten() {
        send_gauges(ctx, player, mate);
    }
}

/// The world entry's companion slot: `sc_p_stc`, then each pet's `sc_p` and each partner's `sc_n`.
///
/// Source: reference server, character load (the slot counts, the pet list, the partner list; it sends both lists
/// again later in the load, which nothing needs here: entry.md §3).
pub fn send_windows_on_entry(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(limits) = ctx.player(player).map(|p| p.progress().mate_limits) else {
        return;
    };
    ctx.send(player, &MateSlots::of(limits.pets, limits.partners));
    send_lists(ctx, player, None);
}

/// `npinfo <page>`: `p_clear`, the pets of the page (all without one), the partners.
///
/// Source: reference server, the `npinfo` handler.
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not an `npinfo`.
pub fn window_request(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let request: MateWindowRequest = game_api::decode(line)?;
    send_windows(ctx, player, request.page);
    Ok(())
}

/// `p_clear`, then every pet's `sc_p` (those of `page` when given) and every partner's `sc_n`.
///
/// Source: reference server, the mate window refresh (`p_clear`, `sc_p`, `sc_n`).
pub fn send_windows(ctx: &mut Ctx<'_>, player: PlayerKey, page: Option<u8>) {
    ctx.send(player, &ClearMates);
    send_lists(ctx, player, page);
}

fn send_lists(ctx: &mut Ctx<'_>, player: PlayerKey, page: Option<u8>) {
    let Some(all) = ctx
        .player(player)
        .and_then(Player::companions)
        .map(|c| c.all().iter().map(Companion::at).collect::<Vec<_>>())
    else {
        return;
    };
    for kind in [CompanionKind::Pet, CompanionKind::Partner] {
        for &at in all.iter().filter(|at| at.kind == kind) {
            if kind == CompanionKind::Pet && page.is_some_and(|page| at.slot / 10 != page) {
                continue;
            }
            send_window(ctx, player, at);
        }
    }
}

/// One companion's window: `sc_p` for a pet, `sc_n` for a partner.
pub fn send_window(ctx: &mut Ctx<'_>, player: PlayerKey, at: CompanionRef) {
    let view = ctx.view::<Reads>();
    let Some(label) = ctx
        .player(player)
        .and_then(Player::companions)
        .and_then(|c| c.get(at))
        .map(|record| name(view, record))
    else {
        return;
    };
    let shown = sheet::numbers(ctx, player, at);
    let form = crate::cards::look_of(ctx, player, at);
    ctx.send_with(player, |world, out| {
        let Some(record) = world
            .player(player)
            .and_then(Player::companions)
            .and_then(|c| c.get(at))
        else {
            return;
        };
        let id = window_id(world, record);
        let level_xp = view
            .companions()
            .level_xp(record.level, record.is_partner())
            .unwrap_or(0);
        let n = shown.numbers;
        match at.kind {
            CompanionKind::Pet => out.packet(&PetWindow {
                slot: at.slot,
                vnum: record.vnum.get(),
                id,
                level: record.level,
                loyalty: record.loyalty,
                xp: record.xp,
                attack_kind: shown.attack_kind,
                attack_upgrade: n.attack_upgrade,
                damage_min: n.damage_min,
                damage_max: n.damage_max,
                hit_rate: n.hit_rate,
                crit_chance: n.crit_chance,
                crit_damage: n.crit_damage,
                defence_upgrade: n.defence_upgrade,
                melee_defence: n.melee_defence,
                melee_dodge: n.melee_dodge,
                ranged_defence: n.ranged_defence,
                ranged_dodge: n.ranged_dodge,
                magic_defence: n.magic_defence,
                element: n.element,
                fire: n.fire,
                water: n.water,
                light: n.light,
                dark: n.dark,
                hp: record.hp,
                hp_max: shown.hp_max,
                mp: record.mp,
                mp_max: shown.mp_max,
                in_team: record.in_team,
                level_xp,
                can_pick_up: false,
                name: &label,
                summonable: !record.in_team,
                unknown: Zeros,
            }),
            CompanionKind::Partner => {
                let items = world.player(player).map(Player::items);
                let gear = |part: PartnerPart, with_values: bool| {
                    let item = items?.get(game_api::items::ItemPlace::Partner { mate: at.slot, part })?;
                    Some(PartnerGear {
                        vnum: item.vnum.get(),
                        rarity: if with_values { item.rarity.get() } else { 0 },
                        upgrade: if with_values { item.upgrade } else { 0 },
                    })
                };
                let card = items.and_then(|items| {
                    items.get(game_api::items::ItemPlace::Partner {
                        mate: at.slot,
                        part: PartnerPart::Specialist,
                    })
                });
                out.packet(&PartnerWindow {
                    slot: at.slot,
                    vnum: record.vnum.get(),
                    id,
                    level: record.level,
                    loyalty: record.loyalty,
                    xp: record.xp,
                    weapon: Nullable(gear(PartnerPart::Weapon, true)),
                    armor: Nullable(gear(PartnerPart::Armor, true)),
                    gloves: Nullable(gear(PartnerPart::Gloves, false)),
                    boots: Nullable(gear(PartnerPart::Boots, false)),
                    unknown_10: 0,
                    unknown_11: 0,
                    attack_kind: shown.attack_kind,
                    attack_upgrade: gear(PartnerPart::Weapon, true).map_or(0, |g| g.upgrade),
                    damage_min: n.damage_min,
                    damage_max: n.damage_max,
                    hit_rate: n.hit_rate,
                    crit_chance: n.crit_chance,
                    crit_damage: n.crit_damage,
                    defence_upgrade: gear(PartnerPart::Armor, true).map_or(0, |g| g.upgrade),
                    melee_defence: n.melee_defence,
                    melee_dodge: n.melee_dodge,
                    ranged_defence: n.ranged_defence,
                    ranged_dodge: n.ranged_dodge,
                    magic_defence: n.magic_defence,
                    element: n.element,
                    fire: n.fire,
                    water: n.water,
                    light: n.light,
                    dark: n.dark,
                    hp: record.hp,
                    hp_max: shown.hp_max,
                    mp: record.mp,
                    mp_max: shown.mp_max,
                    in_team: record.in_team,
                    level_xp,
                    name: &label,
                    morph: form,
                    summonable: !record.in_team,
                    card: Nullable(card.map(|card| PartnerCardMark {
                        vnum: card.vnum.get(),
                        agility: card.partner().agility,
                    })),
                    skills: PartnerSkillMarks(card.map(|card| {
                        card.partner().skills.map(|skill| {
                            skill.map_or_else(PartnerSkillMark::default, |skill| PartnerSkillMark {
                                skill: u32::from(skill.skill.get()),
                                rank: skill.rank,
                            })
                        })
                    })),
                    unknown_25: 0,
                    unknown_26: 0,
                    card_upgrade: card.map_or(0, |card| card.upgrade),
                });
            }
        }
    });
}

/// The equipment slot a partner part is named by in the client (for `eqinfo`, task 6.5).
#[must_use]
pub const fn part_slot(part: PartnerPart) -> EquipSlot {
    part.slot()
}

/// A mate's owner and its record's place, when the mate stands on a map.
#[must_use]
pub fn owner_of(world: &World, mate: MateKey) -> Option<(PlayerKey, CompanionRef)> {
    world.mate(mate).map(|m: &Mate| (m.owner(), m.companion()))
}

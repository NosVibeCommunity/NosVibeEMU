//! A companion's stat sheet (task 6.5, D119, `docs/spec/companions/stats.md`).
//!
//! A team member standing on a map has its own sheet on its [`game_api::Mate`] (`rules::stats::StatSheet::
//! rebuild_companion`: its monster's numbers at its level, a partner's equipment and card, its buffs). It is built
//! when the mate is placed, before anything shows it, and rebuilt when a source changes: its level, a partner's
//! equipment or card transformation, its buffs, a reload ([`crate::reconcile`]); never per hit. Combat reads it
//! (`World::mate_sheet`). A companion in the kennel has no sheet: its window is shown from one built for the
//! occasion ([`numbers`]).
//!
//! The windows and gauges show the sheet's values ([`Shown`]).

use crate::Reads;
use game_api::items::MateGear;
use game_api::{CompanionRef, Ctx, MateKey, Player, PlayerKey};
use packets::companions::MateNumbers;
use rules::stats::{CompanionHolder, StatSheet};

/// What a companion's windows, gauges and `cond` show of its sheet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// Most HP.
    pub hp_max: u32,
    /// Most MP.
    pub mp_max: u32,
    /// The attack kind's code.
    pub attack_kind: u8,
    /// Its speed.
    pub speed: u8,
    /// It may not move (a hold: its sheet's `cannot_move` state).
    pub cannot_move: bool,
    /// It may not attack (its sheet's `cannot_attack` state).
    pub cannot_attack: bool,
    /// The window's fighting numbers.
    pub numbers: MateNumbers,
}

impl Shown {
    /// The values of a sheet.
    #[must_use]
    pub fn of(sheet: &StatSheet) -> Self {
        let main = sheet.main();
        let defence = sheet.defence();
        let vitals = sheet.vitals();
        let [fire, water, light, dark] = defence.resistances;
        let states = sheet.states();
        Self {
            hp_max: u32::try_from(vitals.hp_max).unwrap_or(0),
            mp_max: u32::try_from(vitals.mp_max).unwrap_or(0),
            attack_kind: main.code,
            speed: vitals.speed,
            cannot_move: states.contains(effects::StateFlag::CannotMove),
            cannot_attack: states.contains(effects::StateFlag::CannotAttack),
            numbers: MateNumbers {
                attack_upgrade: main.upgrade,
                damage_min: main.min,
                damage_max: main.max,
                hit_rate: main.hit,
                crit_chance: main.crit_chance,
                crit_damage: main.crit_damage,
                defence_upgrade: defence.upgrade,
                melee_defence: defence.melee,
                melee_dodge: defence.melee_dodge,
                ranged_defence: defence.ranged,
                ranged_dodge: defence.ranged_dodge,
                magic_defence: defence.magic,
                element: sheet.fairy().map_or(0, |fairy| fairy.element as u8),
                fire,
                water,
                light,
                dark,
            },
        }
    }
}

/// Rebuilds a mate's sheet from the version the system reads, then cuts its HP and MP to the new maxima
/// ([`clamp_vitals`]): every source that lowers them (a reload, its gear, a card, its buffs, its level) goes through
/// here. Whether it was built (not for a mate that is gone, or whose monster the version lacks).
///
/// Source: reference server, a mate's statistics refreshed (HP and MP within the maxima).
pub fn rebuild(ctx: &mut Ctx<'_>, mate: MateKey) -> bool {
    if !ctx.rebuild_mate_sheet::<Reads>(mate) {
        return false;
    }
    if let Some((owner, at)) = crate::look::owner_of(ctx.world(), mate) {
        let shown = numbers(ctx, owner, at);
        clamp_vitals(ctx, owner, at, shown);
    }
    true
}

/// [`rebuild`], then what its owner sees of it again when what the sheet shows changed (a number, a maximum, its
/// speed, a state): its window, its gauges and its `cond 2`. Whether anything shown changed; `None` when the sheet
/// was not built.
///
/// Source: reference server, a mate's statistics refreshed (its window, its life packet, its condition).
pub fn refresh(ctx: &mut Ctx<'_>, mate: MateKey) -> Option<bool> {
    let (owner, at) = crate::look::owner_of(ctx.world(), mate)?;
    let before = numbers(ctx, owner, at);
    if !rebuild(ctx, mate) {
        return None;
    }
    let changed = numbers(ctx, owner, at) != before;
    if changed {
        crate::look::send_gauges(ctx, owner, mate);
        crate::look::send_window(ctx, owner, at);
        crate::team::send_condition(ctx, owner, mate);
    }
    Some(changed)
}

/// Rebuilds the sheet of `player`'s companion `at` when it stands on a map. Whether it does.
pub fn rebuild_companion(ctx: &mut Ctx<'_>, player: PlayerKey, at: CompanionRef) -> bool {
    let mate = ctx
        .player(player)
        .and_then(Player::companions)
        .and_then(|c| c.get(at))
        .and_then(game_api::Companion::mate);
    mate.is_some_and(|mate| rebuild(ctx, mate))
}

/// What `player`'s companion `at` shows: its mate's sheet when it stands on a map, else a sheet built now from its
/// record (a companion in the kennel: untransformed, without buffs); nothing for a companion whose monster the
/// version lacks.
#[must_use]
pub fn numbers(ctx: &Ctx<'_>, player: PlayerKey, at: CompanionRef) -> Shown {
    let world = ctx.world();
    let Some(p) = world.player(player) else {
        return Shown::default();
    };
    let Some(record) = p.companions().and_then(|c| c.get(at)) else {
        return Shown::default();
    };
    if let Some(sheet) = record
        .mate()
        .and_then(|mate| world.mate(mate))
        .and_then(|mate| mate.sheet.as_deref())
    {
        return Shown::of(sheet);
    }
    let view = ctx.view::<Reads>();
    let Some(def) = view.monster(record.vnum) else {
        return Shown::default();
    };
    let partner = record.is_partner();
    let holder = CompanionHolder {
        vnum: record.vnum,
        def,
        rules: view.companions(),
        partner,
        level: record.level,
        transformed: record.live.transformed,
        family: world
            .social()
            .cache(player)
            .map_or(0, game_api::social::SocialCache::family_percent),
    };
    let gear = MateGear {
        partner: partner.then(|| (p.items(), at.slot)),
        buffs: None,
    };
    let mut sheet = StatSheet::new();
    sheet.rebuild_companion(&holder, &gear, &game_api::MateContent(view));
    Shown::of(&sheet)
}

/// The most HP and MP a new companion of `vnum` at `level` has (a sheet without equipment): what it starts with.
/// `(1, 0)` for a monster the version lacks.
#[must_use]
pub fn starting_vitals(ctx: &Ctx<'_>, vnum: ids::MonsterVnum, partner: bool, level: u8) -> (u32, u32) {
    let view = ctx.view::<Reads>();
    let Some(def) = view.monster(vnum) else {
        return (1, 0);
    };
    let holder = CompanionHolder {
        vnum,
        def,
        rules: view.companions(),
        partner,
        level,
        transformed: false,
        family: 0,
    };
    let gear = MateGear {
        partner: None,
        buffs: None,
    };
    let mut sheet = StatSheet::new();
    sheet.rebuild_companion(&holder, &gear, &game_api::MateContent(view));
    let shown = Shown::of(&sheet);
    (shown.hp_max.max(1), shown.mp_max)
}

/// [`game_api::Event::PartnerGearChanged`]: the partner's sheet rebuilt when it stands on a map, then its window
/// (`sc_n`), and on the map its gauges and `cond` (its speed may have changed).
///
/// Source: reference server, the partner equip and take-off handlers (the mate windows, the mate's information and
/// its `cond` after the move).
pub fn on_gear_changed(ctx: &mut Ctx<'_>, event: &game_api::Event) {
    let game_api::Event::PartnerGearChanged { player, partner } = *event else {
        return;
    };
    let mate = ctx
        .player(player)
        .and_then(Player::companions)
        .and_then(|c| c.get(partner))
        .and_then(game_api::Companion::mate)
        .filter(|&mate| ctx.mate(mate).is_some());
    if let Some(mate) = mate {
        rebuild(ctx, mate);
    }
    crate::look::send_window(ctx, player, partner);
    if let Some(mate) = mate {
        crate::look::send_gauges(ctx, player, mate);
        crate::team::send_condition(ctx, player, mate);
    }
}

/// [`game_api::Event::BuffsChanged`] of a mate (a card landed, ended, its side effects started): its sheet rebuilt
/// with its buffs, its HP and MP cut to the new maxima, `pst` (its buffs and gauges); when what the sheet shows changed
/// (a number, its speed, a state), its window and `cond` too.
///
/// Source: reference server, a mate's buff add and remove (its statistics refreshed, HP and MP within the maxima, the
/// mate's life packet with its buffs, its window and condition).
pub fn on_buffs_changed(ctx: &mut Ctx<'_>, event: &game_api::Event) {
    let game_api::Event::BuffsChanged {
        entity: game_api::Entity::Mate(mate),
    } = *event
    else {
        return;
    };
    // Its gauges list its buffs: sent even when the sheet shows the same.
    if refresh(ctx, mate) == Some(false)
        && let Some((owner, _)) = crate::look::owner_of(ctx.world(), mate)
    {
        crate::look::send_gauges(ctx, owner, mate);
    }
}

/// [`game_api::Event::FamilyChanged`] (task 8.5): the family's attack and defence upgrade counts for the player's
/// companions too ("for family members and their NosMates"): each mate on a map is rebuilt and, when what its sheet
/// shows changed, its window and `cond` sent.
///
/// Source: the client's upgrade texts (items 9679–9684).
pub fn on_family_changed(ctx: &mut Ctx<'_>, event: &game_api::Event) {
    let game_api::Event::FamilyChanged { player } = *event else {
        return;
    };
    let mates: Vec<game_api::MateKey> = ctx
        .player(player)
        .and_then(Player::companions)
        .map(|c| c.all().iter().filter_map(game_api::Companion::mate).collect())
        .unwrap_or_default();
    for mate in mates {
        if ctx.mate(mate).is_some() {
            refresh(ctx, mate);
        }
    }
}

/// Cuts `player`'s companion `at`'s HP and MP to `shown`'s maxima (a fallen one stays at 0, a living one keeps 1 HP);
/// marks the record for the next save only when it cuts.
pub fn clamp_vitals(ctx: &mut Ctx<'_>, player: PlayerKey, at: CompanionRef, shown: Shown) {
    let over = ctx
        .player(player)
        .and_then(Player::companions)
        .and_then(|c| c.get(at))
        .is_some_and(|record| record.hp > shown.hp_max.max(1) || record.mp > shown.mp_max);
    if !over {
        return;
    }
    if let Some(record) = ctx.player_mut(player).and_then(|p| p.companions_mut().get_mut(at)) {
        record.hp = record.hp.min(shown.hp_max.max(1));
        record.mp = record.mp.min(shown.mp_max);
    }
}

/// [`game_api::Event::ItemChanged`] of a partner's card (its agility set by `sp.set`): the partner's window again.
pub fn on_card_changed(ctx: &mut Ctx<'_>, event: &game_api::Event) {
    let game_api::Event::ItemChanged { player, instance } = *event else {
        return;
    };
    let Some(place) = ctx.player(player).and_then(|p| p.items().find(instance)) else {
        return;
    };
    if let game_api::items::ItemPlace::Partner {
        mate,
        part: ids::PartnerPart::Specialist,
    } = place
    {
        crate::look::send_window(ctx, player, CompanionRef::partner(mate));
    }
}

//! The item information window: `eqinfo` answered with the `e_info` form of the item, or `slinfo` for a specialist
//! card (`docs/spec/items/packets.md` §3).
//!
//! Every number is the instance's on top of its definition's (rarity bonus, upgrade, lines); what the world does not
//! keep yet is written as the reference server writes it for an item without it (each such field is in the spec's
//! open questions). An inert item (its definition removed) answers nothing.

use crate::Reads;
use content::{FIRST_ARMOR_SHELL_OPTION, ItemAttributes, ItemStats, ShellGrade, SkillKind, View};
use game_api::items::{ItemInstance, ItemPlace, Lines, PartnerProgress, RarityBonus, SpecialistProgress};
use game_api::{Ctx, PacketError, PlayerKey};
use ids::{CharacterId, Class, EquipSlot, ItemKind, ItemVnum, Pocket, Rarity, SkillVnum};
use packets::items::{
    AmuletInfo, ArmorInfo, CellonEntry, CellonList, CostumeHatInfo, CostumeSuitInfo, FairyInfo, FashionInfo,
    ItemInfoRequest, JewelryInfo, Numbers, PartnerCardInfo, RuneEntry, RuneList, ShellEntry, ShellInfo, ShellLines,
    ShellList, SkillList, SpecialistCardInfo, WeaponInfo,
};
use std::borrow::Cow;

/// The most skills `slinfo` lists.
///
/// Source: reference server, `slinfo` generation (the card's skills 1 to 10, its basic attack left out).
pub const SLINFO_SKILLS: usize = 10;

/// The skills `slinfo` lists for a card of item `morph` at `level`: the player skills whose `upgrade_type` is the
/// morph and whose `specialist_level` the card reached, by number, the first (the basic attack) left out, at most
/// [`SLINFO_SKILLS`]; how many it wrote. Read over every skill: a window, never the game path.
///
/// Source: reference server, `slinfo` generation (`UpgradeType == item morph`, a player skill, the level reached;
/// entries 1 to 10); the level is the content's `specialist_level` (D111). The card's own skill set while transformed
/// is the combat system's (task 6.3), by the same rule.
fn card_skills(view: View<'_, Reads>, morph: u16, level: u8, out: &mut [SkillVnum; SLINFO_SKILLS]) -> usize {
    let skills = view.all_skills();
    if morph == 0 {
        return 0;
    }
    let mut written = 0;
    let listed = skills
        .filter(|skill| {
            skill.kind == SkillKind::Player && skill.upgrade_type == morph && skill.specialist_level <= level
        })
        .skip(1)
        .take(SLINFO_SKILLS);
    for (slot, skill) in out.iter_mut().zip(listed) {
        *slot = skill.id;
        written += 1;
    }
    written
}

/// The most shell lines an `e_info` writes (more than any shell has).
pub const MAX_SHELL_LINES: usize = 16;
/// The most rune lines an `e_info` writes.
pub const MAX_RUNE_LINES: usize = 16;
/// The most cellon lines an `e_info` writes.
pub const MAX_CELLON_LINES: usize = 8;

/// Where `eqinfo`'s `kind` says the item is, for the kinds of this phase; `None` for the others (an NPC's shop, the
/// trade window, a player's shop, the warehouses: their phases). A partner's item (`7`) is named by the partner's slot
/// plus one in `slot` and its part's equipment slot code in `partner_slot`.
///
/// Source: reference server, `eqinfo` handler (`0` a worn slot, `1` the equipment pocket, `7` a partner's worn item,
/// `10` the specialist pocket, `11` the costume pocket).
#[must_use]
pub fn place_of(kind: u8, slot: u16, partner_slot: Option<u8>) -> Option<ItemPlace> {
    let pocket = |pocket| u8::try_from(slot).ok().map(|slot| ItemPlace::Pocket(pocket, slot));
    match kind {
        0 => u8::try_from(slot)
            .ok()
            .and_then(EquipSlot::from_code)
            .map(ItemPlace::Worn),
        1 => pocket(Pocket::Equipment),
        10 => pocket(Pocket::Specialist),
        11 => pocket(Pocket::Costume),
        7 => {
            let mate = u8::try_from(slot.checked_sub(1)?).ok()?;
            let equip = EquipSlot::from_code(partner_slot?)?;
            let part = ids::PartnerPart::of_slot(equip).filter(|part| part.slot() == equip)?;
            Some(ItemPlace::Partner { mate, part })
        }
        _ => None,
    }
}

/// `eqinfo`'s kind of the trade window: the slot is an index into the partner's listed items.
///
/// Source: reference server, `eqinfo` handler (`5`: the exchange partner's item).
pub const TRADE_WINDOW: u8 = 5;

/// The item `player`'s trade partner listed at `index` (0-based, in the order listed), as its owner and place: only
/// while both trade with each other, the partner's list is registered, the index is below its count (the reference
/// reads one past the end, research A4.6), and the place still holds the item listed. Read from the world's trade
/// state, so the inventory needs nothing of the trade system (D166).
#[must_use]
pub fn traded_place(ctx: &Ctx<'_>, player: PlayerKey, index: u16) -> Option<(PlayerKey, ItemPlace)> {
    let me = ctx.player(player)?;
    let partner = ctx.world().player_by_character(me.trade()?.partner?)?;
    let side = ctx.player(partner)?.trade()?;
    if side.partner != Some(me.character()) || !side.registered {
        return None;
    }
    let listed = side.items.get(usize::from(index))?;
    let place = ItemPlace::Pocket(listed.pocket, listed.slot);
    let item = ctx.player(partner)?.items().get(place)?;
    (item.id == listed.item).then_some((partner, place))
}

/// On [`game_api::Event::ItemChanged`] of the worn specialist card (its progress set by `sp.set`, its points spent,
/// its upgrade): its `slinfo` again, as the reference server sends it after a change of the card.
pub fn on_card_changed(ctx: &mut Ctx<'_>, event: &game_api::Event) {
    let game_api::Event::ItemChanged { player, instance } = *event else {
        return;
    };
    let place = ItemPlace::Worn(EquipSlot::Specialist);
    let worn = ctx
        .player(player)
        .and_then(|p| p.items().get(place))
        .is_some_and(|card| card.id == instance);
    if worn {
        send_info(ctx, player, place);
    }
}

/// `eqinfo <kind> <slot>`: the player's own item at that place, answered with its form ([`send_info`]); `eqinfo 5
/// <index>` the item its trade partner listed at that index ([`traded_place`]).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not an `eqinfo`; [`PacketError::NotNow`] for a kind of a later phase,
/// an empty place, an inert item, an item without a form, an index the partner did not list.
pub fn item_info(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: ItemInfoRequest = game_api::decode(line)?;
    if packet.kind == TRADE_WINDOW {
        let (owner, place) = traded_place(ctx, player, packet.slot).ok_or(PacketError::NotNow)?;
        return if send_info_of(ctx, player, owner, place) {
            Ok(())
        } else {
            Err(PacketError::NotNow)
        };
    }
    let place = place_of(packet.kind, packet.slot, packet.partner_slot).ok_or(PacketError::NotNow)?;
    if send_info(ctx, player, place) {
        Ok(())
    } else {
        Err(PacketError::NotNow)
    }
}

/// The values of an item a window shows, copied out of the inventory so the window is written while the context is
/// borrowed for sending (its lines are written into buffers beforehand).
#[derive(Clone, Copy, Debug)]
struct Values {
    id: ids::ItemInstanceId,
    vnum: ItemVnum,
    rarity: Rarity,
    upgrade: u8,
    bonus: RarityBonus,
    bound: Option<CharacterId>,
    rune_level: u8,
    runes_ruined: bool,
    fixed: bool,
    charges: Option<u16>,
    resistances: [i16; 4],
    fairy_rate: u16,
    specialist: SpecialistProgress,
    partner: PartnerProgress,
}

impl Values {
    fn of(item: &ItemInstance) -> Self {
        Self {
            id: item.id,
            vnum: item.vnum,
            rarity: item.rarity,
            upgrade: item.upgrade,
            bonus: item.bonus,
            bound: item.bound,
            rune_level: crate::listing::rune_level(item),
            runes_ruined: item
                .lines
                .as_deref()
                .and_then(|lines| lines.runes.as_ref())
                .is_some_and(|runes| runes.ruined),
            fixed: item.lines.as_deref().is_some_and(|lines| lines.fixed),
            charges: item.lines.as_deref().and_then(|lines| lines.charges),
            resistances: item.lines.as_deref().map_or([0; 4], |lines| lines.resistances),
            fairy_rate: item.lines.as_deref().and_then(|lines| lines.fairy_rate).unwrap_or(0),
            specialist: item.specialist(),
            partner: item.partner(),
        }
    }
}

/// Sends the information window of the item at `place` of `player`'s inventory; whether there was one to send.
/// Nothing is allocated: the lines go into arrays on the stack.
pub fn send_info(ctx: &mut Ctx<'_>, player: PlayerKey, place: ItemPlace) -> bool {
    send_info_of(ctx, player, player, place)
}

/// Sends `player` the information window of the item at `place` of `owner`'s inventory (its own, or what a trade
/// partner listed: `eqinfo 5`); whether there was one to send.
pub fn send_info_of(ctx: &mut Ctx<'_>, player: PlayerKey, owner: PlayerKey, place: ItemPlace) -> bool {
    write_info(ctx, Source::Place(owner, place), &mut Out::Player(player))
}

/// Writes `item`'s information packet as text (`game_api::Registrar::item_info`: NosBazaar's listings embed it,
/// D167); whether it has one.
pub fn info_text(ctx: &mut Ctx<'_>, item: &ItemInstance, text: &mut String) -> bool {
    write_info(ctx, Source::Item(item), &mut Out::Text(text))
}

/// Where the item a window shows is.
enum Source<'i> {
    /// In a player's inventory (the owner's, at the place).
    Place(PlayerKey, ItemPlace),
    /// Elsewhere (a listing's).
    Item(&'i ItemInstance),
}

/// Where its packet goes.
enum Out<'o> {
    /// To a player.
    Player(PlayerKey),
    /// Into a text.
    Text(&'o mut String),
}

/// Sends a packet to [`Out`].
macro_rules! put {
    ($ctx:expr, $out:expr, $packet:expr $(,)?) => {
        match $out {
            Out::Player(player) => $ctx.send(*player, $packet),
            Out::Text(text) => game_api::encode_into($packet, &mut **text),
        }
    };
}

/// The information packet of the item `source` names, to `out`; whether there was one.
fn write_info(ctx: &mut Ctx<'_>, source: Source<'_>, out: &mut Out<'_>) -> bool {
    let view = ctx.view::<Reads>();
    let mut shells = [EMPTY_SHELL; MAX_SHELL_LINES];
    let mut runes = [EMPTY_RUNE; MAX_RUNE_LINES];
    let mut cellons = [EMPTY_CELLON; MAX_CELLON_LINES];
    let item = match source {
        Source::Place(owner, place) => match ctx.player(owner).and_then(|p| p.items().get(place)) {
            Some(item) => item,
            None => return false,
        },
        Source::Item(item) => item,
    };
    // A converted partner item shows its original's numbers, kind and price, its own number (its look), and the
    // original's number so the client lists that item's effects (council P7B U10).
    let numbers = item.stats_vnum();
    let original = (numbers != item.vnum).then_some(numbers);
    let (Some(stats), Some(attributes)) = (view.item(numbers), view.item_attributes(numbers)) else {
        return false;
    };
    let lines = item.lines.as_deref();
    let shell_count = shell_lines(lines, &mut shells);
    let shell_display = if stats.heroic { shell_upgrade_display(lines) } else { 0 };
    let rune_count = rune_lines(view, lines, &mut runes);
    let cellon_count = cellon_lines(lines, stats, &mut cellons);
    let item = Values::of(item);
    let price = attributes.price;
    if stats.kind == ItemKind::Shell {
        // A shell on its own (worn by nothing): its lines, as on the item it would be applied to (review R1-8).
        let packet = ShellInfo {
            kind: 9,
            item: item.vnum,
            upgrade: item.upgrade,
            rarity: item.rarity.get(),
            price,
            shell_count: count(shell_count),
            shells: (shell_count > 0).then(|| ShellLines(Cow::Borrowed(shells.get(..shell_count).unwrap_or_default()))),
        };
        put!(ctx, out, &packet);
        return true;
    }
    let Some(slot) = stats.slot else {
        return false;
    };
    let bound = item.bound.map_or(0, CharacterId::get);
    match stats.kind {
        ItemKind::Weapon => {
            let [least, most] = stats.damage.unwrap_or_default();
            let packet = WeaponInfo {
                kind: weapon_form(slot, &stats.classes),
                item: item.vnum,
                rarity: item.rarity.get(),
                upgrade: item.upgrade,
                fixed: item.fixed,
                level: stats.level,
                damage_min: i32::from(least) + item.bonus.min_damage,
                damage_max: i32::from(most) + item.bonus.max_damage,
                hit_rate: i32::from(stats.hit_rate) + item.bonus.hit_rate,
                crit_chance: i32::from(stats.crit.chance),
                crit_damage: i32::from(stats.crit.damage),
                ammo: 0,
                max_ammo: 0,
                price,
                original: packets::companions::Nullable(original),
                shell_rarity: 0,
                bound,
                shell_count: count(shell_count),
                shells: ShellList {
                    value: shell_display,
                    lines: Cow::Borrowed(shells.get(..shell_count).unwrap_or_default()),
                },
                rune_level: item.rune_level,
                runes_ruined: item.runes_ruined,
                rune_count: count(rune_count),
                runes: RuneList {
                    lines: Cow::Borrowed(runes.get(..rune_count).unwrap_or_default()),
                    closing: 0,
                },
            };
            put!(ctx, out, &packet);
        }
        ItemKind::Armor => {
            let defence = defences(stats, &item);
            let packet = ArmorInfo {
                kind: 2,
                item: item.vnum,
                rarity: item.rarity.get(),
                upgrade: item.upgrade,
                fixed: item.fixed,
                level: stats.level,
                melee_defence: defence[0],
                ranged_defence: defence[1],
                magic_defence: defence[2],
                dodge: defence[3],
                price,
                original: packets::companions::Nullable(original),
                shell_rarity: 0,
                bound,
                shell_count: count(shell_count),
                shells: ShellList {
                    value: shell_display,
                    lines: Cow::Borrowed(shells.get(..shell_count).unwrap_or_default()),
                },
                rune_level: item.rune_level,
                runes_ruined: item.runes_ruined,
                rune_count: count(rune_count),
                runes: RuneList {
                    lines: Cow::Borrowed(runes.get(..rune_count).unwrap_or_default()),
                    closing: 0,
                },
            };
            put!(ctx, out, &packet);
        }
        ItemKind::Fashion => send_fashion(ctx, out, slot, stats, attributes, &item),
        ItemKind::Jewelry => {
            let written = cellons.get(..cellon_count).unwrap_or_default();
            send_jewel(ctx, out, slot, (stats, attributes), &item, written);
        }
        ItemKind::Specialist if stats.specialist.is_some_and(|card| card.partner) => {
            send_partner_card(ctx, out, stats, &item);
        }
        ItemKind::Specialist => {
            let card = stats.specialist.unwrap_or_default();
            let progress = item.specialist;
            let morph = u16::try_from(attributes.morph).unwrap_or(0);
            let mut skills = [SkillVnum::new(0); SLINFO_SKILLS];
            let skill_count = card_skills(view, morph, progress.level, &mut skills);
            // The window shows each kind's level by its cost table (the reference's), the free points, and what the
            // next level needs (D110, D112).
            let rules = view.specialists();
            let levels = content::PointKind::ALL
                .map(|kind| i32::try_from(rules.level_of(kind, progress.spent(kind_of(kind)))).unwrap_or(i32::MAX));
            let free = rules
                .free_points(progress.level, item.upgrade)
                .saturating_sub(progress.spent_total());
            let need = rules.level_xp(card.xp_table, progress.level).unwrap_or(0);
            // The wings item of a design, and of the look a wings item set (the content's look items: D139).
            let look_item = |design| rules.cards().wings_look(design).map_or(0, |item| item.get());
            let packet = SpecialistCardInfo {
                kind: 0,
                item: item.vnum,
                morph,
                level: progress.level,
                job_level: stats.job_level,
                reputation_level: stats.reputation_level,
                unknown_6: 0,
                speed: card.speed,
                unknown_8: Default::default(),
                points: card.points,
                fire: i32::from(stats.resistances.fire),
                water: i32::from(stats.resistances.water),
                light: i32::from(stats.resistances.light),
                shadow: i32::from(stats.resistances.dark),
                xp: i64::try_from(progress.xp).unwrap_or(i64::MAX),
                xp_needed: i64::try_from(need).unwrap_or(i64::MAX),
                skills: SkillList(Cow::Borrowed(skills.get(..skill_count).unwrap_or_default())),
                transport: item.id.get(),
                free_points: i32::try_from(free).unwrap_or(i32::MAX),
                spent: Numbers(levels),
                upgrade: item.upgrade,
                unknown_28: -1,
                unknown_29: 0,
                destroyed: progress.destroyed,
                shell_points: Default::default(),
                stone_upgrade: progress.perfection.count,
                stones: Numbers(progress.perfection.values.map(i32::from)),
                gem_element: i32::from(progress.gem_code()),
                wings: look_item(progress.wings),
                wings_look: look_item(progress.wings_look),
                wings_resettable: progress.wings_look != 0,
            };
            put!(ctx, out, &packet);
        }
        _ => return false,
    }
    true
}

/// `pslinfo` of a partner card: its definition's element, rate, level, speed and resistances, and its progress's
/// skills by slot with their ranks (`0.0` for an empty slot).
///
/// Source: reference server, the partner specialist information generator (what `eqinfo` of a partner card answers,
/// worn by a partner or in a pocket).
fn send_partner_card(ctx: &mut Ctx<'_>, out: &mut Out<'_>, stats: &ItemStats, item: &Values) {
    let card = stats.specialist.unwrap_or_default();
    let skills = item.partner.skills.map(|skill| {
        skill.map_or_else(packets::companions::PartnerSkillMark::default, |skill| {
            packets::companions::PartnerSkillMark {
                skill: u32::from(skill.skill.get()),
                rank: skill.rank,
            }
        })
    });
    put!(
        ctx,
        out,
        &PartnerCardInfo {
            item: item.vnum,
            element: card.element as u8,
            element_rate: i32::from(card.element_rate),
            level: stats.level,
            speed: card.speed,
            fire: i32::from(stats.resistances.fire),
            water: i32::from(stats.resistances.water),
            light: i32::from(stats.resistances.light),
            shadow: i32::from(stats.resistances.dark),
            skills: packets::companions::PartnerSkillMarks(Some(skills)),
            stone_upgrade: 0,
            stones: Numbers::default(),
        },
    );
}

/// The world's point kind of the content's (the same four, in the same order).
const fn kind_of(kind: content::PointKind) -> game_api::items::PointKind {
    match kind {
        content::PointKind::Attack => game_api::items::PointKind::Attack,
        content::PointKind::Defence => game_api::items::PointKind::Defence,
        content::PointKind::Element => game_api::items::PointKind::Element,
        content::PointKind::HpMp => game_api::items::PointKind::HpMp,
    }
}

/// Counts as the client's one-byte count.
fn count(n: usize) -> u8 {
    u8::try_from(n).unwrap_or(u8::MAX)
}

/// The weapon's `e_info` form by the classes it is for: `1` for a weapon of archers alone in the main slot or of
/// adventurers or swordsmen alone in the secondary slot (ranged), `5` for one of mages alone in the main slot (magic),
/// `0` otherwise.
///
/// Source: reference server, `e_info` generator (the item's class mask compared whole: 4, archer; 8, mage; 1 and 2,
/// adventurer and swordsman).
#[must_use]
pub fn weapon_form(slot: EquipSlot, classes: &[Class]) -> u8 {
    let only = |class| classes == [class];
    match slot {
        EquipSlot::MainWeapon if only(Class::Archer) => 1,
        EquipSlot::MainWeapon if only(Class::Mage) => 5,
        EquipSlot::SecondaryWeapon if only(Class::Adventurer) || only(Class::Swordsman) => 1,
        _ => 0,
    }
}

/// The rank a shell line of `grade` is shown with: C 1, B 2, A 3, S 4, PvP 9.
///
/// Source: reference server, shell effect categories (normal weapon and armour options C to S are 1 to 4, armour
/// ones written less 12; its PvP categories are 9 to 12 by letter, which the content's one PvP grade does not tell
/// apart: 9, open question in `docs/spec/items/packets.md`).
#[must_use]
pub const fn shell_rank(grade: ShellGrade) -> u8 {
    match grade {
        ShellGrade::C => 1,
        ShellGrade::B => 2,
        ShellGrade::A => 3,
        ShellGrade::S => 4,
        ShellGrade::Pvp => 9,
    }
}

/// The shell part's leading value of `e_info`: the shell upgrade's most total weight × 10 plus its total weight, which
/// the client shows as `(n % 10 / n / 10)`; 0 without lines (D148, `docs/spec/upgrades/shells.md` §4). Sent for heroic
/// items only, the ones the shell upgrade takes (ours: the second reference server sends it for every item).
///
/// Source: the reference server's client notes on the field (read only up to 3 characters, shown when positive); the
/// second reference server's shell upgrade display (`max × 10 + current`).
#[must_use]
pub fn shell_upgrade_display(lines: Option<&Lines>) -> u8 {
    let Some(shell) = lines.and_then(|lines| lines.shell.as_ref()) else {
        return 0;
    };
    let mut weights = [(ShellGrade::C, 0); MAX_SHELL_LINES];
    let mut count = 0;
    for (line, slot) in shell.lines.iter().zip(weights.iter_mut()) {
        *slot = (line.grade, line.weight);
        count += 1;
    }
    rules::items::shells::display(weights.get(..count).unwrap_or_default())
}

/// Writes an item's shell lines into `out`; how many. Each line has its own rank (its grade's); an armour option is
/// written less 50, as the client numbers it.
///
/// Source: reference server, shell lines of `e_info` (`<category>.<type>.<value>`, each line its own category, armour
/// types less 50).
pub fn shell_lines(lines: Option<&Lines>, out: &mut [ShellEntry]) -> usize {
    let Some(shell) = lines.and_then(|lines| lines.shell.as_ref()) else {
        return 0;
    };
    let mut count = 0;
    for (line, slot) in shell.lines.iter().zip(out.iter_mut()) {
        let code = line.option.get();
        let option = if code >= FIRST_ARMOR_SHELL_OPTION {
            code - 50
        } else {
            code
        };
        *slot = ShellEntry {
            rank: shell_rank(line.grade),
            option,
            value: line.value,
        };
        count += 1;
    }
    count
}

/// Writes an item's carved rune lines into `out`; how many. Each line is its rune's BCard with the values of the
/// line's level (`tier`), as the client stores BCards (× 4); a line whose rune or level the content no longer has is
/// left out (inert, D67).
///
/// Source: reference server, rune lines of `e_info` (`<type>.<sub-type>.<value × 4>.<second × 4>.<level>`, the
/// sub-type from 0 where the content's BCard numbers it from 1; a power's value is its level and its second the card,
/// which the content writes the same way).
pub fn rune_lines(view: View<'_, Reads>, lines: Option<&Lines>, out: &mut [RuneEntry]) -> usize {
    let Some(runes) = lines.and_then(|lines| lines.runes.as_ref()) else {
        return 0;
    };
    let mut count = 0;
    for line in runes.lines.iter() {
        let Some(rune) = view.rune(line.rune) else {
            continue;
        };
        let Some(slot) = rune.at_tier(line.tier) else {
            continue;
        };
        let Some(entry) = out.get_mut(count) else {
            break;
        };
        *entry = RuneEntry {
            kind: rune.bcard.kind(),
            // The content numbers sub-types from 1, the client from 0 (`3.0` is type 3's first).
            sub: rune.bcard.sub().saturating_sub(1),
            first: slot.raw.first.saturating_mul(4),
            second: slot.raw.second.saturating_mul(4),
            level: line.tier,
        };
        count += 1;
    }
    count
}

/// Writes a jewel's cellon lines into `out`; how many. A line's cellon level is not kept by the instance: the jewel's
/// highest cellon level is written (open question in `docs/spec/items/packets.md`).
///
/// Source: reference server, cellon lines of `e_info` (`<type> <level> <value>`).
pub fn cellon_lines(lines: Option<&Lines>, stats: &ItemStats, out: &mut [CellonEntry]) -> usize {
    let Some(lines) = lines else {
        return 0;
    };
    let level = stats.cellons.map_or(0, |slots| slots.level);
    let mut count = 0;
    for (line, entry) in lines.cellons.iter().zip(out.iter_mut()) {
        *entry = CellonEntry {
            option: line.option.get(),
            level,
            value: line.value,
        };
        count += 1;
    }
    count
}

/// Melee, ranged and magic defence and dodge: the definition's and the rarity's.
fn defences(stats: &ItemStats, item: &Values) -> [i32; 4] {
    let d = stats.defence;
    let b = item.bonus;
    [
        i32::from(d.melee) + b.melee_defence,
        i32::from(d.ranged) + b.ranged_defence,
        i32::from(d.magic) + b.magic_defence,
        i32::from(d.dodge) + b.dodge,
    ]
}

/// Hours left of a costume: its definition's duration in hours (the time left of a bound one needs the wall clock,
/// which the world does not read: open question), `0` for one that does not expire.
///
/// Source: reference server, `e_info` of costumes (`-1` only for its "never" marker, which the content does not
/// have).
fn hours_left(attributes: &ItemAttributes) -> i64 {
    attributes.duration.map_or(0, |seconds| i64::from(seconds / 3600))
}

/// The forms of fashion items: costume hat, costume suit, or the others.
fn send_fashion(
    ctx: &mut Ctx<'_>,
    out: &mut Out<'_>,
    slot: EquipSlot,
    stats: &ItemStats,
    attributes: &ItemAttributes,
    item: &Values,
) {
    let [melee, ranged, magic, dodge] = defences(stats, item);
    // The definition's resistances and what a sum fused into the item (D146).
    let [fused_fire, fused_water, fused_light, fused_shadow] = item.resistances.map(i32::from);
    let r = stats.resistances;
    let not_bound = item.bound.is_none();
    match slot {
        EquipSlot::CostumeHat => put!(
            ctx,
            out,
            &CostumeHatInfo {
                kind: 3,
                item: item.vnum,
                level: stats.level,
                melee_defence: melee,
                ranged_defence: ranged,
                magic_defence: magic,
                dodge,
                fire: i32::from(r.fire) + fused_fire,
                water: i32::from(r.water) + fused_water,
                light: i32::from(r.light) + fused_light,
                shadow: i32::from(r.dark) + fused_shadow,
                price: attributes.price,
                unknown_12: -1,
                not_bound,
                hours_left: hours_left(attributes),
                skin: 0,
            },
        ),
        EquipSlot::CostumeSuit => put!(
            ctx,
            out,
            &CostumeSuitInfo {
                kind: 2,
                item: item.vnum,
                rarity: item.rarity.get(),
                upgrade: item.upgrade,
                fixed: item.fixed,
                level: stats.level,
                melee_defence: melee,
                ranged_defence: ranged,
                magic_defence: magic,
                dodge,
                price: attributes.price,
                unknown_11: -1,
                not_bound,
                hours_left: hours_left(attributes),
                skin: 0,
            },
        ),
        _ => put!(
            ctx,
            out,
            &FashionInfo {
                kind: 3,
                item: item.vnum,
                level: stats.level,
                melee_defence: melee,
                ranged_defence: ranged,
                magic_defence: magic,
                dodge,
                fire: i32::from(r.fire) + fused_fire,
                water: i32::from(r.water) + fused_water,
                light: i32::from(r.light) + fused_light,
                shadow: i32::from(r.dark) + fused_shadow,
                price: attributes.price,
                upgrade: item.upgrade,
                unknown_13: 0,
                unknown_14: -1,
            },
        ),
    }
}

/// The forms of jewellery: amulets and mini-pets (their time or uses), fairies, and the jewels with cellons.
fn send_jewel(
    ctx: &mut Ctx<'_>,
    out: &mut Out<'_>,
    slot: EquipSlot,
    (stats, attributes): (&ItemStats, &ItemAttributes),
    item: &Values,
    cellons: &[CellonEntry],
) {
    let price = attributes.price;
    let seconds = i64::from(attributes.duration.unwrap_or(0));
    match slot {
        EquipSlot::Amulet | EquipSlot::MiniPet => {
            // An amulet: its charges left (D145), else a new one's uses, else its time in tenths of a second; a
            // mini-pet its time as the definition has it.
            let duration = match (slot, item.charges.map(u32::from).or(attributes.uses)) {
                (EquipSlot::Amulet, Some(uses)) if uses > 0 => i64::from(uses),
                (EquipSlot::Amulet, _) => seconds * 10,
                _ => seconds,
            };
            put!(
                ctx,
                out,
                &AmuletInfo {
                    kind: 4,
                    item: item.vnum,
                    level: stats.level,
                    duration,
                    left_kind: 0,
                    unknown_5: 0,
                    price,
                },
            );
        }
        EquipSlot::Fairy => {
            let element = stats.element.unwrap_or_default();
            let rate = i32::from(element.rate) + i32::from(item.fairy_rate);
            let tradable_kind = matches!(element.max_rate, 70 | 80 | 90);
            let bound = item.bound.is_some();
            let at_most = rate - i32::from(item.upgrade) >= i32::from(element.max_rate);
            put!(
                ctx,
                out,
                &FairyInfo {
                    kind: 4,
                    item: item.vnum,
                    element: element.element as u8,
                    rate,
                    unknown_4: 0,
                    xp: 0,
                    price,
                    trade: match (tradable_kind, bound) {
                        (false, _) => 0,
                        (true, false) => 1,
                        (true, true) => 2,
                    },
                    state: if at_most {
                        1
                    } else if bound {
                        2
                    } else {
                        0
                    },
                    monsters_left: 0,
                    bound: item.bound.map_or(0, CharacterId::get),
                    runes_downgraded: false,
                    fixed: item.fixed,
                    unknown_13: 0,
                },
            );
        }
        _ => {
            let slots = stats.cellons.unwrap_or_default();
            put!(
                ctx,
                out,
                &JewelryInfo {
                    kind: 4,
                    item: item.vnum,
                    level: stats.level,
                    max_cellon_level: slots.level,
                    max_cellons: slots.slots,
                    cellon_count: count(cellons.len()),
                    price,
                    cellons: (!cellons.is_empty()).then_some(CellonList(Cow::Borrowed(cellons))),
                },
            );
        }
    }
}

const EMPTY_SHELL: ShellEntry = ShellEntry {
    rank: 0,
    option: 0,
    value: 0,
};

const EMPTY_RUNE: RuneEntry = RuneEntry {
    kind: 0,
    sub: 0,
    first: 0,
    second: 0,
    level: 0,
};

const EMPTY_CELLON: CellonEntry = CellonEntry {
    option: 0,
    level: 0,
    value: 0,
};

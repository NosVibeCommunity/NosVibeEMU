//! Between the database's types and the shard's: game crates never see `persistence` (plan, "Shards and messages").

use crate::clock::Clock;
use content::{CellPos, Element, ShellGrade};
use ids::{CardId, CellonOptionId, CharacterId, ItemVnum, RuneId, ShellOptionId, SkillVnum};
use persistence::{
    AuditData, Character, CharacterOptions, CharacterSnapshot, CharacterStats, ItemEventKind as StoredKind, ItemLines,
    ItemPlace as StoredPlace, ItemValues, MateKind, NewGoldEvent, NewItemEvent, Position, SavedLooks, StoredBonus,
    StoredBuff, StoredItem, StoredMate, StoredMedal, StoredOptionLine, StoredPartner, StoredPartnerSkill,
    StoredQuickSlot, StoredRuneLine, StoredRunes, StoredShell, StoredShellGrade, StoredShellLine, StoredSpecialist,
    StoredTattoo, Timestamp,
};
use shard::{CharacterRecord, SaveSnapshot};
use world::items::{
    CellonLine, ItemEvent, ItemEventKind, ItemInstance, ItemPlace, ItemsSnapshot, Lines, PartnerProgress, PartnerSkill,
    PendingEvent, Perfection, RarityBonus, RuneLine, RuneLines, ShellLine, ShellLines, SpecialistProgress,
    TATTOO_SLOTS, Tattoo, WallTime,
};
use world::{
    AutoRevive, BuffRecord, Companion, CompanionKind, CompanionRef, Earned, GoldEvent, MateLimits, Medal,
    PendingGoldEvent, PointPool, ProgressRecord, QuickEntry, Social, Standing,
};

/// A realm write as the store takes it (D156).
pub(crate) fn realm_write(write: &realm::RealmWrite) -> persistence::RealmWrite {
    match write {
        realm::RealmWrite::None => persistence::RealmWrite::None,
        realm::RealmWrite::Relations(changes) => persistence::RealmWrite::Relations(
            changes
                .iter()
                .map(|change| persistence::RelationRow {
                    character: change.character,
                    related: change.related,
                    relation: change.relation.map(realm::RelationType::code),
                })
                .collect(),
        ),
        realm::RealmWrite::Family(write) => persistence::RealmWrite::Family(crate::family_convert::family_write(write)),
        realm::RealmWrite::MailParcelCreate(row) => {
            // An item that does not read (a bug) makes a row the store refuses as unstorable (an empty sender), never
            // a parcel without its item.
            let (item, sender_name) = match world::items::item_of_text(&row.item) {
                Some(item) => (item, row.sender_name.to_string()),
                None => (
                    ItemInstance::new(ids::ItemInstanceId::new(1), ItemVnum::new(0), 1),
                    String::new(),
                ),
            };
            let stored = row_of_item(ItemPlace::Pocket(ids::Pocket::Main, 0), &item);
            persistence::RealmWrite::MailParcelCreate(Box::new(persistence::StoredParcel {
                id: row.id,
                receiver: row.receiver,
                sender_name,
                gift_type: row.gift_type,
                item: persistence::ParcelItem {
                    id: stored.id,
                    values: stored.values,
                },
                created_at: Timestamp::from_unix_micros(row.created_at),
            }))
        }
        realm::RealmWrite::MailParcelClaim {
            parcel,
            receiver,
            item,
            at,
        } => persistence::RealmWrite::MailParcelClaim {
            parcel: *parcel,
            receiver: *receiver,
            item: ids::ItemInstanceId::new(*item),
            at: Timestamp::from_unix_micros(*at),
        },
        realm::RealmWrite::MailParcelDelete {
            parcel,
            receiver,
            item,
            at,
        } => persistence::RealmWrite::MailParcelDelete {
            parcel: *parcel,
            receiver: *receiver,
            item: ids::ItemInstanceId::new(*item),
            at: Timestamp::from_unix_micros(*at),
        },
        realm::RealmWrite::BazaarList(listing) => persistence::RealmWrite::BazaarList(Box::new(listing_row(listing))),
        realm::RealmWrite::BazaarBuy {
            listing,
            version,
            amount,
            gold,
        } => persistence::RealmWrite::BazaarBuy {
            listing: *listing,
            version: *version,
            amount: *amount,
            gold: *gold,
        },
        realm::RealmWrite::BazaarClaim {
            listing,
            seller,
            version,
        } => persistence::RealmWrite::BazaarClaim {
            listing: *listing,
            seller: *seller,
            version: *version,
        },
        realm::RealmWrite::BazaarMod {
            listing,
            seller,
            version,
            price,
        } => persistence::RealmWrite::BazaarMod {
            listing: *listing,
            seller: *seller,
            version: *version,
            price: *price,
        },
    }
}

/// A stored parcel as the realm keeps it: its item whole, as text (`world::items::item_text`).
pub(crate) fn loaded_parcel(parcel: &persistence::StoredParcel) -> realm::LoadedParcel {
    let row = StoredItem {
        id: parcel.item.id,
        place: StoredPlace::Pocket(ids::Pocket::Main, 0),
        values: parcel.item.values.clone(),
    };
    let (_, item) = item_of_row(&row);
    realm::LoadedParcel {
        id: parcel.id,
        sender_name: parcel.sender_name.as_str().into(),
        gift_type: parcel.gift_type,
        created_at: parcel.created_at.unix_micros(),
        vnum: item.vnum.get(),
        amount: item.amount,
        item: world::items::item_text(&item).into_boxed_str(),
    }
}

/// A realm listing as its row: its item text read back into the world's item, then into the row's values. A text that
/// does not read (a fault) becomes a row the store refuses (no amount), so the save fails loudly and nothing is lost.
fn listing_row(listing: &realm::Listing) -> persistence::ListingRow {
    let values = match world::items::text::read_item(&world::items::text::ItemFields::new(&listing.item)) {
        Ok(item) => row_of_item(ItemPlace::Pocket(ids::Pocket::Main, 0), &item).values,
        Err(error) => {
            tracing::error!(%error, listing = listing.id, "a listing's item does not read: refused");
            ItemValues::new(ItemVnum::new(listing.vnum), 0)
        }
    };
    persistence::ListingRow {
        id: listing.id,
        seller: listing.seller,
        item_id: listing.item_id,
        item: values,
        amount: listing.amount,
        sold: listing.sold,
        price: listing.price,
        package: listing.package,
        medal: listing.medal,
        days: listing.days,
        listed_at: Timestamp::from_unix_micros(listing.listed_at),
        expires_at: Timestamp::from_unix_micros(listing.expires_at),
        gold_held: listing.gold_held,
        sale_fee_percent: listing.sale_fee_percent,
        version: listing.version,
    }
}

/// A stored listing as the realm keeps it (its load at start, D167): its item as the world's item text, its search
/// keys from `content` (the version the server starts with).
pub(crate) fn realm_listing(loaded: &persistence::LoadedListing, content: &content::Content) -> realm::Listing {
    let row = &loaded.row;
    let (_, item) = item_of_row(&StoredItem {
        id: row.item_id,
        place: persistence::ItemPlace::Pocket(ids::Pocket::Main, 0),
        values: row.item.clone(),
    });
    realm::Listing {
        id: row.id,
        seller: row.seller,
        seller_name: loaded.seller_name.clone().into_boxed_str(),
        item_id: row.item_id,
        vnum: row.item.vnum.get(),
        item: world::items::item_text(&item).into_boxed_str(),
        amount: row.amount,
        sold: row.sold,
        price: row.price,
        package: row.package,
        medal: row.medal,
        days: row.days,
        listed_at: row.listed_at.unix_micros(),
        expires_at: row.expires_at.unix_micros(),
        gold_held: row.gold_held,
        sale_fee_percent: row.sale_fee_percent,
        version: row.version,
        keys: listing_keys(&item, content),
    }
}

/// The search keys of a listed item as `content` gives them (`BazaarRules::search_keys`); none for an item whose
/// definition is gone.
pub(crate) fn listing_keys(item: &world::items::ItemInstance, content: &content::Content) -> realm::SearchKeys {
    let keys = content
        .item(item.vnum)
        .map(|definition| {
            let card = item.specialist();
            content.bazaar_rules().search_keys(
                definition.stats(),
                definition.attributes(),
                content::ItemFacts {
                    rarity: item.rarity.get(),
                    upgrade: item.upgrade,
                    card_level: card.level,
                    perfection: card.perfection.count,
                },
            )
        })
        .unwrap_or_default();
    realm::SearchKeys {
        category: keys.category,
        subs: keys.subs,
        level: keys.level,
        rarity: keys.rarity,
        upgrade: keys.upgrade,
    }
}

/// The shard's record of a stored character, as stored, with the item events an older session left to store (a
/// takeover hands them over).
pub(crate) fn record(
    character: &Character,
    handed_over: Vec<PendingEvent>,
    gold_handed_over: Vec<PendingGoldEvent>,
) -> CharacterRecord {
    let stats = &character.stats;
    CharacterRecord {
        id: character.id,
        name: character.name.as_str().into(),
        class: character.class,
        gender: character.gender,
        hair_style: character.hair_style,
        hair_color: character.hair_color,
        level: stats.level,
        job_level: stats.job_level,
        hero_level: stats.hero_level,
        hp: stats.hp,
        mp: stats.mp,
        map: stats.position.map,
        cell: CellPos {
            x: stats.position.x,
            y: stats.position.y,
        },
        items: Box::new(ItemsSnapshot {
            items: character.items.iter().map(item_of_row).collect(),
            tattoos: stats.extra.tattoos.map(|tattoo| {
                tattoo.map(|t| Tattoo {
                    skill: SkillVnum::new(t.skill),
                    level: t.level,
                })
            }),
            events: handed_over,
        }),
        progress: Box::new(ProgressRecord {
            companions: character.mates.iter().map(companion_of).collect(),
            gold_events: gold_handed_over,
            ..progress_of(stats)
        }),
        save_version: character.save_version,
    }
}

/// The progress a stored character holds: its experience and gold columns and its `extra` (`characters.extra` version
/// 4; no skills, quick bar or buffs for a row older than version 3, every quick bar slot on morph 0 and no refill day
/// for one older than version 4).
fn progress_of(stats: &CharacterStats) -> ProgressRecord {
    let extra = &stats.extra;
    ProgressRecord {
        earned: Earned {
            level_xp: stats.level_xp,
            job_xp: stats.job_level_xp,
            hero_xp: stats.hero_xp,
        },
        gold: stats.gold,
        gold_events: Vec::new(),
        standing: Standing {
            reputation: stats.reputation,
            // Kept whole in the world (`world::Standing`): a stored fraction is cut toward zero.
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a dignity is far inside i32; a fraction is cut"
            )]
            dignity: extra.dignity as i32,
        },
        points: PointPool {
            normal: extra.sp_points,
            additional: extra.sp_additional_points,
            refilled_day: extra.sp_refilled_day,
        },
        skills: extra.skills.iter().copied().map(SkillVnum::new).collect(),
        quick: extra
            .quick_bar
            .iter()
            .map(|slot| QuickEntry {
                morph: slot.morph,
                bar: slot.bar,
                slot: slot.slot,
                kind: slot.kind,
                group: slot.group,
                value: slot.value,
            })
            .collect(),
        buffs: extra
            .buffs
            .iter()
            .map(|buff| BuffRecord {
                card: CardId::new(buff.card),
                level: buff.level,
                remaining_ms: buff.remaining_ms,
            })
            .collect(),
        mate_limits: MateLimits {
            pets: extra.max_pets,
            partners: extra.max_partners,
        },
        auto_revive: AutoRevive {
            pets: extra.options.pet_auto_revive(),
            partners: extra.options.partner_auto_revive(),
        },
        companions: Vec::new(),
        social: Social {
            // The auto-revive bits are `AutoRevive`'s in the world.
            options: extra.options.bits() & !AUTO_REVIVE_BITS,
            muted_until: extra.muted_until.map(WallTime),
            medal: extra.bazaar_medal.map(|medal| Medal {
                tier: medal.tier,
                until: WallTime(medal.until),
            }),
            family_left_at: extra.family_left_at.map(WallTime),
        },
    }
}

/// The bits of the two auto-revive options (`gop 6` and `gop 7`), which the world keeps in `AutoRevive`.
const AUTO_REVIVE_BITS: u32 =
    (1 << (CharacterOptions::PET_AUTO_REVIVE - 1)) | (1 << (CharacterOptions::PARTNER_AUTO_REVIVE - 1));

/// Writes a progress into a character's experience and gold columns and its `extra`.
fn store_progress(stats: &mut CharacterStats, progress: &ProgressRecord) {
    stats.level_xp = progress.earned.level_xp;
    stats.job_level_xp = progress.earned.job_xp;
    stats.hero_xp = progress.earned.hero_xp;
    stats.gold = progress.gold;
    stats.reputation = progress.standing.reputation;
    let extra = &mut stats.extra;
    #[expect(clippy::cast_precision_loss, reason = "a dignity is far inside f32's whole numbers")]
    {
        extra.dignity = progress.standing.dignity as f32;
    }
    extra.sp_points = progress.points.normal;
    extra.sp_additional_points = progress.points.additional;
    extra.sp_refilled_day = progress.points.refilled_day;
    extra.options = CharacterOptions::from_bits(progress.social.options & !AUTO_REVIVE_BITS)
        .with(CharacterOptions::PET_AUTO_REVIVE, progress.auto_revive.pets)
        .with(CharacterOptions::PARTNER_AUTO_REVIVE, progress.auto_revive.partners);
    extra.muted_until = progress.social.muted_until.map(|at| at.0);
    extra.bazaar_medal = progress.social.medal.map(|medal| StoredMedal {
        tier: medal.tier,
        until: medal.until.0,
    });
    extra.family_left_at = progress.social.family_left_at.map(|at| at.0);
    extra.skills = progress.skills.iter().map(|skill| skill.get()).collect();
    extra.quick_bar = progress
        .quick
        .iter()
        .map(|entry| StoredQuickSlot {
            morph: entry.morph,
            bar: entry.bar,
            slot: entry.slot,
            kind: entry.kind,
            group: entry.group,
            value: entry.value,
        })
        .collect();
    extra.buffs = progress
        .buffs
        .iter()
        .map(|buff| StoredBuff {
            card: buff.card.get(),
            level: buff.level,
            remaining_ms: buff.remaining_ms,
        })
        .collect();
}

/// A stored companion as the world keeps it (not on a map).
fn companion_of(mate: &StoredMate) -> Companion {
    let kind = match mate.kind {
        MateKind::Partner => CompanionKind::Partner,
        MateKind::Pet => CompanionKind::Pet,
    };
    Companion::new(
        CompanionRef::new(kind, mate.slot),
        mate.vnum,
        mate.level,
        mate.xp,
        mate.loyalty,
        (mate.hp, mate.mp),
        mate.name.as_deref().map(Into::into),
        mate.in_team,
        mate.skin,
    )
}

/// A companion as stored.
fn stored_mate(companion: &Companion) -> StoredMate {
    let at = companion.at();
    StoredMate {
        kind: match at.kind {
            CompanionKind::Partner => MateKind::Partner,
            CompanionKind::Pet => MateKind::Pet,
        },
        slot: at.slot,
        vnum: companion.vnum,
        level: companion.level,
        xp: companion.xp,
        loyalty: companion.loyalty,
        hp: companion.hp,
        mp: companion.mp,
        name: companion.name.as_deref().map(Into::into),
        in_team: companion.in_team,
        skin: companion.skin,
    }
}

/// The world's role of a stored role.
pub(crate) const fn role(role: persistence::Role) -> world::Role {
    match role {
        persistence::Role::Player => world::Role::Player,
        persistence::Role::Moderator => world::Role::Moderator,
        persistence::Role::TrialGameMaster => world::Role::TrialGameMaster,
        persistence::Role::GameMaster => world::Role::GameMaster,
        persistence::Role::Administrator => world::Role::Administrator,
    }
}

/// What a save writes: the character as it entered, with what the world changed since (its position, HP and MP, items,
/// tattoos and item events, their times on `clock`, experience and gold, skills, quick bar and saved buffs).
pub(crate) fn snapshot(
    character: CharacterId,
    entered: &CharacterStats,
    saved: SaveSnapshot,
    clock: &Clock,
) -> CharacterSnapshot {
    let mut stats = entered.clone();
    stats.position = Position {
        map: saved.map,
        x: saved.cell.x,
        y: saved.cell.y,
    };
    stats.hp = saved.hp;
    stats.mp = saved.mp;
    stats.level = saved.levels.level;
    stats.job_level = saved.levels.job;
    stats.hero_level = saved.levels.hero;
    store_progress(&mut stats, &saved.progress);
    let ItemsSnapshot { items, tattoos, events } = saved.items;
    stats.extra.tattoos = stored_tattoos(&tattoos);
    let events = events
        .into_iter()
        .filter_map(|pending| {
            // Every event a snapshot carries has its key (`World::take_items_snapshot`).
            let key = pending.key?;
            let event = pending.event;
            Some(NewItemEvent {
                key,
                at: clock.wall_time(event.at),
                kind: match event.kind {
                    ItemEventKind::Created => StoredKind::Created,
                    ItemEventKind::Destroyed => StoredKind::Destroyed,
                    ItemEventKind::Changed => StoredKind::Changed,
                    ItemEventKind::Tattoo => StoredKind::Tattoo,
                    ItemEventKind::Sent => StoredKind::Sent,
                    ItemEventKind::Received => StoredKind::Received,
                },
                item: event.item,
                vnum: event.vnum,
                amount: event.amount,
                source: event.source.into(),
                detail: event.detail.map(Into::into),
            })
        })
        .collect();
    let gold_events = saved
        .progress
        .gold_events
        .iter()
        .filter_map(|pending| {
            // Every gold event a snapshot carries has its key (`World::take_progress_snapshot`).
            let key = pending.key?;
            let event = &pending.event;
            Some(NewGoldEvent {
                key,
                at: clock.wall_time(event.at),
                delta: event.delta,
                balance: event.balance,
                source: event.source.as_ref().into(),
                detail: event.detail.as_deref().map(Into::into),
            })
        })
        .collect();
    let mates = saved.progress.companions.iter().map(stored_mate).collect();
    CharacterSnapshot {
        looks: Some(SavedLooks {
            class: saved.class,
            gender: saved.gender,
            hair_style: saved.hair_style,
            hair_color: saved.hair_color,
        }),
        id: character,
        stats,
        items: Some(items.iter().map(|(place, item)| row_of_item(*place, item)).collect()),
        events,
        gold_events,
        mates: Some(mates),
    }
}

/// The gold events of a snapshot not known to be stored, back as the world keeps them (a takeover hands an older
/// session's to the newer one, as its item events).
pub(crate) fn pending_gold_events(events: &[NewGoldEvent], clock: &Clock) -> Vec<PendingGoldEvent> {
    events
        .iter()
        .map(|event| PendingGoldEvent {
            event: GoldEvent {
                at: clock.game_time(event.at),
                delta: event.delta,
                balance: event.balance,
                source: event.source.as_str().into(),
                detail: event.detail.as_deref().map(Into::into),
            },
            key: Some(event.key),
        })
        .collect()
}

/// The item events of a snapshot not known to be stored, back as the world keeps them (a takeover hands an older
/// session's to the newer one).
pub(crate) fn pending_events(events: &[NewItemEvent], clock: &Clock) -> Vec<PendingEvent> {
    events
        .iter()
        .map(|event| PendingEvent {
            event: ItemEvent {
                at: clock.game_time(event.at),
                kind: match event.kind {
                    StoredKind::Created => ItemEventKind::Created,
                    StoredKind::Destroyed => ItemEventKind::Destroyed,
                    StoredKind::Changed => ItemEventKind::Changed,
                    StoredKind::Tattoo => ItemEventKind::Tattoo,
                    StoredKind::Sent => ItemEventKind::Sent,
                    StoredKind::Received => ItemEventKind::Received,
                },
                item: event.item,
                vnum: event.vnum,
                amount: event.amount,
                source: event.source.as_str().into(),
                detail: event.detail.as_deref().map(Into::into),
            },
            key: Some(event.key),
        })
        .collect()
}

/// What an audit checks of a character a world without a store keeps (the simulator, D142): its record as stored and
/// the item and gold events stored for it, by key. The events' times are not read by the audit: they stay game time.
#[must_use]
pub fn audit_data<'a>(
    character: &CharacterRecord,
    item_events: impl Iterator<Item = (&'a (u64, u32), &'a ItemEvent)>,
    gold_events: impl Iterator<Item = (&'a (u64, u32), &'a GoldEvent)>,
) -> AuditData {
    let at = |time: world::GameTime| Timestamp::from_unix_micros(i64::try_from(time.as_millis()).unwrap_or(i64::MAX));
    AuditData {
        character: character.id,
        name: character.name.to_string(),
        gold: character.progress.gold,
        items: character
            .items
            .items
            .iter()
            .map(|(place, item)| row_of_item(*place, item))
            .collect(),
        gold_events: gold_events
            .map(|(&key, event)| NewGoldEvent {
                key,
                at: at(event.at),
                delta: event.delta,
                balance: event.balance,
                source: event.source.to_string(),
                detail: event.detail.as_deref().map(Into::into),
            })
            .collect(),
        item_events: item_events
            .map(|(&key, event)| NewItemEvent {
                key,
                at: at(event.at),
                kind: match event.kind {
                    ItemEventKind::Created => StoredKind::Created,
                    ItemEventKind::Destroyed => StoredKind::Destroyed,
                    ItemEventKind::Changed => StoredKind::Changed,
                    ItemEventKind::Tattoo => StoredKind::Tattoo,
                    ItemEventKind::Sent => StoredKind::Sent,
                    ItemEventKind::Received => StoredKind::Received,
                },
                item: event.item,
                vnum: event.vnum,
                amount: event.amount,
                source: event.source.to_string(),
                detail: event.detail.as_deref().map(Into::into),
            })
            .collect(),
    }
}

fn stored_tattoos(tattoos: &[Option<Tattoo>; TATTOO_SLOTS]) -> [Option<StoredTattoo>; 2] {
    let mut stored = [None; 2];
    for (slot, tattoo) in stored.iter_mut().zip(tattoos) {
        *slot = tattoo.map(|t| StoredTattoo {
            skill: t.skill.get(),
            level: t.level,
        });
    }
    stored
}

const fn place_of(place: StoredPlace) -> ItemPlace {
    match place {
        StoredPlace::Pocket(pocket, slot) => ItemPlace::Pocket(pocket, slot),
        StoredPlace::Worn(slot) => ItemPlace::Worn(slot),
        StoredPlace::Partner { mate, part } => ItemPlace::Partner { mate, part },
    }
}

const fn stored_place(place: ItemPlace) -> StoredPlace {
    match place {
        ItemPlace::Pocket(pocket, slot) => StoredPlace::Pocket(pocket, slot),
        ItemPlace::Worn(slot) => StoredPlace::Worn(slot),
        ItemPlace::Partner { mate, part } => StoredPlace::Partner { mate, part },
    }
}

const fn grade_of(grade: StoredShellGrade) -> ShellGrade {
    match grade {
        StoredShellGrade::C => ShellGrade::C,
        StoredShellGrade::B => ShellGrade::B,
        StoredShellGrade::A => ShellGrade::A,
        StoredShellGrade::S => ShellGrade::S,
        StoredShellGrade::Pvp => ShellGrade::Pvp,
    }
}

const fn stored_grade(grade: ShellGrade) -> StoredShellGrade {
    match grade {
        ShellGrade::C => StoredShellGrade::C,
        ShellGrade::B => StoredShellGrade::B,
        ShellGrade::A => StoredShellGrade::A,
        ShellGrade::S => StoredShellGrade::S,
        ShellGrade::Pvp => StoredShellGrade::Pvp,
    }
}

/// A stored item as the world holds it. Lines with nothing in them are no lines.
pub(crate) fn item_of_row(row: &StoredItem) -> (ItemPlace, ItemInstance) {
    let values = &row.values;
    let stored = &values.lines;
    let b = stored.bonus;
    let lines = Lines {
        shell: stored.shell.as_ref().map(|shell| ShellLines {
            level: shell.level,
            lines: shell
                .lines
                .iter()
                .map(|line| ShellLine {
                    grade: grade_of(line.grade),
                    option: ShellOptionId::new(line.option),
                    value: line.value,
                    weight: line.weight,
                })
                .collect(),
            last: shell.last,
            solvent_used: shell.solvent_used,
        }),
        runes: stored.runes.as_ref().map(|runes| RuneLines {
            level: runes.level,
            lines: runes
                .lines
                .iter()
                .map(|line| RuneLine {
                    rune: RuneId::new(line.rune),
                    tier: line.tier,
                })
                .collect(),
            ruined: runes.ruined,
            solvent_used: runes.solvent_used,
        }),
        cellons: stored
            .cellons
            .iter()
            .map(|line| CellonLine {
                option: CellonOptionId::new(line.option),
                value: line.value,
            })
            .collect(),
        fairy_rate: stored.fairy_rate,
        specialist: stored.specialist.map(|card| SpecialistProgress {
            level: card.level,
            xp: card.xp,
            points: card.points,
            wings: card.wings,
            destroyed: card.destroyed,
            perfection: Perfection {
                count: card.perfections,
                values: card.perfection,
            },
            gem_element: card
                .gem_element
                .and_then(|code| Element::ALL.get(usize::from(code)).copied()),
            wings_look: card.wings_look,
        }),
        partner: stored.partner.map(|card| PartnerProgress {
            agility: card.agility,
            skills: card.skills.map(|slot| {
                slot.map(|learned| PartnerSkill {
                    skill: SkillVnum::new(learned.skill),
                    rank: learned.rank,
                })
            }),
        }),
        fixed: stored.fixed,
        charges: stored.charges,
        resistances: stored.resistances,
        original: stored.original.map(ItemVnum::new),
    };
    let item = ItemInstance {
        id: row.id,
        vnum: values.vnum,
        amount: values.amount,
        rarity: values.rarity,
        upgrade: values.upgrade,
        bonus: RarityBonus {
            min_damage: b.min_damage,
            max_damage: b.max_damage,
            hit_rate: b.hit_rate,
            melee_defence: b.melee_defence,
            ranged_defence: b.ranged_defence,
            magic_defence: b.magic_defence,
            dodge: b.dodge,
        },
        bound: values.bound_to,
        lines: (!lines.is_empty()).then(|| Box::new(lines)),
        expires_at: values.expires_at.map(|at| WallTime(at.unix_micros())),
    };
    (place_of(row.place), item)
}

/// An item of the world as its row.
pub(crate) fn row_of_item(place: ItemPlace, item: &ItemInstance) -> StoredItem {
    let b = item.bonus;
    let mut lines = ItemLines {
        bonus: StoredBonus {
            min_damage: b.min_damage,
            max_damage: b.max_damage,
            hit_rate: b.hit_rate,
            melee_defence: b.melee_defence,
            ranged_defence: b.ranged_defence,
            magic_defence: b.magic_defence,
            dodge: b.dodge,
        },
        ..ItemLines::default()
    };
    if let Some(held) = item.lines.as_deref() {
        lines.shell = held.shell.as_ref().map(|shell| StoredShell {
            level: shell.level,
            lines: shell
                .lines
                .iter()
                .map(|line| StoredShellLine {
                    grade: stored_grade(line.grade),
                    option: line.option.get(),
                    value: line.value,
                    weight: line.weight,
                })
                .collect(),
            last: shell.last,
            solvent_used: shell.solvent_used,
        });
        lines.runes = held.runes.as_ref().map(|runes| StoredRunes {
            level: runes.level,
            lines: runes
                .lines
                .iter()
                .map(|line| StoredRuneLine {
                    rune: line.rune.get(),
                    tier: line.tier,
                })
                .collect(),
            ruined: runes.ruined,
            solvent_used: runes.solvent_used,
        });
        lines.cellons = held
            .cellons
            .iter()
            .map(|line| StoredOptionLine {
                option: line.option.get(),
                value: line.value,
            })
            .collect();
        lines.fairy_rate = held.fairy_rate;
        lines.specialist = held.specialist.map(|card| StoredSpecialist {
            level: card.level,
            xp: card.xp,
            points: card.points,
            wings: card.wings,
            destroyed: card.destroyed,
            perfections: card.perfection.count,
            perfection: card.perfection.values,
            gem_element: card.gem_element.map(|element| element as u8),
            wings_look: card.wings_look,
        });
        lines.partner = held.partner.map(|card| StoredPartner {
            agility: card.agility,
            skills: card.skills.map(|slot| {
                slot.map(|learned| StoredPartnerSkill {
                    skill: learned.skill.get(),
                    rank: learned.rank,
                })
            }),
        });
        lines.fixed = held.fixed;
        lines.charges = held.charges;
        lines.resistances = held.resistances;
        lines.original = held.original.map(ItemVnum::get);
    }
    StoredItem {
        id: item.id,
        place: stored_place(place),
        values: ItemValues {
            vnum: item.vnum,
            amount: item.amount,
            rarity: item.rarity,
            upgrade: item.upgrade,
            bound_to: item.bound,
            expires_at: item.expires_at.map(|at| Timestamp::from_unix_micros(at.0)),
            lines,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ids::{EquipSlot, ItemInstanceId, ItemVnum, MonsterVnum, Pocket, Rarity};

    /// The automatic revival options a game changed (`gop`) are written to `characters.extra` and read back.
    #[test]
    fn the_automatic_revival_options_round_trip() {
        let mut stats = persistence::StartingValues::adventurer().stats;
        assert!(stats.extra.options.pet_auto_revive() && stats.extra.options.partner_auto_revive());
        let mut progress = progress_of(&stats);
        progress.auto_revive = AutoRevive {
            pets: false,
            partners: true,
        };
        store_progress(&mut stats, &progress);
        assert!(!stats.extra.options.pet_auto_revive() && stats.extra.options.partner_auto_revive());
        assert_eq!(progress_of(&stats).auto_revive, progress.auto_revive);
    }

    /// The social state (`characters.extra` version 5) goes to `extra` and back: every option bit but the auto-revives
    /// (which are `AutoRevive`'s), the mute, the medal and the family leave; a new character's options are the world's
    /// start options, so its ledger stays unboxed (D157).
    #[test]
    fn the_social_state_round_trips() {
        let mut stats = persistence::StartingValues::adventurer().stats;
        let mut progress = progress_of(&stats);
        assert_eq!(progress.social, world::Social::default(), "a new character's");
        progress.social.set_option(4, true);
        progress.social.set_option(18, true);
        progress.social.muted_until = Some(WallTime(1_700_000_000_000_000));
        progress.social.medal = Some(world::Medal {
            tier: 2,
            until: WallTime(1_800_000_000_000_000),
        });
        progress.social.family_left_at = Some(WallTime(5));
        store_progress(&mut stats, &progress);
        assert!(stats.extra.options.get(CharacterOptions::WHISPER_BLOCKED));
        assert!(stats.extra.options.pet_auto_revive(), "kept from AutoRevive");
        let back = progress_of(&stats);
        assert_eq!(back.social, progress.social);
        assert_eq!(back.auto_revive, progress.auto_revive);
    }

    /// A companion's every value goes to its `mates` row and back (a partner named, a pet with its monster's name);
    /// a partner's equipment place goes to its `items.place` and back.
    #[test]
    fn a_companion_and_a_partner_place_round_trip() {
        for (at, name) in [
            (CompanionRef::partner(31), Some("Berry".into())),
            (CompanionRef::pet(89), None),
        ] {
            let companion = Companion::new(
                at,
                MonsterVnum::new(317),
                110,
                9_999,
                1000,
                (u32::MAX, 3),
                name,
                true,
                2105,
            );
            assert_eq!(companion_of(&stored_mate(&companion)), companion);
        }
        let place = ItemPlace::Partner {
            mate: 3,
            part: ids::PartnerPart::Gloves,
        };
        assert_eq!(place_of(stored_place(place)), place);
    }

    #[test]
    fn an_item_with_every_value_round_trips_and_empty_lines_are_none() {
        let mut item = ItemInstance::new(ItemInstanceId::new(9), ItemVnum::new(4129), 1);
        item.rarity = Rarity::new(7).unwrap();
        item.upgrade = 13;
        item.bonus.max_damage = 30;
        item.bound = Some(CharacterId::new(3));
        item.expires_at = Some(WallTime(-5));
        item.lines = Some(Box::new(Lines {
            shell: Some(ShellLines {
                level: 85,
                lines: vec![ShellLine {
                    grade: ShellGrade::S,
                    option: ShellOptionId::new(1),
                    value: 9,
                    weight: 2,
                }]
                .into_boxed_slice(),
                last: Some(0),
                solvent_used: true,
            }),
            runes: Some(RuneLines {
                level: 2,
                lines: vec![RuneLine {
                    rune: RuneId::new(4),
                    tier: 1,
                }]
                .into_boxed_slice(),
                ruined: true,
                solvent_used: true,
            }),
            cellons: vec![CellonLine {
                option: CellonOptionId::new(0),
                value: 100,
            }]
            .into_boxed_slice(),
            fairy_rate: Some(2),
            specialist: Some(SpecialistProgress {
                level: 45,
                xp: 1234,
                points: [10, 0, 300, 5],
                wings: 3,
                destroyed: true,
                perfection: Perfection {
                    count: 12,
                    values: [5, 4, 3, 2, 1, 0, 50, 7],
                },
                gem_element: Some(Element::Shadow),
                wings_look: 9,
            }),
            partner: Some(PartnerProgress {
                agility: 40,
                skills: [
                    None,
                    Some(PartnerSkill {
                        skill: SkillVnum::new(1700),
                        rank: 7,
                    }),
                    None,
                ],
            }),
            fixed: true,
            charges: Some(2),
            resistances: [1, -2, 3, 0],
            original: Some(ItemVnum::new(28)),
        }));
        let place = ItemPlace::Worn(EquipSlot::MainWeapon);
        assert_eq!(item_of_row(&row_of_item(place, &item)), (place, item.clone()));

        let mut empty = item;
        empty.lines = Some(Box::default());
        let place = ItemPlace::Pocket(Pocket::Equipment, 2);
        let (_, back) = item_of_row(&row_of_item(place, &empty));
        assert_eq!(back.lines, None);
    }
}

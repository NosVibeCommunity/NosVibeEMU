//! The pages (D167): a search (`c_blist` → `rc_blist`) and one's own listings (`c_slist` → `rc_slist`), both made by
//! the realm over every listing (a global sort), written here with each item's information body.

use crate::Reads;
use crate::window::{self, Throttle};
use game_api::items::{ItemInstance, item_of_text};
use game_api::realm::{BazaarRequest, Listing, RealmRequest, SearchQuery};
use game_api::{Ctx, PacketError, PlayerKey};
use ids::CharacterId;
use packets::bazaar::{BazaarMine, BazaarSearch, Blank, Info, MineEntry, MineResult, SearchEntry, SearchResult};
use packets::friends::Entries;
use std::borrow::Cow;

/// A listing's item, read from its text; none when it does not read (a fault: logged by the caller's refusal).
#[must_use]
pub fn item_of(listing: &Listing) -> Option<ItemInstance> {
    item_of_text(&listing.item)
}

/// `c_blist …`: a page of the listings for sale, from the realm.
///
/// Source: reference servers, the `c_blist` handler (the window open, an NPC or a medal; the request delay; the vnum
/// list read, the category entries skipped).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `c_blist`; [`PacketError::NotNow`] when the window check fails.
pub fn search(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: BazaarSearch<'_> = game_api::decode(line)?;
    window::checked(ctx, player, Throttle::Search)?;
    let character = character(ctx, player)?;
    let page_size = ctx.view::<Reads>().bazaar_rules().doc().page_size;
    let now = ctx.wall_now().0;
    ctx.realm(RealmRequest::Bazaar(BazaarRequest::Search {
        character,
        now,
        query: Box::new(SearchQuery {
            page: packet.page,
            page_size,
            category: packet.category,
            sub: packet.sub,
            level: packet.level,
            rarity: packet.rarity,
            upgrade: packet.upgrade,
            order: packet.order,
            vnums: packet.vnums.iter().copied().collect(),
        }),
    }));
    Ok(())
}

/// `c_slist <page> <filter>`: a page of the player's own listings, from the realm.
///
/// # Errors
/// As [`search`].
pub fn mine(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: BazaarMine = game_api::decode(line)?;
    window::checked(ctx, player, Throttle::Mine)?;
    request_mine(ctx, player, packet.page, packet.filter)
}

/// Asks the realm for a page of the player's own listings.
///
/// # Errors
/// [`PacketError::NotNow`] without a player.
pub fn request_mine(ctx: &mut Ctx<'_>, player: PlayerKey, page: u16, filter: u8) -> Result<(), PacketError> {
    let character = character(ctx, player)?;
    let page_size = ctx.view::<Reads>().bazaar_rules().doc().page_size;
    let now = ctx.wall_now().0;
    ctx.realm(RealmRequest::Bazaar(BazaarRequest::Mine {
        character,
        now,
        page,
        filter: filter.min(3),
        page_size,
    }));
    Ok(())
}

/// The player's character.
///
/// # Errors
/// [`PacketError::NotNow`] without a player.
pub fn character(ctx: &Ctx<'_>, player: PlayerKey) -> Result<CharacterId, PacketError> {
    ctx.player(player)
        .map(game_api::Player::character)
        .ok_or(PacketError::NotNow)
}

/// The runes column of an item's entry: in a search (`rc_blist`) its carved rune level, as the inventory lists it; in
/// one's own listings (`rc_slist`) its rune lines' count. Source: reference servers, the search and own listings
/// generators; review R1-12 (the level in a search).
#[must_use]
pub fn runes_shown(item: &ItemInstance) -> RunesShown {
    RunesShown {
        search: game_api::listing::rune_level(item),
        mine: item
            .lines
            .as_deref()
            .and_then(|lines| lines.runes.as_ref())
            .map_or(0, |runes| u8::try_from(runes.lines.len()).unwrap_or(u8::MAX)),
    }
}

/// The runes column of an item in each page ([`runes_shown`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunesShown {
    /// In a search: the carved rune level.
    pub search: u8,
    /// In one's own listings: the rune lines' count.
    pub mine: u8,
}

/// What a listing shows of its item: rarity, upgrade, runes (none for an item without an information packet), and
/// the information body.
fn shown(ctx: &mut Ctx<'_>, listing: &Listing) -> (i8, u8, Option<RunesShown>, Info<'static>) {
    let Some(item) = item_of(listing) else {
        return (0, 0, None, Info::default());
    };
    let mut line = String::new();
    let runes = runes_shown(&item);
    let has_info = ctx.item_info_text(&item, &mut line);
    let info = if has_info {
        Info::of_line(&line)
    } else {
        Info::default()
    };
    (item.rarity.get(), item.upgrade, has_info.then_some(runes), info)
}

/// The realm's page of a search: `rc_blist`.
///
/// Source: reference servers, the search response generator (each listing's fields, its item's `e_info` without its
/// header, spaces as `^`).
pub fn found(ctx: &mut Ctx<'_>, character: CharacterId, page: u16, now: i64, listings: &[Listing]) {
    let Some(player) = ctx.world().player_by_character(character) else {
        return;
    };
    let mut entries = Vec::with_capacity(listings.len());
    for listing in listings {
        let (rarity, upgrade, runes, info) = shown(ctx, listing);
        entries.push(SearchEntry {
            listing: listing.id,
            seller: listing.seller.get(),
            seller_name: &listing.seller_name,
            vnum: listing.vnum,
            left: listing.left(),
            package: listing.package,
            price: listing.price,
            minutes: listing.minutes_left(now),
            unknown_8: 2,
            unknown_9: 0,
            rarity,
            upgrade,
            runes: Blank(runes.map(|runes| runes.search)),
            unknown_13: 0,
            info,
        });
    }
    ctx.send(
        player,
        &SearchResult {
            page,
            entries: (!entries.is_empty()).then_some(Entries(Cow::Owned(entries))),
        },
    );
}

/// The realm's page of the player's own listings: `rc_slist`.
///
/// Source: reference servers, the own listings generator (status, minutes left −1 when not for sale, the medal mark).
pub fn listed(ctx: &mut Ctx<'_>, character: CharacterId, page: u16, now: i64, listings: &[Listing]) {
    let Some(player) = ctx.world().player_by_character(character) else {
        return;
    };
    let mut entries = Vec::with_capacity(listings.len());
    for listing in listings {
        let (rarity, upgrade, runes, info) = shown(ctx, listing);
        entries.push(MineEntry {
            listing: listing.id,
            seller: listing.seller.get(),
            vnum: listing.vnum,
            sold: listing.sold,
            amount: listing.amount,
            package: listing.package,
            price: listing.price,
            status: listing.status(now) as u8,
            minutes: listing.minutes_left(now),
            medal: listing.medal,
            unknown_10: 0,
            rarity,
            upgrade,
            runes: runes.map_or(0, |runes| runes.mine),
            unknown_14: 0,
            info,
        });
    }
    ctx.send(
        player,
        &MineResult {
            page,
            entries: Cow::Owned(entries),
        },
    );
}

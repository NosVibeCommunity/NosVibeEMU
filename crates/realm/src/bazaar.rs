//! NosBazaar (D167, `docs/spec/bazaar/bazaar.md` §4–§5): every listing, loaded at start, with its search index (by
//! item and by seller), the searches and own-listing pages, and the decisions on each operation before it is
//! reserved. A listing changes only when the character's save that writes the change is stored
//! ([`Bazaar::finalize`]); until then its reservation locks it, so two buyers on two channels, or a buy and a claim,
//! settle in the realm's arrival order.
//!
//! The search sorts every listing found globally, then cuts the page (the reference sorts per item and pages per item:
//! research 3 §B6.7).

use crate::msg::{
    BazaarAnswer, BazaarOp, BazaarOpKind, Listing, ListingStatus, RealmOp, RealmWrite, Refusal, SearchKeys, SearchQuery,
};
use crate::reservations::Reservations;
use ids::CharacterId;
use std::collections::{BTreeMap, BTreeSet};

/// The level band of every champion band (`c_blist`'s level 11 matches 12 to 17).
pub const CHAMPION_GEAR: u8 = 11;

/// The listings and their index (see the module documentation).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bazaar {
    listings: BTreeMap<u64, Listing>,
    by_seller: BTreeSet<(CharacterId, u64)>,
    by_vnum: BTreeSet<(u32, u64)>,
}

impl Bazaar {
    /// The bazaar of these listings (the realm's load at start).
    #[must_use]
    pub fn of(listings: impl IntoIterator<Item = Listing>) -> Self {
        let mut bazaar = Self::default();
        for listing in listings {
            bazaar.insert(listing);
        }
        bazaar
    }

    /// Puts a listing in (replacing one of its number).
    pub fn insert(&mut self, listing: Listing) {
        self.remove(listing.id);
        self.by_seller.insert((listing.seller, listing.id));
        self.by_vnum.insert((listing.vnum, listing.id));
        self.listings.insert(listing.id, listing);
    }

    /// Takes a listing out.
    pub fn remove(&mut self, id: u64) -> Option<Listing> {
        let listing = self.listings.remove(&id)?;
        self.by_seller.remove(&(listing.seller, id));
        self.by_vnum.remove(&(listing.vnum, id));
        Some(listing)
    }

    /// New search keys after a content change (review R1-10): each listing named takes its keys (and its place in the
    /// index); a listing reserved and not stored yet takes them in its reservation, so it is stored with them.
    pub(crate) fn reindex(&mut self, reservations: &mut Reservations, keys: &[(u64, SearchKeys)]) {
        for &(id, new) in keys {
            if let Some(mut listing) = self.remove(id) {
                listing.keys = new;
                self.insert(listing);
            }
        }
        for op in reservations.ops_mut() {
            let RealmOp::Bazaar(op) = op else {
                continue;
            };
            if op.kind != BazaarOpKind::List {
                continue;
            }
            let Some(&(_, new)) = keys.iter().find(|(id, _)| *id == op.listing) else {
                continue;
            };
            if let Some(listing) = op.item.as_deref_mut() {
                listing.keys = new;
            }
            if let RealmWrite::BazaarList(listing) = &mut op.write {
                listing.keys = new;
            }
        }
    }

    /// A listing.
    #[must_use]
    pub fn get(&self, id: u64) -> Option<&Listing> {
        self.listings.get(&id)
    }

    /// Every listing, by number.
    pub fn iter(&self) -> impl Iterator<Item = &Listing> {
        self.listings.values()
    }

    /// How many listings there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.listings.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.listings.is_empty()
    }

    /// How many listings `seller` has.
    #[must_use]
    pub fn count_of(&self, seller: CharacterId) -> usize {
        self.by_seller.range((seller, 0)..=(seller, u64::MAX)).count()
    }

    /// What one listing costs the realm, in bytes (`bazaar_bytes_per_listing`): its entry, its item's text and its
    /// seller's name, and its two index entries (B-tree nodes estimated per entry, as `social_bytes_per_player`).
    #[must_use]
    pub fn listing_bytes(&self, id: u64) -> Option<usize> {
        let listing = self.listings.get(&id)?;
        Some(
            size_of::<(u64, Listing)>()
                + listing.item.len()
                + listing.seller_name.len()
                + size_of::<(CharacterId, u64)>()
                + size_of::<(u32, u64)>(),
        )
    }

    /// A page of the listings for sale at `now` that `query` matches, sorted over all of them (the order's key, then
    /// the listing's number), then cut to the page.
    #[must_use]
    pub fn search(&self, query: &SearchQuery, now: i64) -> Vec<Listing> {
        let mut found: Vec<&Listing> = if query.vnums.is_empty() {
            self.listings.values().collect()
        } else {
            let wanted: BTreeSet<u32> = query.vnums.iter().copied().collect();
            wanted
                .into_iter()
                .flat_map(|vnum| self.by_vnum.range((vnum, 0)..=(vnum, u64::MAX)))
                .filter_map(|(_, id)| self.listings.get(id))
                .collect()
        };
        found.retain(|listing| listing.status(now) == ListingStatus::ForSale && matches(query, listing));
        match query.order {
            1 => found.sort_by(|a, b| b.price.cmp(&a.price).then(a.id.cmp(&b.id))),
            2 => found.sort_by(|a, b| a.left().cmp(&b.left()).then(a.id.cmp(&b.id))),
            3 => found.sort_by(|a, b| b.left().cmp(&a.left()).then(a.id.cmp(&b.id))),
            _ => found.sort_by(|a, b| a.price.cmp(&b.price).then(a.id.cmp(&b.id))),
        }
        let size = usize::from(query.page_size.max(1));
        found
            .into_iter()
            .skip(usize::from(query.page) * size)
            .take(size)
            .cloned()
            .collect()
    }

    /// A page of `seller`'s listings, newest first, those of status `filter` only (0: all), at `now`.
    #[must_use]
    pub fn mine(&self, seller: CharacterId, filter: u8, page: u16, page_size: u8, now: i64) -> Vec<Listing> {
        let size = usize::from(page_size.max(1));
        self.by_seller
            .range((seller, 0)..=(seller, u64::MAX))
            .rev()
            .filter_map(|(_, id)| self.listings.get(id))
            .filter(|listing| filter == 0 || listing.status(now) as u8 == filter)
            .skip(usize::from(page) * size)
            .take(size)
            .cloned()
            .collect()
    }

    /// Decides an operation before it is reserved: the listing exists and the character may do it now; filled in
    /// with the listing as it is and the write its save carries. A new listing counts the seller's listings and the
    /// listings it has reserved and not stored yet.
    ///
    /// # Errors
    /// [`Refusal::Changed`] when the listing is gone or no longer as the player saw it, [`Refusal::Forbidden`] when
    /// the character may not, [`Refusal::Limit`] when the seller has its most listings.
    pub fn decide(&self, reservations: &Reservations, op: &BazaarOp) -> Result<BazaarOp, Refusal> {
        let mut decided = op.clone();
        match op.kind {
            BazaarOpKind::List => {
                let listing = op.item.as_deref().ok_or(Refusal::Changed)?;
                if listing.id != op.listing || listing.seller != op.character || self.listings.contains_key(&op.listing)
                {
                    return Err(Refusal::Changed);
                }
                let pending = reservations
                    .iter()
                    .filter(|(_, reservation)| {
                        matches!(&reservation.op, RealmOp::Bazaar(other)
                            if other.kind == BazaarOpKind::List && other.character == op.character)
                    })
                    .count();
                if self.count_of(op.character) + pending >= usize::from(op.max_listings) {
                    return Err(Refusal::Limit);
                }
                decided.write = RealmWrite::BazaarList(Box::new(listing.clone()));
            }
            BazaarOpKind::Buy => {
                let listing = self.listings.get(&op.listing).ok_or(Refusal::Changed)?;
                if listing.seller == op.character {
                    return Err(Refusal::Forbidden);
                }
                if listing.status(op.now) != ListingStatus::ForSale
                    || listing.price != op.price
                    || op.amount == 0
                    || op.amount > listing.left()
                    || (listing.package && op.amount != listing.left())
                {
                    return Err(Refusal::Changed);
                }
                let gold = listing
                    .price
                    .checked_mul(u64::from(op.amount))
                    .ok_or(Refusal::Changed)?;
                decided.write = RealmWrite::BazaarBuy {
                    listing: listing.id,
                    version: listing.version,
                    amount: op.amount,
                    gold,
                };
                decided.item = Some(Box::new(listing.clone()));
            }
            BazaarOpKind::Claim => {
                let listing = self.listings.get(&op.listing).ok_or(Refusal::Changed)?;
                if listing.seller != op.character {
                    return Err(Refusal::Forbidden);
                }
                decided.write = RealmWrite::BazaarClaim {
                    listing: listing.id,
                    seller: listing.seller,
                    version: listing.version,
                };
                decided.item = Some(Box::new(listing.clone()));
            }
            BazaarOpKind::Modify => {
                let listing = self.listings.get(&op.listing).ok_or(Refusal::Changed)?;
                if listing.seller != op.character || listing.sold > 0 {
                    return Err(Refusal::Forbidden);
                }
                if listing.status(op.now) != ListingStatus::ForSale || op.price == 0 {
                    return Err(Refusal::Changed);
                }
                decided.write = RealmWrite::BazaarMod {
                    listing: listing.id,
                    seller: listing.seller,
                    version: listing.version,
                    price: op.price,
                };
                decided.item = Some(Box::new(listing.clone()));
            }
        }
        Ok(decided)
    }

    /// A stored operation's change (its rows are written already, with the character's save); what its seller is
    /// told: a sale (`Sold`), or its own listings after a price change.
    pub fn finalize(&mut self, op: &BazaarOp) -> Option<BazaarAnswer> {
        match &op.write {
            RealmWrite::BazaarList(listing) => {
                self.insert((**listing).clone());
                None
            }
            RealmWrite::BazaarBuy {
                listing, amount, gold, ..
            } => {
                let row = self.listings.get_mut(listing)?;
                row.sold = row.sold.saturating_add(*amount).min(row.amount);
                row.gold_held = row.gold_held.saturating_add(*gold);
                row.version += 1;
                Some(BazaarAnswer::Sold {
                    seller: row.seller,
                    listing: row.id,
                    vnum: row.vnum,
                    amount: *amount,
                })
            }
            RealmWrite::BazaarClaim { listing, .. } => {
                self.remove(*listing);
                None
            }
            RealmWrite::BazaarMod { listing, price, .. } => {
                let row = self.listings.get_mut(listing)?;
                row.price = *price;
                row.version += 1;
                let seller = row.seller;
                Some(BazaarAnswer::Mine {
                    character: seller,
                    page: 0,
                    now: op.now,
                    listings: self.mine(seller, 0, 0, op.page_size, op.now).into_boxed_slice(),
                })
            }
            RealmWrite::None
            | RealmWrite::Relations(_)
            | RealmWrite::MailParcelCreate(_)
            | RealmWrite::MailParcelClaim { .. }
            | RealmWrite::MailParcelDelete { .. }
            | RealmWrite::Family(_) => None,
        }
    }
}

/// Whether a listing's keys match a query's filters.
fn matches(query: &SearchQuery, listing: &Listing) -> bool {
    let keys = listing.keys;
    let category =
        query.category == 0 || (keys.category == query.category && (query.sub == 0 || keys.subs.contains(&query.sub)));
    let level =
        query.level == 0 || keys.level == query.level || (query.level == CHAMPION_GEAR && keys.level > CHAMPION_GEAR);
    let rarity = query.rarity == 0 || keys.rarity == query.rarity;
    let upgrade = query.upgrade == 0 || keys.upgrade == query.upgrade;
    category && level && rarity && upgrade
}

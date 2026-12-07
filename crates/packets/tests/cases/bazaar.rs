//! NosBazaar (`packets::bazaar`): the client's requests (hostile ones too) and the answers, against the reference
//! servers' layouts and the client analysis goldens, and round trips.

use packets::bazaar::{
    BazaarBuy, BazaarClaim, BazaarClose, BazaarMine, BazaarModify, BazaarRegister, BazaarRegistered, BazaarSearch,
    BazaarSkill, BazaarWindow, Blank, BuyResult, ClaimResult, Info, MineEntry, MineResult, SearchEntry, SearchResult,
};
use packets::friends::Entries;
use std::borrow::Cow;

use crate::support::{channel_packet, round_trip, wire};

#[test]
fn the_client_requests() {
    assert_eq!(channel_packet::<BazaarSkill>("c_skill").unwrap(), BazaarSkill);
    assert_eq!(channel_packet::<BazaarClose>("c_close 1").unwrap().kind, Some(1));
    assert_eq!(channel_packet::<BazaarClose>("c_close").unwrap().kind, None);
    let reg = channel_packet::<BazaarRegister>("c_reg 0 1 0 9 1 4 1 99 63 90 2").unwrap();
    assert_eq!(
        (
            reg.pocket_code(),
            reg.slot,
            reg.duration,
            reg.package,
            reg.amount,
            reg.price,
            reg.tax
        ),
        (1, 0, 4, true, 99, 63, 90)
    );
    for (sent, pocket) in [(4, 0), (0, 0), (1, 1), (2, 2), (9, 1), (10, 2)] {
        let line = format!("c_reg 0 {sent} 0 0 0 1 0 1 1 500 0");
        assert_eq!(
            channel_packet::<BazaarRegister>(&line).unwrap().pocket_code(),
            pocket,
            "{line}"
        );
    }
    let mine = channel_packet::<BazaarMine>("c_slist 2 3").unwrap();
    assert_eq!((mine.page, mine.filter), (2, 3));
    let buy = channel_packet::<BazaarBuy>("c_buy 70001 4012 2 2500000").unwrap();
    assert_eq!(
        (buy.listing, buy.vnum, buy.amount, buy.price),
        (70_001, 4012, 2, 2_500_000)
    );
    let claim = channel_packet::<BazaarClaim>("c_scalc 70001 4012 1 1 233").unwrap();
    assert_eq!(
        (claim.listing, claim.amount, claim.max_amount, claim.price),
        (70_001, 1, 1, 233)
    );
    let quote = channel_packet::<BazaarModify>("c_mod 70001 4012 1 300 0").unwrap();
    assert_eq!((quote.listing, quote.price, quote.confirmed), (70_001, 300, 0));
    // The confirmation the question sends back (`#c_mod^<id>^0^0^<price>^1`, the `#` dropped).
    let answer = channel_packet::<BazaarModify>("c_mod^70001^0^0^300^1").unwrap();
    assert_eq!(
        (answer.listing, answer.vnum, answer.price, answer.confirmed),
        (70_001, 0, 300, 1)
    );
}

#[test]
fn a_search_reads_its_lists_and_refuses_words() {
    // The client's real line: page 1, no category matched, no item matched.
    let search = channel_packet::<BazaarSearch<'_>>("c_blist 1 0 0 0 0 0 0 0 0").unwrap();
    assert_eq!((search.page, search.order), (1, 0));
    assert!(search.categories.is_empty() && search.vnums.is_empty());
    let named = channel_packet::<BazaarSearch<'_>>("c_blist 0 5 2 0 0 0 1 2 51 52 3 4012 4013 4014").unwrap();
    assert_eq!((named.category, named.sub, named.order), (5, 2, 1));
    assert_eq!(&*named.categories, &[51, 52]);
    assert_eq!(&*named.vnums, &[4012, 4013, 4014]);
    // A line that ends at the order reads with no lists.
    assert!(
        channel_packet::<BazaarSearch<'_>>("c_blist 0 0 0 0 0 0 0")
            .unwrap()
            .vnums
            .is_empty()
    );
    // Words, missing items, negative numbers: refused, never a panic.
    for line in [
        "c_blist a 0 0 0 0 0 0 0 0",
        "c_blist 0 0 0 0 0 0 0 0 2 4012",
        "c_blist 0 0 0 0 0 0 0 0 1 x",
        "c_blist 0 0 0 0 0 0 0 1",
        "c_blist 0 -1 0 0 0 0 0 0 0",
        "c_blist 0 0 0 0 0 0 0 65535",
    ] {
        assert!(channel_packet::<BazaarSearch<'_>>(line).is_err(), "{line}");
    }
    round_trip!(named, BazaarSearch<'_>);
}

#[test]
fn the_window_and_simple_answers() {
    wire!(
        BazaarWindow {
            code: 32,
            medal: 2,
            hours: 999
        },
        "wopen 32 2 999",
        BazaarWindow
    );
    wire!(BazaarRegistered { ok: 1 }, "rc_reg 1", BazaarRegistered);
    wire!(
        BuyResult::Bought {
            vnum: 4012,
            seller: "Ada",
            amount: 2,
            price: 2_500_000,
            upgrade: 9,
            rarity: -2,
        },
        "rc_buy 1 4012 Ada 2 2500000 0 9 -2",
        BuyResult<'_>
    );
    wire!(BuyResult::Refused, "rc_buy 0 0  0 0 0 0 0", BuyResult<'_>);
    wire!(
        ClaimResult::Claimed {
            price: 233,
            sold: 0,
            amount: 1,
            taxes: 0,
            profit: 0,
            vnum: 2038,
        },
        "rc_scalc 1 233 0 1 0 0 2038",
        ClaimResult
    );
    wire!(ClaimResult::Refused, "rc_scalc 0 -1 -1 -1 -1 -1 ", ClaimResult);
}

fn mine_entry(listing: u64, info: &'static str) -> MineEntry<'static> {
    MineEntry {
        listing,
        seller: 918_273,
        vnum: 4012,
        sold: 0,
        amount: 1,
        package: false,
        price: 2_500_000,
        status: 1,
        minutes: 1439,
        medal: true,
        unknown_10: 0,
        rarity: -2,
        upgrade: 9,
        runes: 4,
        unknown_14: 0,
        info: Info(Cow::Borrowed(info)),
    }
}

#[test]
fn own_listings_keep_the_clients_two_spaces() {
    // The client analysis golden: the page, an empty field, then each listing followed by a space.
    let entries = [mine_entry(70_001, "2^4012^7^9^0^0"), mine_entry(70_000, "")];
    wire!(
        MineResult {
            page: 2,
            entries: Cow::Borrowed(&entries),
        },
        "rc_slist 2  0 70001|918273|4012|0|1|0|2500000|1|1439|1|0|-2|9|4|0|2^4012^7^9^0^0  \
         70000|918273|4012|0|1|0|2500000|1|1439|1|0|-2|9|4|0| ",
        MineResult<'_>
    );
    wire!(
        MineResult {
            page: 0,
            entries: Cow::Borrowed(&[]),
        },
        "rc_slist 0  0",
        MineResult<'_>
    );
}

#[test]
fn a_search_page_as_the_reference_writes_it() {
    let entries = [
        SearchEntry {
            listing: 7,
            seller: 3,
            seller_name: "Ada",
            vnum: 1,
            left: 1,
            package: false,
            price: 500,
            minutes: 1439,
            unknown_8: 2,
            unknown_9: 0,
            rarity: 7,
            upgrade: 10,
            runes: Blank(Some(0)),
            unknown_13: 0,
            info: Info::of_line("e_info 0 1 7 10 0 1"),
        },
        SearchEntry {
            listing: 8,
            seller: 3,
            seller_name: "Ada",
            vnum: 2024,
            left: 10,
            package: true,
            price: 30,
            minutes: 60,
            unknown_8: 2,
            unknown_9: 0,
            rarity: 0,
            upgrade: 0,
            runes: Blank(None),
            unknown_13: 0,
            info: Info::default(),
        },
    ];
    wire!(
        SearchResult {
            page: 0,
            entries: Some(Entries(Cow::Borrowed(&entries))),
        },
        "rc_blist 0 7|3|Ada|1|1|0|500|1439|2|0|7|10|0|0|0^1^7^10^0^1 8|3|Ada|2024|10|1|30|60|2|0|0|0||0|",
        SearchResult<'_>
    );
    wire!(SearchResult { page: 3, entries: None }, "rc_blist 3", SearchResult<'_>);
}

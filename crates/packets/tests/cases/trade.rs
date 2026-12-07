//! Trade (`packets::trade`, D166; `docs/spec/trade/exchange.md`): the client's requests as it sends them, and the
//! server's lines as the reference servers write them (with the space after an equipment entry), each read back.

use std::borrow::Cow;

use ids::ItemVnum;
use packets::trade::{
    BankExchangeInfo, ExchangeClose, ExchangeEntries, ExchangeEntry, ExchangeList, ExchangeOutcome, ExchangeRequest,
    ExchangeRequestKind, ExchangeWindow, ExchangeWindowEmpty, OfferedItem, OfferedItems,
};

use crate::support::{channel_packet, round_trip, wire};

/// Every request type; `3` and `4` arrive bare, the others with a character; there is no code 0.
#[test]
fn req_exc_reads_every_request_type() {
    for (code, kind) in [
        (1, ExchangeRequestKind::Requested),
        (2, ExchangeRequestKind::Accepted),
        (5, ExchangeRequestKind::Declined),
    ] {
        let line = format!("req_exc {code} 42");
        wire!(ExchangeRequest { kind, target: Some(42) }, &line, ExchangeRequest);
    }
    wire!(
        ExchangeRequest {
            kind: ExchangeRequestKind::Confirmed,
            target: None
        },
        "req_exc 3",
        ExchangeRequest
    );
    wire!(
        ExchangeRequest {
            kind: ExchangeRequestKind::Cancelled,
            target: None
        },
        "req_exc 4",
        ExchangeRequest
    );
    assert!(channel_packet::<ExchangeRequest>("req_exc 0 42").is_err(), "no code 0");
    assert!(channel_packet::<ExchangeRequest>("req_exc 6 42").is_err());
    // The dialog's answers arrive with `^` between the fields.
    assert_eq!(
        channel_packet::<ExchangeRequest>("req_exc^2^42"),
        Ok(ExchangeRequest {
            kind: ExchangeRequestKind::Accepted,
            target: Some(42)
        })
    );
}

/// The client's offer: gold, bank gold in thousands, then triplets; negative gold is read (the rules refuse it), an
/// 11th triplet or one cut short is not.
#[test]
fn exc_list_reads_an_offer() {
    const ITEMS: [OfferedItem; 2] = [
        OfferedItem {
            pocket: 0,
            slot: 3,
            amount: 1,
        },
        OfferedItem {
            pocket: 1,
            slot: 5,
            amount: 7,
        },
    ];
    wire!(
        ExchangeList {
            gold: 500,
            bank_gold: 0,
            items: Some(OfferedItems(Cow::Borrowed(&ITEMS))),
        },
        "exc_list 500 0 0 3 1 1 5 7",
        ExchangeList<'_>
    );
    wire!(
        ExchangeList {
            gold: 0,
            bank_gold: 0,
            items: None,
        },
        "exc_list 0 0",
        ExchangeList<'_>
    );
    let negative: ExchangeList<'_> = channel_packet("exc_list -5 2").expect("negative gold reaches the rules");
    assert_eq!((negative.gold, negative.bank_gold), (-5, 2));
    let ten = format!("exc_list 0 0{}", " 1 0 1".repeat(10));
    assert_eq!(
        channel_packet::<ExchangeList<'_>>(&ten).map(|list| list.items().len()),
        Ok(10)
    );
    let eleven = format!("exc_list 0 0{}", " 1 0 1".repeat(11));
    assert!(channel_packet::<ExchangeList<'_>>(&eleven).is_err(), "at most 10 items");
    assert!(
        channel_packet::<ExchangeList<'_>>("exc_list 0 0 1 2").is_err(),
        "a triplet cut short"
    );
    assert!(
        channel_packet::<ExchangeList<'_>>("exc_list 0").is_err(),
        "bank gold missing"
    );
}

/// The windows: empty when the trade opens; filled with the other side's offer, one space between entries
/// (equipment `j.0.vnum.rarity.upgrade.runes`, stacks `j.pocket.vnum.amount.0`), `-1` for no item.
#[test]
fn exc_list_draws_the_window() {
    wire!(ExchangeWindowEmpty::new(7), "exc_list 1 7 -1", ExchangeWindowEmpty);
    const ENTRIES: [ExchangeEntry; 3] = [
        ExchangeEntry::Equipment {
            index: 0,
            vnum: ItemVnum::new(1),
            rarity: -2,
            upgrade: 7,
            runes: 3,
        },
        ExchangeEntry::Equipment {
            index: 1,
            vnum: ItemVnum::new(12),
            rarity: 5,
            upgrade: 0,
            runes: 0,
        },
        ExchangeEntry::Stack {
            index: 2,
            pocket: 1,
            vnum: ItemVnum::new(1001),
            amount: 25,
        },
    ];
    wire!(
        ExchangeWindow {
            mode: 1,
            registrant: 9,
            gold: 1500,
            bank_gold: 0,
            items: ExchangeEntries(Cow::Borrowed(&ENTRIES)),
        },
        "exc_list 1 9 1500 0 0.0.1.-2.7.3 1.0.12.5.0.0 2.1.1001.25.0",
        ExchangeWindow<'_>
    );
    wire!(
        ExchangeWindow {
            mode: 1,
            registrant: 9,
            gold: 20,
            bank_gold: 0,
            items: ExchangeEntries::default(),
        },
        "exc_list 1 9 20 0 -1",
        ExchangeWindow<'_>
    );
    assert!(
        proto::decode_line::<ExchangeWindow<'_>>("exc_list 1 9 20 0 0.1.1001.25.1").is_err(),
        "a stack ends in 0"
    );
}

/// `exc_close` and `gbex`.
#[test]
fn exc_close_and_gbex() {
    wire!(
        ExchangeClose {
            outcome: ExchangeOutcome::Cancelled
        },
        "exc_close 0",
        ExchangeClose
    );
    wire!(
        ExchangeClose {
            outcome: ExchangeOutcome::Completed
        },
        "exc_close 1",
        ExchangeClose
    );
    wire!(
        BankExchangeInfo {
            bank_gold: 0,
            gold: 1234,
            rank: 0,
            penalty: 0
        },
        "gbex 0 1234 0 0",
        BankExchangeInfo
    );
    round_trip!(
        BankExchangeInfo {
            bank_gold: 5,
            gold: u64::from(u32::MAX),
            rank: 3,
            penalty: 100
        },
        BankExchangeInfo
    );
}

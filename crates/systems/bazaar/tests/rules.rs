//! The bazaar's own arithmetic (D167).

use system_bazaar::claim::profit;

/// The sale fee is a percent of the sold total, rounded down (not the reference's per-item fee times the sold share).
#[test]
fn the_sale_fee_is_a_percent_of_the_sold_total() {
    assert_eq!(profit(400, 5), (20, 380));
    assert_eq!(profit(399, 5), (19, 380));
    assert_eq!(profit(19, 5), (0, 19));
    assert_eq!(profit(1_000_000_000, 0), (0, 1_000_000_000));
    assert_eq!(profit(u64::MAX, 100), (u64::MAX, 0));
    assert_eq!(profit(u64::MAX, 5).0, u64::MAX / 20);
}

/// Review R1-6: every throttled request kind keeps a stamp of its own in the window, so a search never holds a purchase
/// back and the price change's question (no throttle) never holds its answer back.
#[test]
fn every_throttled_request_has_its_own_stamp() {
    use system_bazaar::window::Throttle;
    let kinds = [
        Throttle::Search,
        Throttle::Mine,
        Throttle::List,
        Throttle::Buy,
        Throttle::Modify,
    ];
    let mut stamps: Vec<usize> = kinds.iter().filter_map(|kind| kind.index()).collect();
    stamps.sort_unstable();
    stamps.dedup();
    assert_eq!(stamps, (0..game_api::BAZAAR_THROTTLES).collect::<Vec<_>>());
    assert_eq!(Throttle::None.index(), None);
}

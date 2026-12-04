//! The coverage report: uses per server id, classes, merging.

use effects::{BCardId, Coverage, CoverageClass, ServerId, Sign};

fn id(kind: u8, sub: u8, sign: Sign) -> ServerId {
    ServerId::new(BCardId::new(kind, sub).expect("in the client's table"), sign)
}

#[test]
fn uses_are_counted_per_class() {
    let mut report = Coverage::new();
    report.count(id(3, 1, Sign::X1));
    report.count(id(3, 1, Sign::X1));
    report.count(id(61, 1, Sign::X1));
    let mut other = Coverage::new();
    other.count(id(115, 1, Sign::X1));
    report.merge(&other);

    assert_eq!(report.uses(id(3, 1, Sign::X1)), 2);
    assert_eq!(report.uses(id(3, 1, Sign::X2)), 0);
    let decoded = report.totals(CoverageClass::Decoded);
    assert_eq!((decoded.ids, decoded.uses), (1, 2));
    assert_eq!(report.totals(CoverageClass::Unknown).ids, 1);
    assert_eq!(report.totals(CoverageClass::Dormant).ids, 1, "fishing is dormant (D61)");
    let entries: Vec<_> = report.entries().map(|entry| entry.id.to_string()).collect();
    assert_eq!(entries, ["3.11", "61.11", "115.11"]);
}

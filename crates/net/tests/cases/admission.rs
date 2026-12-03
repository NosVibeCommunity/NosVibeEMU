//! Admission: connections open at once and opened per period, per address.

use net::{Admission, RateLimit, Refusal};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::{Duration, Instant};

const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

#[test]
fn open_connections_are_counted_until_their_ticket_drops() {
    let admission = Arc::new(Admission::new(
        2,
        RateLimit {
            burst: 10,
            refill: Duration::from_secs(1),
        },
    ));
    let now = Instant::now();
    let first = admission.admit(IP, now).unwrap();
    let _second = admission.admit(IP, now).unwrap();
    assert_eq!(admission.admit(IP, now).unwrap_err(), Refusal::TooMany);
    assert_eq!(admission.open_from(IP), 2);
    drop(first);
    assert_eq!(admission.open_from(IP), 1);
    assert!(admission.admit(IP, now).is_ok());
}

#[test]
fn opening_too_fast_is_refused_without_holding_a_place() {
    let admission = Arc::new(Admission::new(
        10,
        RateLimit {
            burst: 1,
            refill: Duration::from_secs(1),
        },
    ));
    let now = Instant::now();
    let _ticket = admission.admit(IP, now).unwrap();
    assert_eq!(admission.admit(IP, now).unwrap_err(), Refusal::TooFast);
    assert_eq!(admission.open_from(IP), 1);
}

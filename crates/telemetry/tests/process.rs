//! The resident set size.

use telemetry::{resident_bytes, vm_rss_bytes};

#[test]
fn reads_the_resident_size_in_kilobytes() {
    let status = "Name:\tserver\nVmPeak:\t  20000 kB\nVmRSS:\t   12345 kB\nThreads:\t9\n";
    assert_eq!(vm_rss_bytes(status), Some(12345 * 1024));
    assert_eq!(vm_rss_bytes("VmRSS:\t12 MB\n"), None);
    assert_eq!(vm_rss_bytes("Name:\tx\n"), None);
}

#[test]
fn this_process_has_a_resident_size() {
    assert!(resident_bytes().is_some_and(|bytes| bytes > 0));
}

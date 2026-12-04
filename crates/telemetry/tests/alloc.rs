//! The counting allocator: per-thread counts for "no allocation here" checks, per-role totals.

use std::hint::black_box;
use telemetry::{ThreadRole, set_thread_role, snapshot, thread_counters, thread_role};

#[test]
fn counts_what_this_thread_allocates_and_frees() {
    assert!(telemetry::installed());
    let before = thread_counters();
    let boxed = black_box(Box::new([0u8; 100]));
    let middle = thread_counters().since(before);
    assert_eq!((middle.allocations, middle.allocated_bytes), (1, 100));
    assert_eq!(middle.frees, 0);
    drop(boxed);
    let after = thread_counters().since(before);
    assert_eq!((after.frees, after.freed_bytes), (1, 100));
}

#[test]
fn a_reallocation_is_one_allocation_of_the_new_size_and_one_free_of_the_old() {
    let mut grown: Vec<u8> = black_box(Vec::with_capacity(16));
    let before = thread_counters();
    grown.reserve_exact(64);
    let delta = thread_counters().since(before);
    assert_eq!(delta.allocations, 1);
    assert_eq!(delta.frees, 1);
    assert_eq!(delta.freed_bytes, 16);
    assert_eq!(delta.allocated_bytes, grown.capacity() as u64);
}

#[test]
fn code_that_reuses_its_buffers_allocates_nothing() {
    let mut text = String::with_capacity(64);
    let before = thread_counters();
    for n in 0..1000 {
        text.clear();
        text.push_str(if n % 2 == 0 { "walk 12 5 1 11" } else { "mv 1 7 12 5 11" });
        black_box(&text);
    }
    assert_eq!(thread_counters().since(before).allocations, 0);
}

#[test]
fn another_thread_does_not_count_on_this_one() {
    let before = thread_counters();
    std::thread::scope(|scope| {
        // The spawn itself allocates on this thread; what the other thread allocates is its own.
        scope.spawn(|| {
            let other = thread_counters();
            black_box(vec![0u8; 4096]);
            assert!(thread_counters().since(other).allocated_bytes >= 4096);
        });
    });
    assert!(thread_counters().since(before).allocated_bytes < 4096);
}

#[test]
fn a_role_counts_the_allocations_of_its_threads() {
    std::thread::spawn(|| {
        assert_eq!(thread_role(), ThreadRole::Other);
        set_thread_role(ThreadRole::Shard);
        assert_eq!(thread_role(), ThreadRole::Shard);
        let shard = |s: telemetry::AllocSnapshot| s.roles[ThreadRole::Shard as usize].counters;
        let before = shard(snapshot());
        let kept = black_box(vec![0u8; 1 << 20]);
        let after = shard(snapshot());
        // Other tests may run shard-role threads at the same time: at least this thread's megabyte.
        assert!(after.since(before).allocated_bytes >= 1 << 20);
        assert!(snapshot().live_bytes() >= 1 << 20);
        drop(kept);
    })
    .join()
    .unwrap();
}

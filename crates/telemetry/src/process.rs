//! What the process holds in memory, as the operating system counts it.

/// The resident set size of this process in bytes (`VmRSS` of `/proc/self/status`), or `None` where there is no such
/// file (not Linux) or it cannot be read.
#[must_use]
pub fn resident_bytes() -> Option<u64> {
    vm_rss_bytes(&std::fs::read_to_string("/proc/self/status").ok()?)
}

/// Asks the system allocator to return unused freed pages to the OS after bulk temporary allocations (such as loading
/// or reloading full content). No-op on platforms without glibc `malloc_trim`.
#[allow(unsafe_code)]
pub fn trim_heap() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> core::ffi::c_int;
        }
        // SAFETY: `malloc_trim(0)` is a thread-safe glibc function with no pointer arguments or aliasing invariants;
        // it only advises the OS to reclaim unused heap pages.
        unsafe {
            let _ = malloc_trim(0);
        }
    }
}

/// `VmRSS` of a `/proc/<pid>/status` text, in bytes (the file says kB); `None` when it has no such line in kB.
#[must_use]
pub fn vm_rss_bytes(status: &str) -> Option<u64> {
    let line = status.lines().find(|line| line.starts_with("VmRSS:"))?;
    let mut words = line.split_whitespace().skip(1);
    let kib: u64 = words.next()?.parse().ok()?;
    match words.next() {
        Some("kB") => kib.checked_mul(1024),
        _ => None,
    }
}

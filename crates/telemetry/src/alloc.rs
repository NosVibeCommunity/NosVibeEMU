//! [`CountingAllocator`]: the system allocator, counting what each thread and each thread role allocates and frees.
//!
//! Two sets of counters:
//!
//! - **Per thread**, in thread-local cells: no atomic, no contention. A test reads them before and after the code it
//!   checks ([`thread_counters`]); only allocations made by that thread count, so other tests and threads of the same
//!   process cannot disturb the result.
//! - **Per role** ([`ThreadRole`]), in global atomics, one cache line per role: what the shard threads, the network
//!   threads and the rest of the process hold ([`snapshot`]). A block freed by another thread than the one that
//!   allocated it is counted as freed by the freeing thread's role, so a role's live bytes are an estimate (they can
//!   even go below zero); the process total is exact.
//!
//! Reading the thread-local cells allocates nothing: they are `const`-initialised and need no destructor, so the
//! allocator can touch them while it serves an allocation.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// What a thread does, for the per-role byte counters. A thread is [`ThreadRole::Other`] until it says otherwise
/// ([`set_thread_role`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum ThreadRole {
    /// Any thread that did not name its role: the main thread, tests, helpers.
    Other = 0,
    /// A shard thread (`runtime`): the world.
    Shard = 1,
    /// A worker of the network runtime: sockets, the lobby, the database, the save worker, MCP.
    Network = 2,
}

impl ThreadRole {
    /// Every role, in counter order.
    pub const ALL: [Self; 3] = [Self::Other, Self::Shard, Self::Network];

    /// Its name in reports (`memory`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Other => "other",
            Self::Shard => "shard",
            Self::Network => "network",
        }
    }

    const fn from_index(index: u8) -> Self {
        match index {
            1 => Self::Shard,
            2 => Self::Network,
            _ => Self::Other,
        }
    }
}

/// What one thread allocated and freed since it started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThreadCounters {
    /// Allocations, a reallocation counted as one.
    pub allocations: u64,
    /// Bytes allocated (a reallocation counts its new size).
    pub allocated_bytes: u64,
    /// Blocks freed, a reallocation counted as one.
    pub frees: u64,
    /// Bytes freed (a reallocation counts its old size).
    pub freed_bytes: u64,
}

impl ThreadCounters {
    const ZERO: Self = Self {
        allocations: 0,
        allocated_bytes: 0,
        frees: 0,
        freed_bytes: 0,
    };

    /// What happened between `earlier` and `self` (counters only grow).
    #[must_use]
    pub const fn since(self, earlier: Self) -> Self {
        Self {
            allocations: self.allocations.wrapping_sub(earlier.allocations),
            allocated_bytes: self.allocated_bytes.wrapping_sub(earlier.allocated_bytes),
            frees: self.frees.wrapping_sub(earlier.frees),
            freed_bytes: self.freed_bytes.wrapping_sub(earlier.freed_bytes),
        }
    }
}

/// What the threads of one role allocated and freed since the process started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoleCounters {
    /// The role.
    pub role: ThreadRole,
    /// Its threads' counters, summed.
    pub counters: ThreadCounters,
}

impl RoleCounters {
    /// Bytes allocated minus bytes freed by the role's threads (see the module documentation for blocks freed by
    /// another role).
    #[must_use]
    pub const fn live_bytes(&self) -> i64 {
        self.counters.allocated_bytes.wrapping_sub(self.counters.freed_bytes) as i64
    }
}

/// The per-role counters at one moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllocSnapshot {
    /// One entry per role, in [`ThreadRole::ALL`] order.
    pub roles: [RoleCounters; 3],
}

impl AllocSnapshot {
    /// Every role together: the process.
    #[must_use]
    pub fn total(&self) -> ThreadCounters {
        self.roles
            .iter()
            .fold(ThreadCounters::ZERO, |sum, role| ThreadCounters {
                allocations: sum.allocations + role.counters.allocations,
                allocated_bytes: sum.allocated_bytes + role.counters.allocated_bytes,
                frees: sum.frees + role.counters.frees,
                freed_bytes: sum.freed_bytes + role.counters.freed_bytes,
            })
    }

    /// Bytes the process holds from the allocator now (exact across roles).
    #[must_use]
    pub fn live_bytes(&self) -> i64 {
        let total = self.total();
        total.allocated_bytes.wrapping_sub(total.freed_bytes) as i64
    }
}

/// The counters of one role, alone on its cache line so two roles never contend.
#[repr(align(64))]
struct RoleCells {
    allocations: AtomicU64,
    allocated_bytes: AtomicU64,
    frees: AtomicU64,
    freed_bytes: AtomicU64,
}

impl RoleCells {
    const fn new() -> Self {
        Self {
            allocations: AtomicU64::new(0),
            allocated_bytes: AtomicU64::new(0),
            frees: AtomicU64::new(0),
            freed_bytes: AtomicU64::new(0),
        }
    }

    fn read(&self, role: ThreadRole) -> RoleCounters {
        RoleCounters {
            role,
            counters: ThreadCounters {
                allocations: self.allocations.load(Ordering::Relaxed),
                allocated_bytes: self.allocated_bytes.load(Ordering::Relaxed),
                frees: self.frees.load(Ordering::Relaxed),
                freed_bytes: self.freed_bytes.load(Ordering::Relaxed),
            },
        }
    }
}

static ROLES: [RoleCells; 3] = [const { RoleCells::new() }; 3];

/// Set by the first allocation through a [`CountingAllocator`].
static INSTALLED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static ROLE: Cell<u8> = const { Cell::new(ThreadRole::Other as u8) };
    static THREAD: Cell<ThreadCounters> = const { Cell::new(ThreadCounters::ZERO) };
}

/// Names the calling thread's role for the per-role counters, from now on.
pub fn set_thread_role(role: ThreadRole) {
    ROLE.with(|cell| cell.set(role as u8));
}

/// The calling thread's role.
#[must_use]
pub fn thread_role() -> ThreadRole {
    ThreadRole::from_index(ROLE.with(Cell::get))
}

/// What the calling thread allocated and freed so far: all zeros when no [`CountingAllocator`] is installed.
#[must_use]
pub fn thread_counters() -> ThreadCounters {
    THREAD.with(Cell::get)
}

/// The per-role counters now: all zeros when no [`CountingAllocator`] is installed.
#[must_use]
pub fn snapshot() -> AllocSnapshot {
    AllocSnapshot {
        roles: ThreadRole::ALL.map(|role| ROLES[role as usize].read(role)),
    }
}

/// Whether a [`CountingAllocator`] serves this process (it has served an allocation).
#[must_use]
pub fn installed() -> bool {
    INSTALLED.load(Ordering::Relaxed)
}

/// The system allocator, with counters. Install it in a binary or a test binary:
///
/// ```ignore
/// #[global_allocator]
/// static ALLOCATOR: telemetry::CountingAllocator = telemetry::CountingAllocator::new();
/// ```
///
/// Cost per allocation: two thread-local updates and two relaxed atomic additions on the role's own cache line.
#[derive(Debug, Default)]
pub struct CountingAllocator;

impl CountingAllocator {
    /// The allocator.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

/// Counts an allocation of `bytes` on the calling thread and its role.
fn allocated(bytes: usize) {
    if !INSTALLED.load(Ordering::Relaxed) {
        INSTALLED.store(true, Ordering::Relaxed);
    }
    let bytes = bytes as u64;
    // `try_with`: a thread that is being torn down still allocates; it is simply not counted per thread.
    let _ = THREAD.try_with(|cell| {
        let mut counters = cell.get();
        counters.allocations += 1;
        counters.allocated_bytes += bytes;
        cell.set(counters);
    });
    let role = ROLE.try_with(Cell::get).unwrap_or(0);
    let cells = &ROLES[usize::from(role).min(ROLES.len() - 1)];
    cells.allocations.fetch_add(1, Ordering::Relaxed);
    cells.allocated_bytes.fetch_add(bytes, Ordering::Relaxed);
}

/// Counts a free of `bytes` on the calling thread and its role.
fn freed(bytes: usize) {
    let bytes = bytes as u64;
    let _ = THREAD.try_with(|cell| {
        let mut counters = cell.get();
        counters.frees += 1;
        counters.freed_bytes += bytes;
        cell.set(counters);
    });
    let role = ROLE.try_with(Cell::get).unwrap_or(0);
    let cells = &ROLES[usize::from(role).min(ROLES.len() - 1)];
    cells.frees.fetch_add(1, Ordering::Relaxed);
    cells.freed_bytes.fetch_add(bytes, Ordering::Relaxed);
}

// The one `unsafe` item of the crate: a global allocator. Every function forwards to the system allocator with the
// caller's arguments unchanged, so it upholds exactly the contract the caller upheld; the counting around it touches
// only `const`-initialised thread-locals without destructors and atomics, which never allocate.
#[allow(unsafe_code)]
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's `layout` is passed on unchanged (non-zero size, as `GlobalAlloc::alloc` requires).
        let block = unsafe { System.alloc(layout) };
        if !block.is_null() {
            allocated(layout.size());
        }
        block
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as in `alloc`.
        let block = unsafe { System.alloc_zeroed(layout) };
        if !block.is_null() {
            allocated(layout.size());
        }
        block
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // SAFETY: `block` was allocated by this allocator, which is `System` underneath, with `layout`.
        unsafe { System.dealloc(block, layout) };
        freed(layout.size());
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: `block` was allocated by `System` (through this allocator) with `layout`; `new_size` is the
        // caller's, unchanged.
        let moved = unsafe { System.realloc(block, layout, new_size) };
        if !moved.is_null() {
            freed(layout.size());
            allocated(new_size);
        }
        moved
    }
}

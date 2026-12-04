//! The telemetry crate's tests. The test binary installs the counting allocator, as a binary that wants it does.

mod alloc;
mod histogram;
mod process;

#[global_allocator]
static ALLOCATOR: telemetry::CountingAllocator = telemetry::CountingAllocator::new();

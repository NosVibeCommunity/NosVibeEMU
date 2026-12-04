//! Feature unification for the workspace, managed by `cargo hakari` (plan §5.1).
//!
//! Every member depends on this crate, which turns on the union of the features the workspace uses for each external
//! dependency, so building one crate does not rebuild shared dependencies with a different feature set. It holds no
//! code; regenerate its manifest with `cargo hakari generate`.

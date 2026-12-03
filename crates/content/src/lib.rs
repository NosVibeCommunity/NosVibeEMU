//! Game content: the kinds and their schema, loading, validation, the versioned immutable store and live
//! reload (change set, prepare, plan, commit at a barrier, reconcile, report, rollback).
//!
//! A version is one table per kind plus derived indexes; code reads definitions through a borrowed view.

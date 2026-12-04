//! The decode table: one `const` row per server id, by family of types.

use crate::raw::ServerId;

use super::Row;

/// The row of a server id. Placeholder until the table lands: every id decodes as unknown.
pub(crate) fn row(id: ServerId) -> &'static Row {
    let _ = id;
    &super::row::PLACEHOLDER
}

//! Reading rows and mapping `sqlx` errors: the conversions between PostgreSQL's signed columns and our types.

use crate::error::{DatabaseError, RepoError};
use crate::time::Timestamp;
use sqlx::postgres::{PgRow, Postgres};
use sqlx::{Decode, Row, Type};

/// The SQL that turns a `bigint` parameter of microseconds since the epoch into a `timestamptz`. Exact up to 2^53 µs
/// (the year 2255), where the `bigint × interval` product stops being exact in `double precision`.
macro_rules! ts_param {
    ($n:literal) => {
        concat!("(TIMESTAMPTZ 'epoch' + $", $n, "::bigint * INTERVAL '1 microsecond')")
    };
}

/// The SQL that reads a `timestamptz` column as `bigint` microseconds since the epoch (exact: `extract` returns
/// `numeric`).
macro_rules! ts_column {
    ($column:literal) => {
        concat!("(extract(epoch FROM ", $column, ") * 1000000)::bigint")
    };
}

pub(crate) use {ts_column, ts_param};

/// A database error while doing `context`.
pub(crate) fn database(context: &'static str) -> impl FnOnce(sqlx::Error) -> RepoError {
    move |e| RepoError::Database(DatabaseError::new(context, e))
}

/// Column `name` of `row` as its own SQL type `S`, converted to `T`; [`RepoError::Corrupt`] names `column` (`table.column`)
/// when the value does not fit.
pub(crate) fn value<'r, S, T>(row: &'r PgRow, name: &'static str, column: &'static str) -> Result<T, RepoError>
where
    S: Decode<'r, Postgres> + Type<Postgres>,
    T: TryFrom<S>,
{
    let raw: S = row.try_get(name).map_err(database("reading a row"))?;
    T::try_from(raw).map_err(|_| RepoError::Corrupt { column })
}

/// Column `name` of `row`, decoded and checked by `parse`.
pub(crate) fn parsed<'r, S, T>(
    row: &'r PgRow,
    name: &'static str,
    column: &'static str,
    parse: impl FnOnce(S) -> Option<T>,
) -> Result<T, RepoError>
where
    S: Decode<'r, Postgres> + Type<Postgres>,
{
    let raw: S = row.try_get(name).map_err(database("reading a row"))?;
    parse(raw).ok_or(RepoError::Corrupt { column })
}

/// A timestamp column read with [`ts_column`].
pub(crate) fn timestamp(row: &PgRow, name: &'static str) -> Result<Timestamp, RepoError> {
    let micros: i64 = row.try_get(name).map_err(database("reading a row"))?;
    Ok(Timestamp::from_unix_micros(micros))
}

/// A nullable timestamp column read with [`ts_column`].
pub(crate) fn optional_timestamp(row: &PgRow, name: &'static str) -> Result<Option<Timestamp>, RepoError> {
    let micros: Option<i64> = row.try_get(name).map_err(database("reading a row"))?;
    Ok(micros.map(Timestamp::from_unix_micros))
}

/// An ID as the `bigint` the database stores, or `None` for an ID no row can have (above `i64::MAX`).
pub(crate) fn db_id(id: u64) -> Option<i64> {
    i64::try_from(id).ok()
}

/// What a failed write broke.
pub(crate) enum Violation<'e> {
    /// The unique index of this name.
    Unique(&'e str),
    /// A foreign key.
    ForeignKey,
}

/// The constraint a database error reports, if it is a unique or foreign-key violation.
pub(crate) fn violation(error: &sqlx::Error) -> Option<Violation<'_>> {
    let sqlx::Error::Database(e) = error else { return None };
    if e.is_unique_violation() {
        Some(Violation::Unique(e.constraint().unwrap_or_default()))
    } else if e.is_foreign_key_violation() {
        Some(Violation::ForeignKey)
    } else {
        None
    }
}

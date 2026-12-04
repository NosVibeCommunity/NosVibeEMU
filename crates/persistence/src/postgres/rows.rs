//! Reading rows and mapping `sqlx` errors: the conversions between PostgreSQL's signed columns and our types.

use crate::error::{DatabaseError, RepoError};
use crate::time::Timestamp;
use sqlx::postgres::types::PgInterval;
use sqlx::postgres::{PgRow, Postgres};
use sqlx::{Decode, Row, Type};

/// The SQL that turns a parameter bound with [`ts`] into a `timestamptz`: the epoch plus an interval of that many
/// microseconds. Exact for every [`Timestamp`] the column can hold: the interval travels as a 64-bit count of
/// microseconds, and adding one without months or days is integer arithmetic that does not depend on the session's
/// time zone. (A `bigint × interval` product goes through `double precision` and loses microseconds past 2^53 µs, the
/// year 2255.)
macro_rules! ts_param {
    ($n:literal) => {
        concat!("(TIMESTAMPTZ 'epoch' + $", $n, "::interval)")
    };
}

/// The SQL that reads a `timestamptz` column as `bigint` microseconds since the epoch, exactly: the epoch of the
/// interval since the epoch, as `numeric`. (The epoch of the `timestamptz` itself is rounded to fewer digits for the
/// largest value, `i64::MAX` µs.)
macro_rules! ts_column {
    ($column:literal) => {
        concat!(
            "(extract(epoch FROM ",
            $column,
            " - TIMESTAMPTZ 'epoch') * 1000000)::bigint"
        )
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

/// A timestamp as the parameter [`ts_param`] reads: its microseconds since the epoch, as an interval.
pub(crate) const fn ts(at: Timestamp) -> PgInterval {
    PgInterval {
        months: 0,
        days: 0,
        microseconds: at.unix_micros(),
    }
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

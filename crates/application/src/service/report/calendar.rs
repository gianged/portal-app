//! Calendar arithmetic behind every report: a year (and month) mapped to the
//! half-open [`Period`] the aggregate queries and archive keys are cut on.

use domain::model::Period;
use time::{Date, Month, OffsetDateTime};

use crate::error::{Error, Result};

fn month_enum(month: u8) -> Result<Month> {
    Month::try_from(month).map_err(|_| Error::Validation("month must be 1-12".into()))
}

fn first_of_month(year: i32, month: u8) -> Result<OffsetDateTime> {
    Ok(Date::from_calendar_date(year, month_enum(month)?, 1)
        .map_err(|e| Error::Validation(e.to_string()))?
        .midnight()
        .assume_utc())
}

/// `[first of month, first of next month)`.
///
/// # Errors
/// Returns `Validation` for a month outside 1-12 or an unrepresentable date.
pub(super) fn month_period(year: i32, month: u8) -> Result<Period> {
    let start = first_of_month(year, month)?;
    let (ny, nm) = if month >= 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    let end = first_of_month(ny, nm)?;
    Ok(Period { start, end })
}

/// `[Jan 1, next Jan 1)`.
///
/// # Errors
/// Returns `Validation` for an unrepresentable date.
pub(super) fn year_period(year: i32) -> Result<Period> {
    Ok(Period {
        start: first_of_month(year, 1)?,
        end: first_of_month(year + 1, 1)?,
    })
}

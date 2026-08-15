//! Holiday-calendar HTTP wrappers. Dates are `"YYYY-MM-DD"`; the list is scoped to
//! a calendar year.

use shared::dto::holiday::{HolidayDto, SetHolidayRequest};

use crate::api::client;
use crate::api::error::FrontendError;

/// Every holiday from Jan 1 to Dec 31 of `year`, date-ascending; any active user
/// may read it.
pub async fn list_year(year: i32) -> Result<Vec<HolidayDto>, FrontendError> {
    let q = client::query(&[("year", &year.to_string())]);
    client::get_json(&format!("/holidays{q}")).await
}

/// Add or rename the holiday on `date` (HR only).
pub async fn set(date: &str, req: &SetHolidayRequest) -> Result<HolidayDto, FrontendError> {
    client::put_json(&format!("/holidays/{date}"), req).await
}

/// Remove the holiday on `date` (HR only).
pub async fn remove(date: &str) -> Result<(), FrontendError> {
    client::del(&format!("/holidays/{date}")).await
}

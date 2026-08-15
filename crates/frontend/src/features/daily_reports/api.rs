//! Daily-report HTTP wrappers. Dates are `"YYYY-MM-DD"` strings; `get_for_date`
//! returns `None` when no report exists yet for that day.

use shared::dto::daily_report::{
    DailyReportDto, ReviewDailyReportRequest, UpsertDailyReportRequest,
};
use shared::dto::ids::{DailyReportId, GroupId};

use crate::api::client;
use crate::api::error::FrontendError;

/// The caller's own report for one date; never another user's.
pub async fn get_for_date(date: &str) -> Result<Option<DailyReportDto>, FrontendError> {
    client::get_json(&format!("/daily-reports/{date}")).await
}

/// The caller's own reports over the inclusive `[from, to]` report-date range.
#[allow(dead_code)]
pub async fn list_mine(from: &str, to: &str) -> Result<Vec<DailyReportDto>, FrontendError> {
    let q = client::query(&[("from", from), ("to", to)]);
    client::get_json(&format!("/daily-reports{q}")).await
}

/// Replace the caller's draft for that date; editable only while draft or
/// returned, and summary plus entries are replaced wholesale.
pub async fn upsert(
    date: &str,
    req: &UpsertDailyReportRequest,
) -> Result<DailyReportDto, FrontendError> {
    client::put_json(&format!("/daily-reports/{date}"), req).await
}

/// Submit a draft report for leader review (owner only).
pub async fn submit(id: DailyReportId) -> Result<DailyReportDto, FrontendError> {
    client::post_empty(&format!("/daily-reports/{}/submit", id.0)).await
}

/// Approve or return a submitted report; caller must lead the owner's group.
pub async fn review(
    id: DailyReportId,
    req: &ReviewDailyReportRequest,
) -> Result<DailyReportDto, FrontendError> {
    client::post_json(&format!("/daily-reports/{}/review", id.0), req).await
}

/// Every member's reports in one group over `[from, to]`; gated to that
/// group's leader or HR.
pub async fn list_for_group(
    group: GroupId,
    from: &str,
    to: &str,
) -> Result<Vec<DailyReportDto>, FrontendError> {
    let q = client::query(&[("from", from), ("to", to)]);
    client::get_json(&format!("/groups/{}/daily-reports{q}", group.0)).await
}

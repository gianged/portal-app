//! Flexible-hours HTTP wrappers. `work_date` is `"YYYY-MM-DD"`; the leader queue
//! and decision are leader-gated server-side.

use shared::dto::flex_hours::{
    DecideFlexRequest, FlexHoursDto, FlexMonthDeltaDto, RequestFlexRequest,
};
use shared::dto::ids::{FlexHoursId, GroupId};

use crate::api::client;
use crate::api::error::FrontendError;

/// File a flex request for one work date; rejected when that date already has
/// one or the monthly approved cap is reached.
pub async fn create(req: &RequestFlexRequest) -> Result<FlexHoursDto, FrontendError> {
    client::post_json("/flex-hours", req).await
}

/// The caller's own requests with a work date in the inclusive `[from, to]` range.
pub async fn list_mine(from: &str, to: &str) -> Result<Vec<FlexHoursDto>, FrontendError> {
    let q = client::query(&[("from", from), ("to", to)]);
    client::get_json(&format!("/flex-hours{q}")).await
}

/// The caller's approved flex hours that month minus the expected total; zero
/// means the month reconciles.
pub async fn month_delta(year: i32, month: u8) -> Result<FlexMonthDeltaDto, FrontendError> {
    let q = client::query(&[("year", &year.to_string()), ("month", &month.to_string())]);
    client::get_json(&format!("/flex-hours/month-delta{q}")).await
}

/// Cancel one of the caller's own requests, allowed only while still pending.
pub async fn cancel(id: FlexHoursId) -> Result<FlexHoursDto, FrontendError> {
    client::post_empty(&format!("/flex-hours/{}/cancel", id.0)).await
}

/// Pending-only queue for one group; already-decided requests never appear.
pub async fn leader_queue(group: GroupId) -> Result<Vec<FlexHoursDto>, FrontendError> {
    let q = client::query(&[("group", &group.0.to_string())]);
    client::get_json(&format!("/flex-hours/queue/leader{q}")).await
}

/// Approve or reject a pending request; approving re-checks the owner's
/// monthly cap.
pub async fn decision(
    id: FlexHoursId,
    req: &DecideFlexRequest,
) -> Result<FlexHoursDto, FrontendError> {
    client::post_json(&format!("/flex-hours/{}/decision", id.0), req).await
}

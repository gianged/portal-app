//! Day-off (leave) HTTP wrappers. Dates are `"YYYY-MM-DD"`; queues and decisions
//! are leader/HR-gated server-side.

use shared::dto::day_off::{CreateDayOffRequest, DayOffDto, DecideDayOffRequest};
use shared::dto::ids::{DayOffId, GroupId};

use crate::api::client;
use crate::api::error::FrontendError;

/// File a new leave request; annual leave must fit the remaining balance, and a
/// past start date is rejected unless the kind allows backdating.
pub async fn create(req: &CreateDayOffRequest) -> Result<DayOffDto, FrontendError> {
    client::post_json("/dayoff", req).await
}

/// The caller's own requests overlapping the `[from, to]` range, any status.
pub async fn list_mine(from: &str, to: &str) -> Result<Vec<DayOffDto>, FrontendError> {
    let q = client::query(&[("from", from), ("to", to)]);
    client::get_json(&format!("/dayoff{q}")).await
}

/// Cancel a still non-terminal request (requester only); refunds any annual-leave
/// balance the approval had consumed.
pub async fn cancel(id: DayOffId) -> Result<DayOffDto, FrontendError> {
    client::post_empty(&format!("/dayoff/{}/cancel", id.0)).await
}

/// Pending requests of every kind in `group`; the caller must be that group's
/// leader, sub-leaders are refused.
pub async fn leader_queue(group: GroupId) -> Result<Vec<DayOffDto>, FrontendError> {
    let q = client::query(&[("group", &group.0.to_string())]);
    client::get_json(&format!("/dayoff/queue/leader{q}")).await
}

/// Leader-approved requests awaiting an HR decision; HR system role only.
pub async fn hr_queue() -> Result<Vec<DayOffDto>, FrontendError> {
    client::get_json("/dayoff/queue/hr").await
}

/// Leader verdict on a pending request (caller must lead a group the requester is
/// in); approving an HR-gated kind hands it to the HR queue instead of finalizing.
pub async fn leader_decision(
    id: DayOffId,
    req: &DecideDayOffRequest,
) -> Result<DayOffDto, FrontendError> {
    client::post_json(&format!("/dayoff/{}/leader-decision", id.0), req).await
}

/// Final HR verdict (HR role only) on an already leader-approved request;
/// approving consumes the annual-leave balance.
pub async fn hr_decision(
    id: DayOffId,
    req: &DecideDayOffRequest,
) -> Result<DayOffDto, FrontendError> {
    client::post_json(&format!("/dayoff/{}/hr-decision", id.0), req).await
}

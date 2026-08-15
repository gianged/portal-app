//! Overtime HTTP wrappers. `work_date` is `"YYYY-MM-DD"`; queues and decisions
//! are leader/HR-gated server-side.

use shared::dto::ids::{GroupId, OvertimeId};
use shared::dto::overtime::{CreateOvertimeRequest, DecideOvertimeRequest, OvertimeDto};

use crate::api::client;
use crate::api::error::FrontendError;

/// File a new overtime request; refused when it would push that month's approved
/// hours past the policy cap.
pub async fn create(req: &CreateOvertimeRequest) -> Result<OvertimeDto, FrontendError> {
    client::post_json("/overtime", req).await
}

/// The caller's own requests whose `work_date` falls in `[from, to]`, any status.
pub async fn list_mine(from: &str, to: &str) -> Result<Vec<OvertimeDto>, FrontendError> {
    let q = client::query(&[("from", from), ("to", to)]);
    client::get_json(&format!("/overtime{q}")).await
}

/// Cancel a still non-terminal request; requester only, not the deciders.
pub async fn cancel(id: OvertimeId) -> Result<OvertimeDto, FrontendError> {
    client::post_empty(&format!("/overtime/{}/cancel", id.0)).await
}

/// Pending requests in `group`; the caller must be that group's leader,
/// sub-leaders are refused.
pub async fn leader_queue(group: GroupId) -> Result<Vec<OvertimeDto>, FrontendError> {
    let q = client::query(&[("group", &group.0.to_string())]);
    client::get_json(&format!("/overtime/queue/leader{q}")).await
}

/// Leader-approved requests awaiting an HR decision; HR system role only.
pub async fn hr_queue() -> Result<Vec<OvertimeDto>, FrontendError> {
    client::get_json("/overtime/queue/hr").await
}

/// Leader verdict on a pending request (caller must lead a group the requester is
/// in); approving advances it to the HR queue rather than finalizing it.
pub async fn leader_decision(
    id: OvertimeId,
    req: &DecideOvertimeRequest,
) -> Result<OvertimeDto, FrontendError> {
    client::post_json(&format!("/overtime/{}/leader-decision", id.0), req).await
}

/// Final HR verdict (HR role only); the request must already be leader-approved.
pub async fn hr_decision(
    id: OvertimeId,
    req: &DecideOvertimeRequest,
) -> Result<OvertimeDto, FrontendError> {
    client::post_json(&format!("/overtime/{}/hr-decision", id.0), req).await
}

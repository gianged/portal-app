//! Leave-balance HTTP wrappers. Balance + statement are the signed-in user's own;
//! grant + adjust target a user and are HR-gated server-side.

use shared::dto::ids::UserId;
use shared::dto::leave_balance::{
    AdjustBalanceRequest, LeaveBalanceDto, LeaveStatementDto, SetLeaveGrantRequest,
};

use crate::api::client;
use crate::api::error::FrontendError;

/// Days available as of today plus the per-year grant breakdown, for the caller.
pub async fn my_balance() -> Result<LeaveBalanceDto, FrontendError> {
    client::get_json("/leave/balance").await
}

/// The caller's own ledger; `from`/`to` bound the transactions only, the grants
/// come back whole.
pub async fn statement(from: &str, to: &str) -> Result<LeaveStatementDto, FrontendError> {
    let q = client::query(&[("from", from), ("to", to)]);
    client::get_json(&format!("/leave/statement{q}")).await
}

/// Another user's balance; allowed only for self, a leader of that member, or HR.
pub async fn user_balance(user: UserId) -> Result<LeaveBalanceDto, FrontendError> {
    client::get_json(&format!("/users/{}/leave/balance", user.0)).await
}

/// Set a user's entitlement for one grant year (HR only); editing an existing
/// year keeps the already-consumed days and clamps the remainder.
pub async fn set_grant(
    user: UserId,
    req: &SetLeaveGrantRequest,
) -> Result<LeaveBalanceDto, FrontendError> {
    client::put_json(&format!("/users/{}/leave/grant", user.0), req).await
}

/// Post a manual correction against the user's newest grant (HR only); conflicts
/// when the user has no grant yet.
pub async fn adjust(
    user: UserId,
    req: &AdjustBalanceRequest,
) -> Result<LeaveBalanceDto, FrontendError> {
    client::post_json(&format!("/users/{}/leave/adjust", user.0), req).await
}

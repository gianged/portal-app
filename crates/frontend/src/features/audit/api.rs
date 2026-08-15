//! Admin audit-log data: the global most-recent feed and per-entity trails.

use uuid::Uuid;

use shared::dto::audit::AuditLogDto;
use shared::dto::ids::{ProjectId, RequestId, TicketId};

use crate::api::client;
use crate::api::error::FrontendError;

/// Most-recent audit entries across all entities (`GET /audit/feed`); admin-only, 403 for non-admins.
pub async fn feed(limit: u32) -> Result<Vec<AuditLogDto>, FrontendError> {
    let limit_s = limit.to_string();
    let q = client::query(&[("limit", &limit_s)]);
    client::get_json(&format!("/audit/feed{q}")).await
}

/// Per-entity audit history (`GET /audit`, admin-only); typed wrappers below keep the schema/table strings in one place.
async fn for_entity(
    entity_schema: &str,
    entity_table: &str,
    entity_id: Uuid,
    limit: u32,
) -> Result<Vec<AuditLogDto>, FrontendError> {
    let id_s = entity_id.to_string();
    let limit_s = limit.to_string();
    let q = client::query(&[
        ("entity_schema", entity_schema),
        ("entity_table", entity_table),
        ("entity_id", &id_s),
        ("limit", &limit_s),
    ]);
    client::get_json(&format!("/audit{q}")).await
}

/// Audit trail for one request, newest first; server caps `limit` at 200.
pub async fn request_trail(id: RequestId, limit: u32) -> Result<Vec<AuditLogDto>, FrontendError> {
    for_entity("project", "requests", id.0, limit).await
}

/// Audit trail for one ticket, newest first; server caps `limit` at 200.
pub async fn ticket_trail(id: TicketId, limit: u32) -> Result<Vec<AuditLogDto>, FrontendError> {
    for_entity("ticket", "tickets", id.0, limit).await
}

/// Audit trail for one project, newest first; server caps `limit` at 200.
pub async fn project_trail(id: ProjectId, limit: u32) -> Result<Vec<AuditLogDto>, FrontendError> {
    for_entity("project", "projects", id.0, limit).await
}

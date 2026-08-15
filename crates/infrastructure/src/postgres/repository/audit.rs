use async_trait::async_trait;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use domain::{
    error::RepositoryError,
    ids::{AuditLogId, UserId},
    model::AuditLog,
    repository::AuditRepository,
};

use crate::postgres::{enums::SqlAuditAction, mappers};

/// [`AuditRepository`] over `audit.audit_log`. Append-only, and
/// `append_dedup` keys on the outbox `event_id`, so a redelivery after a crash
/// writes one row, not two.
pub struct PgAuditRepo {
    pool: PgPool,
}

impl PgAuditRepo {
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

struct AuditRow {
    id: Uuid,
    actor_user_id: Option<Uuid>,
    action: SqlAuditAction,
    entity_schema: String,
    entity_table: String,
    entity_id: Uuid,
    occurred_at: OffsetDateTime,
}

impl From<AuditRow> for AuditLog {
    fn from(r: AuditRow) -> Self {
        Self {
            id: AuditLogId(r.id),
            actor_user_id: r.actor_user_id.map(UserId),
            action: r.action.into(),
            entity_schema: r.entity_schema,
            entity_table: r.entity_table,
            entity_id: r.entity_id,
            occurred_at: r.occurred_at,
        }
    }
}

#[async_trait]
impl AuditRepository for PgAuditRepo {
    #[tracing::instrument(skip_all)]
    async fn append_dedup(&self, e: &AuditLog, event_id: Uuid) -> Result<(), RepositoryError> {
        // immutable append (invariant 5); event_id conflict no-op makes redelivery exactly-once
        let action = SqlAuditAction::from(e.action);
        sqlx::query!(
            r#"INSERT INTO audit.audit_log
                 (id, actor_user_id, action, entity_schema, entity_table, entity_id, occurred_at,
                  event_id)
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
               ON CONFLICT (event_id) DO NOTHING"#,
            e.id.0,
            e.actor_user_id.map(|u| u.0),
            action as SqlAuditAction,
            e.entity_schema,
            e.entity_table,
            e.entity_id,
            e.occurred_at,
            event_id,
        )
        .execute(&self.pool)
        .await
        .map_err(mappers::map_pg_error)?;
        Ok(())
    }

    #[tracing::instrument(skip_all, fields(limit = ?limit))]
    async fn list_for_entity(
        &self,
        entity_schema: &str,
        entity_table: &str,
        entity_id: Uuid,
        limit: u32,
    ) -> Result<Vec<AuditLog>, RepositoryError> {
        // Matches idx_audit_log_entity.
        let rows = sqlx::query_as!(
            AuditRow,
            r#"SELECT
                 id,
                 actor_user_id,
                 action AS "action: SqlAuditAction",
                 entity_schema,
                 entity_table,
                 entity_id,
                 occurred_at
               FROM audit.audit_log
               WHERE entity_schema = $1 AND entity_table = $2 AND entity_id = $3
               ORDER BY occurred_at DESC
               LIMIT $4"#,
            entity_schema,
            entity_table,
            entity_id,
            i64::from(limit),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(mappers::map_pg_error)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    #[tracing::instrument(skip_all, fields(limit = ?limit))]
    async fn list_recent(
        &self,
        limit: u32,
        before: Option<OffsetDateTime>,
    ) -> Result<Vec<AuditLog>, RepositoryError> {
        // global admin feed (idx_audit_log_occurred); NULL `before` = first page
        let rows = sqlx::query_as!(
            AuditRow,
            r#"SELECT
                 id,
                 actor_user_id,
                 action AS "action: SqlAuditAction",
                 entity_schema,
                 entity_table,
                 entity_id,
                 occurred_at
               FROM audit.audit_log
               WHERE $1::timestamptz IS NULL OR occurred_at < $1
               ORDER BY occurred_at DESC
               LIMIT $2"#,
            before,
            i64::from(limit),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(mappers::map_pg_error)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }
}

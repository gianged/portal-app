use async_trait::async_trait;
use sqlx::{PgPool, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use domain::{
    error::RepositoryError,
    ids::{NotificationId, UserId},
    model::{Notification, NotificationPayload},
    repository::NotificationRepository,
};

use crate::postgres::{enums::SqlNotificationKind, mappers};

/// [`NotificationRepository`] over `notification.notifications`. `save_broadcast`
/// writes the whole recipient set in one statement so a company-wide fan-out
/// is a handful of round trips.
pub struct PgNotificationRepo {
    pool: PgPool,
}

impl PgNotificationRepo {
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

struct NotificationRow {
    id: Uuid,
    recipient_user_id: Uuid,
    payload: Json<NotificationPayload>,
    read_at: Option<OffsetDateTime>,
    created_at: OffsetDateTime,
}

impl From<NotificationRow> for Notification {
    fn from(r: NotificationRow) -> Self {
        Self {
            id: NotificationId(r.id),
            recipient_user_id: UserId(r.recipient_user_id),
            payload: r.payload.0,
            read_at: r.read_at,
            created_at: r.created_at,
        }
    }
}

#[async_trait]
impl NotificationRepository for PgNotificationRepo {
    #[tracing::instrument(skip_all, fields(user_id = ?user_id, unread_only = ?unread_only, limit = ?limit))]
    async fn list_for_user(
        &self,
        user_id: UserId,
        unread_only: bool,
        limit: u32,
    ) -> Result<Vec<Notification>, RepositoryError> {
        // unread=true uses the partial unread index, unread=false the created index.
        let rows = sqlx::query_as!(
            NotificationRow,
            r#"SELECT
                 id,
                 recipient_user_id,
                 payload AS "payload: Json<NotificationPayload>",
                 read_at,
                 created_at
               FROM notification.notifications
               WHERE recipient_user_id = $1
                 AND ($2 = false OR read_at IS NULL)
               ORDER BY created_at DESC
               LIMIT $3"#,
            user_id.0,
            unread_only,
            i64::from(limit),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(mappers::map_pg_error)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    #[tracing::instrument(skip_all, fields(user_id = ?user_id))]
    async fn count_unread(&self, user_id: UserId) -> Result<u64, RepositoryError> {
        let row = sqlx::query!(
            r#"SELECT COUNT(*) AS "count!"
               FROM notification.notifications
               WHERE recipient_user_id = $1 AND read_at IS NULL"#,
            user_id.0,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(mappers::map_pg_error)?;
        u64::try_from(row.count).map_err(|_| RepositoryError::Backend("negative count".into()))
    }

    #[tracing::instrument(skip_all)]
    async fn save(&self, n: &Notification) -> Result<(), RepositoryError> {
        let kind = SqlNotificationKind::from(n.kind());
        let payload = Json(&n.payload);
        sqlx::query!(
            r#"INSERT INTO notification.notifications
                 (id, recipient_user_id, kind, payload, read_at, created_at)
               VALUES ($1, $2, $3, $4, $5, $6)
               ON CONFLICT (id) DO UPDATE SET
                 recipient_user_id = EXCLUDED.recipient_user_id,
                 kind              = EXCLUDED.kind,
                 payload           = EXCLUDED.payload,
                 read_at           = EXCLUDED.read_at"#,
            n.id.0,
            n.recipient_user_id.0,
            kind as SqlNotificationKind,
            payload as Json<&NotificationPayload>,
            n.read_at,
            n.created_at,
        )
        .execute(&self.pool)
        .await
        .map_err(mappers::map_pg_error)?;
        Ok(())
    }

    #[tracing::instrument(skip_all, fields(recipients = recipients.len()))]
    async fn save_broadcast(
        &self,
        ids: &[NotificationId],
        recipients: &[UserId],
        payload: &NotificationPayload,
        created_at: OffsetDateTime,
    ) -> Result<(), RepositoryError> {
        if ids.len() != recipients.len() {
            return Err(RepositoryError::Backend(
                "save_broadcast: ids/recipients length mismatch".into(),
            ));
        }
        if ids.is_empty() {
            return Ok(());
        }
        let kind = SqlNotificationKind::from(payload.kind());
        let json = Json(payload);
        let ids: Vec<Uuid> = ids.iter().map(|i| i.0).collect();
        let recipients: Vec<Uuid> = recipients.iter().map(|r| r.0).collect();
        sqlx::query!(
            r#"INSERT INTO notification.notifications
                 (id, recipient_user_id, kind, payload, read_at, created_at)
               SELECT u.id, u.recipient, $3, $4, NULL, $5
               FROM UNNEST($1::uuid[], $2::uuid[]) AS u(id, recipient)
               ON CONFLICT (id) DO NOTHING"#,
            &ids,
            &recipients,
            kind as SqlNotificationKind,
            json as Json<&NotificationPayload>,
            created_at,
        )
        .execute(&self.pool)
        .await
        .map_err(mappers::map_pg_error)?;
        Ok(())
    }

    #[tracing::instrument(skip_all, fields(user_id = ?user_id, ids = ids.len()))]
    async fn mark_read_many(
        &self,
        user_id: UserId,
        ids: &[NotificationId],
        at: OffsetDateTime,
    ) -> Result<u64, RepositoryError> {
        let ids: Vec<Uuid> = ids.iter().map(|i| i.0).collect();
        // idempotent: read_at IS NULL keeps the first timestamp; empty $2 = all unread
        let result = sqlx::query!(
            r#"UPDATE notification.notifications
               SET read_at = $3
               WHERE recipient_user_id = $1
                 AND read_at IS NULL
                 AND (cardinality($2::uuid[]) = 0 OR id = ANY($2))"#,
            user_id.0,
            &ids,
            at,
        )
        .execute(&self.pool)
        .await
        .map_err(mappers::map_pg_error)?;
        Ok(result.rows_affected())
    }

    #[tracing::instrument(skip_all)]
    async fn delete_read_before(&self, cutoff: OffsetDateTime) -> Result<u64, RepositoryError> {
        let result = sqlx::query!(
            r#"DELETE FROM notification.notifications
               WHERE read_at IS NOT NULL AND read_at < $1"#,
            cutoff,
        )
        .execute(&self.pool)
        .await
        .map_err(mappers::map_pg_error)?;
        Ok(result.rows_affected())
    }
}

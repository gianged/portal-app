use std::sync::Arc;

use domain::{
    ids::{AuditLogId, UserId},
    model::{AuditAction, AuditLog, CommentEntity},
    repository::{AuditRepository, OutboxRepository},
};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{error::Result, events::DomainEvent};

/// Projects audited [`DomainEvent`]s from the transactional outbox into
/// immutable [`AuditLog`] rows. Runs in the worker with no permission checks;
/// records only who/what/which/when, leaving `payload_*` empty to avoid
/// serialising domain structs that carry secrets (e.g. `User.password_hash`).
pub struct AuditProjector {
    audit: Arc<dyn AuditRepository>,
    outbox: Arc<dyn OutboxRepository>,
}

/// Variants with no audit row by design: chat and attendance carry no
/// `auth`/`org`/`project`/`ticket` entity to log against. Exhaustive on purpose,
/// so a new variant cannot compile until someone decides.
const fn unaudited(event: &DomainEvent) -> bool {
    match event {
        DomainEvent::RequestProgressUpdated { .. }
        | DomainEvent::MessagePosted { .. }
        | DomainEvent::MessageEdited { .. }
        | DomainEvent::MessageDeleted { .. }
        | DomainEvent::AnnouncementPosted { .. }
        | DomainEvent::AnnouncementEdited { .. }
        | DomainEvent::AnnouncementDeleted { .. }
        | DomainEvent::AttendancePolicyUpdated { .. }
        | DomainEvent::DailyReportSubmitted { .. }
        | DomainEvent::DailyReportReviewed { .. }
        | DomainEvent::LeaveBalanceAdjusted { .. }
        | DomainEvent::LeaveBalanceExpiring { .. }
        | DomainEvent::DayOffRequested { .. }
        | DomainEvent::DayOffDecided { .. }
        | DomainEvent::DayOffCancelled { .. }
        | DomainEvent::OvertimeRequested { .. }
        | DomainEvent::OvertimeDecided { .. }
        | DomainEvent::OvertimeCancelled { .. }
        | DomainEvent::FlexRequested { .. }
        | DomainEvent::FlexDecided { .. }
        | DomainEvent::FlexCancelled { .. }
        | DomainEvent::FlexMonthUnreconciled { .. } => true,
        DomainEvent::UserCreated { .. }
        | DomainEvent::UserActivated { .. }
        | DomainEvent::UserDeactivated { .. }
        | DomainEvent::UserReactivated { .. }
        | DomainEvent::UserProfileUpdated { .. }
        | DomainEvent::UserPasswordChanged { .. }
        | DomainEvent::UserPasswordReset { .. }
        | DomainEvent::GroupCreated { .. }
        | DomainEvent::GroupDeleted { .. }
        | DomainEvent::GroupMetadataUpdated { .. }
        | DomainEvent::MembershipAdded { .. }
        | DomainEvent::MembershipRoleChanged { .. }
        | DomainEvent::MembershipDeactivated { .. }
        | DomainEvent::LeadershipTransferred { .. }
        | DomainEvent::ProjectCreated { .. }
        | DomainEvent::ProjectMetadataUpdated { .. }
        | DomainEvent::ProjectStatusChanged { .. }
        | DomainEvent::ProjectInviteSent { .. }
        | DomainEvent::ProjectInviteResponded { .. }
        | DomainEvent::ProjectCollaboratorRemoved { .. }
        | DomainEvent::RequestCreated { .. }
        | DomainEvent::RequestMetadataUpdated { .. }
        | DomainEvent::RequestAssigned { .. }
        | DomainEvent::RequestStatusChanged { .. }
        | DomainEvent::TicketRaised { .. }
        | DomainEvent::TicketTriaged { .. }
        | DomainEvent::TicketAssigned { .. }
        | DomainEvent::TicketStatusChanged { .. }
        | DomainEvent::TicketAutoClosed { .. }
        | DomainEvent::CommentAdded { .. }
        | DomainEvent::CommentEdited { .. }
        | DomainEvent::CommentDeleted { .. } => false,
    }
}

/// Builds an immutable audit row.
fn row(
    actor: Option<UserId>,
    action: AuditAction,
    schema: &str,
    table: &str,
    entity_id: Uuid,
    occurred_at: OffsetDateTime,
) -> AuditLog {
    AuditLog {
        id: AuditLogId(Uuid::now_v7()),
        actor_user_id: actor,
        action,
        entity_schema: schema.to_owned(),
        entity_table: table.to_owned(),
        entity_id,
        occurred_at,
    }
}

/// [`row`] with the schema/table derived from the comment's parent entity.
fn comment_row(
    entity: CommentEntity,
    actor: Option<UserId>,
    action: AuditAction,
    entity_id: Uuid,
    occurred_at: OffsetDateTime,
) -> AuditLog {
    let (schema, table) = match entity {
        CommentEntity::Request { .. } => ("project", "request_comments"),
        CommentEntity::Ticket { .. } => ("ticket", "ticket_comments"),
    };
    row(actor, action, schema, table, entity_id, occurred_at)
}

/// `auth.users` rows.
fn user_row(event: &DomainEvent) -> Option<AuditLog> {
    use AuditAction::{Create, StatusChange, Update};

    Some(match event {
        DomainEvent::UserCreated {
            user_id, actor, at, ..
        } => row(Some(*actor), Create, "auth", "users", user_id.0, *at),
        // First login is self-service; no acting admin.
        DomainEvent::UserActivated { user_id, at, .. } => {
            row(None, StatusChange, "auth", "users", user_id.0, *at)
        }
        DomainEvent::UserDeactivated {
            user_id, actor, at, ..
        }
        | DomainEvent::UserReactivated {
            user_id, actor, at, ..
        } => row(Some(*actor), StatusChange, "auth", "users", user_id.0, *at),
        DomainEvent::UserProfileUpdated {
            user_id, actor, at, ..
        }
        | DomainEvent::UserPasswordReset {
            user_id, actor, at, ..
        } => row(Some(*actor), Update, "auth", "users", user_id.0, *at),
        DomainEvent::UserPasswordChanged { user_id, at } => {
            row(Some(*user_id), Update, "auth", "users", user_id.0, *at)
        }
        _ => return None,
    })
}

/// `org.groups` and `org.memberships` rows.
fn org_row(event: &DomainEvent) -> Option<AuditLog> {
    use AuditAction::{Create, Delete, Transfer, Update};

    Some(match event {
        DomainEvent::GroupCreated {
            group_id,
            actor,
            at,
            ..
        } => row(Some(*actor), Create, "org", "groups", group_id.0, *at),
        DomainEvent::GroupDeleted {
            group_id,
            actor,
            at,
            ..
        } => row(Some(*actor), Delete, "org", "groups", group_id.0, *at),
        DomainEvent::GroupMetadataUpdated {
            group_id,
            actor,
            at,
            ..
        } => row(Some(*actor), Update, "org", "groups", group_id.0, *at),
        DomainEvent::LeadershipTransferred {
            group_id,
            actor,
            at,
            ..
        } => row(Some(*actor), Transfer, "org", "groups", group_id.0, *at),
        DomainEvent::MembershipAdded {
            membership_id,
            actor,
            at,
            ..
        } => row(
            Some(*actor),
            Create,
            "org",
            "memberships",
            membership_id.0,
            *at,
        ),
        DomainEvent::MembershipRoleChanged {
            membership_id,
            actor,
            at,
            ..
        } => row(
            Some(*actor),
            Update,
            "org",
            "memberships",
            membership_id.0,
            *at,
        ),
        DomainEvent::MembershipDeactivated {
            membership_id,
            actor,
            at,
            ..
        } => row(
            Some(*actor),
            Delete,
            "org",
            "memberships",
            membership_id.0,
            *at,
        ),
        _ => return None,
    })
}

/// `project.projects`, `project.project_invites`, and `project.requests` rows.
fn project_row(event: &DomainEvent) -> Option<AuditLog> {
    use AuditAction::{Assign, Create, Delete, StatusChange, Update};

    Some(match event {
        DomainEvent::ProjectCreated {
            project_id,
            actor,
            at,
            ..
        } => row(
            Some(*actor),
            Create,
            "project",
            "projects",
            project_id.0,
            *at,
        ),
        DomainEvent::ProjectMetadataUpdated {
            project_id,
            actor,
            at,
            ..
        } => row(
            Some(*actor),
            Update,
            "project",
            "projects",
            project_id.0,
            *at,
        ),
        DomainEvent::ProjectStatusChanged {
            project_id,
            actor,
            at,
            ..
        } => row(
            Some(*actor),
            StatusChange,
            "project",
            "projects",
            project_id.0,
            *at,
        ),
        DomainEvent::ProjectCollaboratorRemoved {
            project_id,
            actor,
            at,
            ..
        } => row(
            Some(*actor),
            Delete,
            "project",
            "projects",
            project_id.0,
            *at,
        ),
        DomainEvent::ProjectInviteSent {
            invite_id,
            actor,
            at,
            ..
        } => row(
            Some(*actor),
            Create,
            "project",
            "project_invites",
            invite_id.0,
            *at,
        ),
        DomainEvent::ProjectInviteResponded {
            invite_id,
            actor,
            at,
            ..
        } => row(
            Some(*actor),
            StatusChange,
            "project",
            "project_invites",
            invite_id.0,
            *at,
        ),
        DomainEvent::RequestCreated {
            request_id,
            actor,
            at,
            ..
        } => row(
            Some(*actor),
            Create,
            "project",
            "requests",
            request_id.0,
            *at,
        ),
        DomainEvent::RequestMetadataUpdated {
            request_id,
            actor,
            at,
            ..
        } => row(
            Some(*actor),
            Update,
            "project",
            "requests",
            request_id.0,
            *at,
        ),
        DomainEvent::RequestAssigned {
            request_id,
            actor,
            at,
            ..
        } => row(
            Some(*actor),
            Assign,
            "project",
            "requests",
            request_id.0,
            *at,
        ),
        DomainEvent::RequestStatusChanged {
            request_id,
            actor,
            at,
            ..
        } => row(
            Some(*actor),
            StatusChange,
            "project",
            "requests",
            request_id.0,
            *at,
        ),
        _ => return None,
    })
}

/// `ticket.tickets` rows.
fn ticket_row(event: &DomainEvent) -> Option<AuditLog> {
    use AuditAction::{Assign, Create, StatusChange, Update};

    Some(match event {
        DomainEvent::TicketRaised {
            ticket_id,
            requester,
            at,
            ..
        } => row(
            Some(*requester),
            Create,
            "ticket",
            "tickets",
            ticket_id.0,
            *at,
        ),
        DomainEvent::TicketTriaged {
            ticket_id,
            actor,
            at,
            ..
        } => row(Some(*actor), Update, "ticket", "tickets", ticket_id.0, *at),
        DomainEvent::TicketAssigned {
            ticket_id,
            actor,
            at,
            ..
        } => row(Some(*actor), Assign, "ticket", "tickets", ticket_id.0, *at),
        DomainEvent::TicketStatusChanged {
            ticket_id,
            actor,
            at,
            ..
        } => row(
            Some(*actor),
            StatusChange,
            "ticket",
            "tickets",
            ticket_id.0,
            *at,
        ),
        // System action, no actor (precedent: UserActivated).
        DomainEvent::TicketAutoClosed { ticket_id, at } => {
            row(None, StatusChange, "ticket", "tickets", ticket_id.0, *at)
        }
        _ => return None,
    })
}

/// `project.request_comments` / `ticket.ticket_comments` rows.
fn comment_event_row(event: &DomainEvent) -> Option<AuditLog> {
    use AuditAction::{Create, Delete, Update};

    Some(match event {
        DomainEvent::CommentAdded {
            comment_id,
            entity,
            actor,
            at,
            ..
        } => comment_row(*entity, Some(*actor), Create, comment_id.0, *at),
        DomainEvent::CommentEdited {
            comment_id,
            entity,
            actor,
            at,
            ..
        } => comment_row(*entity, Some(*actor), Update, comment_id.0, *at),
        DomainEvent::CommentDeleted {
            comment_id,
            entity,
            actor,
            at,
        } => comment_row(*entity, Some(*actor), Delete, comment_id.0, *at),
        _ => return None,
    })
}

/// Maps one event to its audit row, one helper per schema. `None` for the
/// deliberately [`unaudited`] variants; an audited variant with no mapping is
/// logged rather than dropped in silence.
fn project(event: &DomainEvent) -> Option<AuditLog> {
    if unaudited(event) {
        return None;
    }
    let entry = user_row(event)
        .or_else(|| org_row(event))
        .or_else(|| project_row(event))
        .or_else(|| ticket_row(event))
        .or_else(|| comment_event_row(event));
    if entry.is_none() {
        tracing::error!(
            topic = event.topic(),
            "audited event has no projection; audit row skipped"
        );
    }
    entry
}

impl AuditProjector {
    #[must_use]
    pub fn new(audit: Arc<dyn AuditRepository>, outbox: Arc<dyn OutboxRepository>) -> Self {
        Self { audit, outbox }
    }

    /// Drains up to `batch` unprocessed outbox records into the audit log,
    /// returning how many were settled. Audit rows dedup on the record id, so
    /// a redelivery after a crash between append and mark is exactly-once end
    /// to end. Events that do not project (no audit mapping) are settled too.
    ///
    /// # Errors
    /// Returns a repository error if reading, appending, or marking fails; the
    /// next drain re-claims whatever was not marked.
    #[tracing::instrument(skip_all)]
    pub async fn drain(&self, batch: u32) -> Result<usize> {
        let records = self.outbox.claim_unprocessed(batch).await?;
        let settled = records.len();
        for record in records {
            match serde_json::from_slice::<DomainEvent>(&record.payload) {
                Ok(event) => {
                    if let Some(entry) = project(&event) {
                        self.audit.append_dedup(&entry, record.id).await?;
                    }
                }
                // poison row: settle so it cannot wedge head of backlog
                Err(e) => {
                    tracing::error!(id = %record.id, error = %e,
                        "undecodable outbox event; dropping");
                }
            }
            self.outbox.mark_processed(record.id).await?;
        }
        Ok(settled)
    }
}

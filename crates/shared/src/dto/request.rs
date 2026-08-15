use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::dto::{
    common::{GroupSummaryDto, UserSummaryDto},
    ids::{ProjectId, RequestAttachmentId, RequestId, UserId},
    wire_enum,
};

wire_enum! {
    /// Mirrors `domain::model::RequestStatus`. Variants are in lifecycle order.
    RequestStatus {
        Draft => "draft" | "Draft",
        Submitted => "submitted" | "Submitted",
        Assigned => "assigned" | "Assigned",
        InProgress => "in_progress" | "In Progress",
        Review => "review" | "Review",
        Completed => "completed" | "Completed",
        Cancelled => "cancelled" | "Cancelled",
    }
}

wire_enum! {
    /// Mirrors `domain::model::RequestPriority`. Request-specific, so it lives here.
    RequestPriority {
        Low => "low" | "Low",
        Normal => "normal" | "Normal",
        High => "high" | "High",
        Urgent => "urgent" | "Urgent",
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestAttachmentDto {
    pub id: RequestAttachmentId,
    pub filename: String,
    pub content_type: String,
    pub size_bytes: u64,
    /// Presigned, time-limited URL the client uses to fetch the file.
    pub download_url: String,
    pub uploaded_by: UserSummaryDto,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestDto {
    pub id: RequestId,
    pub project_id: ProjectId,
    pub creator: UserSummaryDto,
    pub assignee: Option<UserSummaryDto>,
    pub title: String,
    pub description: String,
    pub status: RequestStatus,
    pub priority: RequestPriority,
    pub progress: u8,
    #[serde(with = "time::serde::rfc3339::option")]
    pub due_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestDetailDto {
    pub request: RequestDto,
    /// Owner group of the request's project; drives client-side gating of the
    /// leader-only lifecycle actions.
    pub owner_group: GroupSummaryDto,
    pub attachments: Vec<RequestAttachmentDto>,
}

/// Maps to `application::commands::CreateRequestCommand`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateRequestRequest {
    pub project_id: ProjectId,
    pub title: String,
    pub description: String,
    pub priority: RequestPriority,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub due_at: Option<OffsetDateTime>,
}

/// `None` = leave unchanged.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateRequestRequest {
    pub title: Option<String>,
    pub description: Option<String>,
    pub priority: Option<RequestPriority>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub due_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssignRequestRequest {
    pub assignee_user_id: UserId,
}

/// New completion percentage (0-100); validated server-side.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SetRequestProgressRequest {
    pub progress: u8,
}

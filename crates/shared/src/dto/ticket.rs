use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::dto::{
    common::UserSummaryDto,
    ids::{TicketId, UserId},
    wire_enum,
};

/// Mirrors `domain::model::TicketStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TicketStatus {
    Open,
    Triaged,
    Assigned,
    InProgress,
    Resolved,
    Closed,
    Reopened,
}

impl TicketStatus {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Triaged => "Triaged",
            Self::Assigned => "Assigned",
            Self::InProgress => "In Progress",
            Self::Resolved => "Resolved",
            Self::Closed => "Closed",
            Self::Reopened => "Reopened",
        }
    }
}

wire_enum! {
    /// Mirrors `domain::model::TicketPriority`. Set during triage.
    TicketPriority {
        Low => "low" | "Low",
        Normal => "normal" | "Normal",
        High => "high" | "High",
        Urgent => "urgent" | "Urgent",
    }
}

wire_enum! {
    /// Mirrors `domain::model::TicketCategory`.
    TicketCategory {
        Hardware => "hardware" | "Hardware",
        Software => "software" | "Software",
        Access => "access" | "Access",
        Other => "other" | "Other",
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TicketDto {
    pub id: TicketId,
    pub requester: UserSummaryDto,
    pub assignee: Option<UserSummaryDto>,
    pub title: String,
    pub description: String,
    pub status: TicketStatus,
    /// `None` until the ticket is triaged.
    pub priority: Option<TicketPriority>,
    pub category: TicketCategory,
    #[serde(with = "time::serde::rfc3339::option")]
    pub triaged_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub resolved_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub closed_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    /// True on a create response whose authz grant is still being reconciled;
    /// permissions may lag briefly. Always false on reads.
    #[serde(default)]
    pub authz_pending: bool,
}

/// Maps to `application::commands::RaiseTicketCommand`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RaiseTicketRequest {
    pub title: String,
    pub description: String,
    pub category: TicketCategory,
}

/// Triage sets the priority (required once a ticket leaves `open`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriageTicketRequest {
    pub priority: TicketPriority,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssignTicketRequest {
    pub assignee_user_id: UserId,
}

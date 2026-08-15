use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};

use crate::dto::{common::UserSummaryDto, ids::DayOffId, wire_enum};

wire_enum! {
    /// Mirrors `domain::model::DayOffKind`.
    DayOffKind {
        AnnualLeave => "annual_leave" | "Annual leave",
        SickLeave => "sick_leave" | "Sick leave",
        UnpaidLeave => "unpaid_leave" | "Unpaid leave",
        Remote => "remote" | "Remote",
        Other => "other" | "Other",
    }
}

impl DayOffKind {
    /// Annual leave needs leader then HR; everything else is leader-only.
    #[must_use]
    pub fn requires_hr_approval(self) -> bool {
        matches!(self, Self::AnnualLeave)
    }

    /// Sick / unpaid leave may be filed for a past date.
    #[must_use]
    pub fn allows_backdate(self) -> bool {
        matches!(self, Self::SickLeave | Self::UnpaidLeave)
    }

    /// Only annual leave draws down the balance.
    #[must_use]
    pub fn consumes_balance(self) -> bool {
        matches!(self, Self::AnnualLeave)
    }
}

/// Mirrors `domain::model::DayOffStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DayOffStatus {
    Pending,
    LeaderApproved,
    Approved,
    Rejected,
    Cancelled,
}

impl DayOffStatus {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "Pending",
            Self::LeaderApproved => "Leader approved",
            Self::Approved => "Approved",
            Self::Rejected => "Rejected",
            Self::Cancelled => "Cancelled",
        }
    }
}

/// A leave request with its requester and decision metadata. Dates are
/// `"YYYY-MM-DD"`; `days` is the computed working-day count.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DayOffDto {
    pub id: DayOffId,
    pub requester: UserSummaryDto,
    pub kind: DayOffKind,
    pub start_date: Date,
    pub end_date: Date,
    pub start_half: bool,
    pub end_half: bool,
    pub days: f64,
    pub reason: String,
    pub status: DayOffStatus,
    pub leader: Option<UserSummaryDto>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub leader_decided_at: Option<OffsetDateTime>,
    pub hr: Option<UserSummaryDto>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub hr_decided_at: Option<OffsetDateTime>,
    pub decision_note: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

/// Body of `POST /dayoff`. Maps to `CreateDayOffCommand`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateDayOffRequest {
    pub kind: DayOffKind,
    pub start_date: Date,
    pub end_date: Date,
    #[serde(default)]
    pub start_half: bool,
    #[serde(default)]
    pub end_half: bool,
    #[serde(default)]
    pub reason: String,
}

/// A leader's or HR's decision. Maps to `DecideDayOffCommand`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecideDayOffRequest {
    pub approve: bool,
    #[serde(default)]
    pub note: String,
}

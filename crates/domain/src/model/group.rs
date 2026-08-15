use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::ids::{GroupId, MembershipId, UserId};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Group {
    pub id: GroupId,
    pub name: String,
    pub description: String,
    pub kind: GroupKind,
    /// Soft delete: set hides the group from active queries; the row stays so
    /// history keeps resolving.
    pub archived_at: Option<OffsetDateTime>,
    /// Optimistic-lock version as loaded; the guarded save bumps it.
    pub version: i64,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

/// IT is modeled as a special-purpose group (per the spec), not as a per-user
/// identity. IT staff = members of the group with `kind = It`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupKind {
    Standard,
    It,
}

/// One user's place in one group. Deactivated rather than deleted, so history
/// keeps resolving; `deactivated_at` is the only liveness signal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Membership {
    pub id: MembershipId,
    pub group_id: GroupId,
    pub user_id: UserId,
    pub role: GroupRole,
    pub joined_at: OffsetDateTime,
    pub deactivated_at: Option<OffsetDateTime>,
    /// Optimistic-lock version as loaded; the guarded save bumps it.
    pub version: i64,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

/// A user's role inside one group. Per-group, not org-wide: the same user can
/// lead one group and be a plain member of another. Exactly one `Leader` per
/// group is enforced by a partial unique index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupRole {
    Leader,
    SubLeader,
    Member,
}

impl Membership {
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.deactivated_at.is_none()
    }

    pub fn deactivate(&mut self, now: OffsetDateTime) {
        self.deactivated_at = Some(now);
        self.updated_at = now;
    }

    /// Revives a deactivated membership, resetting `joined_at` so tenure counts
    /// from the return rather than the original join.
    pub fn rejoin(&mut self, role: GroupRole, now: OffsetDateTime) {
        self.role = role;
        self.joined_at = now;
        self.deactivated_at = None;
        self.updated_at = now;
    }

    pub fn change_role(&mut self, role: GroupRole, now: OffsetDateTime) {
        self.role = role;
        self.updated_at = now;
    }
}

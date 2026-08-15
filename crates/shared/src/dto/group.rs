use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::dto::{
    common::UserSummaryDto,
    ids::{GroupId, MembershipId, UserId},
    wire_enum,
};

wire_enum! {
    /// Mirrors `domain::model::GroupKind`. IT is a special-purpose group, not a
    /// per-user identity.
    GroupKind {
        Standard => "standard" | "Standard",
        It => "it" | "IT",
    }
}

wire_enum! {
    /// A user's role within a single group. Mirrors `domain::model::GroupRole`.
    GroupRole {
        Leader => "leader" | "Leader",
        SubLeader => "sub_leader" | "Sub-leader",
        Member => "member" | "Member",
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupDto {
    pub id: GroupId,
    pub name: String,
    pub description: String,
    pub kind: GroupKind,
    pub member_count: u32,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    /// True on a create response whose authz grant is still being reconciled;
    /// permissions may lag briefly. Always false on reads.
    #[serde(default)]
    pub authz_pending: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MembershipDto {
    pub id: MembershipId,
    pub user: UserSummaryDto,
    pub role: GroupRole,
    #[serde(with = "time::serde::rfc3339")]
    pub joined_at: OffsetDateTime,
    /// `false` once the membership has been deactivated (derived from
    /// `deactivated_at`).
    pub active: bool,
    /// True on a create response whose authz grant is still being reconciled;
    /// permissions may lag briefly. Always false on reads.
    #[serde(default)]
    pub authz_pending: bool,
}

/// Group header plus its roster.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupDetailDto {
    pub group: GroupDto,
    pub members: Vec<MembershipDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateGroupRequest {
    pub name: String,
    pub description: String,
    pub kind: GroupKind,
}

/// `None` = leave unchanged.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateGroupRequest {
    pub name: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddMemberRequest {
    pub user_id: UserId,
    pub role: GroupRole,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangeMemberRoleRequest {
    pub role: GroupRole,
}

/// Hands the single leader slot from `from_user_id` to `to_user_id`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferLeadershipRequest {
    pub from_user_id: UserId,
    pub to_user_id: UserId,
}

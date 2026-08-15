//! The `ReBAC` vocabulary: relation names, subject/object id formatting, and
//! the error mapping every tuple write shares. Nothing here performs IO; both
//! [`Permissions`](super::Permissions) and
//! [`AccessProvisioner`](super::AccessProvisioner) build their strings from it,
//! so no service ever touches a raw tuple.

use domain::{
    error::{AuthzError, RepositoryError},
    ids::{ChannelId, GroupId, ProjectId, ServiceAccountId, TicketId, UserId},
    model::{GroupRole, SystemRole},
};

use crate::error::{ConflictCode, Error};

// MUST match infra/openfga/authorization-model.json or checks silently deny
pub(super) const REL_MEMBER: &str = "member";
pub(super) const REL_DIRECT_MEMBER: &str = "direct_member";
pub(super) const REL_LEADER: &str = "leader";
pub(super) const REL_SUB_LEADER: &str = "sub_leader";
pub(super) const REL_VIEWER: &str = "viewer";
pub(super) const REL_CAN_ASSIGN_REQUEST: &str = "can_assign_request";
pub(super) const REL_HR: &str = "hr";
pub(super) const REL_DIRECTOR: &str = "director";
pub(super) const REL_COMPANY: &str = "company";
pub(super) const REL_OWNER_GROUP: &str = "owner_group";
pub(super) const REL_COLLABORATOR_GROUP: &str = "collaborator_group";
pub(super) const REL_PARENT_GROUP: &str = "parent_group";
pub(super) const REL_REQUESTER: &str = "requester";
pub(super) const REL_ASSIGNEE: &str = "assignee";
pub(super) const REL_IT_GROUP: &str = "it_group";
pub(super) const REL_PROJECT_READER: &str = "project_reader";
pub(super) const REL_REQUEST_READER: &str = "request_reader";
pub(super) const REL_REPORT_READER: &str = "report_reader";

/// The single well-known `company` object holding the org-wide `director`, `hr`,
/// and `member` (wildcard) relations; reused when tying a resource to the company.
pub(super) const COMPANY_OBJECT: &str = "company:portal";
/// Type-bound wildcard subject: every user. Backs `company#member`, which the
/// general channel's viewer computes from.
pub(super) const USER_WILDCARD: &str = "user:*";

pub(super) fn subj_user(id: UserId) -> String {
    format!("user:{}", id.0)
}

pub(super) fn subj_service_account(id: ServiceAccountId) -> String {
    format!("service_account:{}", id.0)
}

pub(super) fn subj_group(id: GroupId) -> String {
    format!("group:{}", id.0)
}

pub(super) fn obj_group(id: GroupId) -> String {
    format!("group:{}", id.0)
}

pub(super) fn obj_project(id: ProjectId) -> String {
    format!("project:{}", id.0)
}

pub(super) fn obj_ticket(id: TicketId) -> String {
    format!("ticket:{}", id.0)
}

pub(super) fn obj_group_channel(id: ChannelId) -> String {
    format!("group_channel:{}", id.0)
}

pub(super) fn obj_general_channel(id: ChannelId) -> String {
    format!("general_channel:{}", id.0)
}

pub(super) fn role_relation(role: GroupRole) -> &'static str {
    match role {
        GroupRole::Leader => REL_LEADER,
        GroupRole::SubLeader => REL_SUB_LEADER,
        // `group#member` computed, not assignable; union folds `direct_member` back in
        GroupRole::Member => REL_DIRECT_MEMBER,
    }
}

pub(super) fn company_role_relation(role: SystemRole) -> &'static str {
    match role {
        SystemRole::Hr => REL_HR,
        SystemRole::Director => REL_DIRECTOR,
    }
}

/// Read scope grantable to a service account on the external API, mapped 1:1 to
/// a `company` relation assignable to `service_account` subjects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceAccountScope {
    Projects,
    Requests,
    Reports,
}

impl ServiceAccountScope {
    pub const ALL: [ServiceAccountScope; 3] = [Self::Projects, Self::Requests, Self::Reports];

    pub(super) const fn relation(self) -> &'static str {
        match self {
            Self::Projects => REL_PROJECT_READER,
            Self::Requests => REL_REQUEST_READER,
            Self::Reports => REL_REPORT_READER,
        }
    }
}

/// Maps a tuple-write `AuthzError::Denied` to `Conflict` (the backend rejected the
/// write, not a domain authz failure) so it isn't surfaced as 403 to the caller.
pub(super) fn map_authz_write(err: AuthzError) -> Error {
    match err {
        AuthzError::Denied => Error::Conflict(ConflictCode::AuthzWriteDenied),
        AuthzError::Backend(msg) => Error::Repository(RepositoryError::Backend(msg)),
    }
}

#[cfg(test)]
mod tests {
    //! Vocabulary guard: the relation strings this module sends to `OpenFGA` must
    //! match the loaded authorization model, or checks silently deny.
    use std::collections::HashSet;

    use serde_json::Value;

    const MODEL_JSON: &str = include_str!("../../../../infra/openfga/authorization-model.json");

    fn model() -> Value {
        serde_json::from_str(MODEL_JSON).expect("authorization-model.json is valid JSON")
    }

    fn type_def(model: &Value, ty: &str) -> Value {
        model["type_definitions"]
            .as_array()
            .expect("type_definitions array")
            .iter()
            .find(|t| t["type"] == ty)
            .unwrap_or_else(|| panic!("type `{ty}` missing from model"))
            .clone()
    }

    /// All relations declared on a type (computed or directly assignable).
    fn relations(model: &Value, ty: &str) -> HashSet<String> {
        type_def(model, ty)["relations"]
            .as_object()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// Only the directly-assignable relations, listed under `metadata.relations`;
    /// writing a tuple to any other relation is rejected by `OpenFGA`.
    fn assignable(model: &Value, ty: &str) -> HashSet<String> {
        type_def(model, ty)["metadata"]["relations"]
            .as_object()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default()
    }

    #[test]
    fn check_relations_exist_in_model() {
        let m = model();
        let checks = [
            ("project", super::REL_VIEWER),
            ("project", super::REL_CAN_ASSIGN_REQUEST),
            ("ticket", super::REL_VIEWER),
            ("group_channel", super::REL_VIEWER),
        ];
        for (ty, rel) in checks {
            assert!(
                relations(&m, ty).contains(rel),
                "check relation `{rel}` does not exist on type `{ty}` in the model"
            );
        }
    }

    #[test]
    fn written_relations_are_directly_assignable() {
        let m = model();
        let writes = [
            ("group", super::REL_LEADER),
            ("group", super::REL_SUB_LEADER),
            ("group", super::REL_DIRECT_MEMBER),
            ("group", super::REL_COMPANY),
            ("company", super::REL_HR),
            ("company", super::REL_DIRECTOR),
            ("company", super::REL_MEMBER),
            ("company", super::REL_PROJECT_READER),
            ("company", super::REL_REQUEST_READER),
            ("company", super::REL_REPORT_READER),
            ("project", super::REL_OWNER_GROUP),
            ("project", super::REL_COLLABORATOR_GROUP),
            ("project", super::REL_COMPANY),
            ("ticket", super::REL_REQUESTER),
            ("ticket", super::REL_ASSIGNEE),
            ("ticket", super::REL_IT_GROUP),
            ("ticket", super::REL_COMPANY),
            ("group_channel", super::REL_PARENT_GROUP),
            ("group_channel", super::REL_COMPANY),
            ("general_channel", super::REL_COMPANY),
        ];
        for (ty, rel) in writes {
            assert!(
                assignable(&m, ty).contains(rel),
                "written relation `{rel}` on type `{ty}` is not directly assignable \
                 (OpenFGA would reject the write) — e.g. `member` is computed, write `direct_member`"
            );
        }
    }

    #[test]
    fn director_reads_all_resources_except_direct_messages() {
        // Invariant 10: Directors read everything non-direct; DMs stay private.
        let m = model();
        for ty in ["project", "ticket", "group_channel"] {
            let viewer = type_def(&m, ty)["relations"]["viewer"].to_string();
            assert!(
                viewer.contains("director"),
                "type `{ty}` viewer must union `director from company`"
            );
        }
        let direct = type_def(&m, "direct_channel")["relations"]["viewer"].to_string();
        assert!(
            !direct.contains("director"),
            "direct_channel viewer must NOT include director (invariant 10)"
        );
    }
}

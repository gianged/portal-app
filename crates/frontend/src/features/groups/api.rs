//! Group + membership HTTP wrappers; the directory (`list`) backs group pickers across features, and the rest drive the group detail / roster admin page.

use shared::dto::group::{
    AddMemberRequest, ChangeMemberRoleRequest, CreateGroupRequest, GroupDetailDto, GroupDto,
    MembershipDto, TransferLeadershipRequest, UpdateGroupRequest,
};
use shared::dto::ids::{GroupId, UserId};

use crate::api::client;
use crate::api::error::FrontendError;

/// All groups in the org (`GET /groups`).
pub async fn list() -> Result<Vec<GroupDto>, FrontendError> {
    client::get_json("/groups").await
}

/// Group header + roster (`GET /groups/{id}`).
pub async fn get(id: GroupId) -> Result<GroupDetailDto, FrontendError> {
    client::get_json(&format!("/groups/{}", id.0)).await
}

/// Create a group (HR only); also provisions the group's chat channel.
pub async fn create(req: &CreateGroupRequest) -> Result<GroupDto, FrontendError> {
    client::post_json("/groups", req).await
}

/// Edit group metadata (HR only); a rename propagates to the chat channel.
#[allow(dead_code)] // TODO: unused for now
pub async fn update(id: GroupId, req: &UpdateGroupRequest) -> Result<GroupDto, FrontendError> {
    client::patch_json(&format!("/groups/{}", id.0), req).await
}

/// Add a user to a group (HR only); a previously deactivated membership is
/// reactivated in place rather than duplicated.
pub async fn add_member(
    id: GroupId,
    req: &AddMemberRequest,
) -> Result<MembershipDto, FrontendError> {
    client::post_json(&format!("/groups/{}/members", id.0), req).await
}

/// Change a member's role (HR only); refuses to demote the last leader or to
/// promote a second one.
pub async fn change_role(
    group: GroupId,
    user: UserId,
    req: &ChangeMemberRoleRequest,
) -> Result<MembershipDto, FrontendError> {
    client::patch_json(&format!("/groups/{}/members/{}", group.0, user.0), req).await
}

/// Deactivate a membership (HR only); refused for a group's last leader, who
/// must be handed off via [`transfer_leadership`] first.
pub async fn remove_member(group: GroupId, user: UserId) -> Result<(), FrontendError> {
    client::del(&format!("/groups/{}/members/{}", group.0, user.0)).await
}

/// Hand leadership to another member (HR only); both must be active members and
/// `from` must currently be the leader.
pub async fn transfer_leadership(
    group: GroupId,
    from: UserId,
    to: UserId,
) -> Result<(), FrontendError> {
    let body = TransferLeadershipRequest {
        from_user_id: from,
        to_user_id: to,
    };
    client::post_json_no_content(&format!("/groups/{}/transfer-leadership", group.0), &body).await
}

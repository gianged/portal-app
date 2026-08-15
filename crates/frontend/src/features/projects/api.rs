//! Project + project-invite HTTP wrappers; projects are listed per owning group (there is no global list) and invites per group.

use shared::dto::ids::{GroupId, ProjectId, ProjectInviteId};
use shared::dto::project::{
    ChangeProjectStatusRequest, CreateProjectRequest, InviteGroupRequest, ProjectDetailDto,
    ProjectDto, ProjectInviteDto, RespondInviteRequest, SetProjectProgressRequest,
    UpdateProjectMetadataRequest,
};
use web_sys::js_sys;

use crate::api::client;
use crate::api::error::FrontendError;

/// Projects owned by a group (`GET /projects?owner_group=…`); `q` filters by name substring.
pub async fn list_for_owner_group(
    group: GroupId,
    q: Option<String>,
) -> Result<Vec<ProjectDto>, FrontendError> {
    let gid = group.0.to_string();
    let mut pairs: Vec<(&str, &str)> = vec![("owner_group", &gid)];
    let encoded = q.map(|term| String::from(js_sys::encode_uri_component(&term)));
    if let Some(encoded) = &encoded {
        pairs.push(("q", encoded));
    }
    let query = client::query(&pairs);
    client::get_json(&format!("/projects{query}")).await
}

/// Project header + collaborators + pending invites (`GET /projects/{id}`).
pub async fn get(id: ProjectId) -> Result<ProjectDetailDto, FrontendError> {
    client::get_json(&format!("/projects/{}", id.0)).await
}

/// Create a project (owner-group leaders only); it starts in `planning`.
pub async fn create(req: &CreateProjectRequest) -> Result<ProjectDto, FrontendError> {
    client::post_json("/projects", req).await
}

/// Rename or re-describe a project (owner-group leaders / sub-leaders).
#[allow(dead_code)] // TODO: unused for now
pub async fn update(
    id: ProjectId,
    req: &UpdateProjectMetadataRequest,
) -> Result<ProjectDto, FrontendError> {
    client::patch_json(&format!("/projects/{}", id.0), req).await
}

/// Drive the project lifecycle (owner-group leaders only); `active` resolves to
/// activate or resume by state; terminal statuses cascade-cancel open requests.
pub async fn change_status(
    id: ProjectId,
    req: &ChangeProjectStatusRequest,
) -> Result<ProjectDto, FrontendError> {
    client::post_json(&format!("/projects/{}/status", id.0), req).await
}

/// Set a project's manual completion percentage (group leaders / sub-leaders).
pub async fn set_progress(id: ProjectId, progress: u8) -> Result<ProjectDto, FrontendError> {
    let req = SetProjectProgressRequest { progress };
    client::post_json(&format!("/projects/{}/progress", id.0), &req).await
}

/// Invite a group to collaborate (owner-group leaders only); the project must
/// be active and the target must not already collaborate or hold an invite.
pub async fn invite_group(
    id: ProjectId,
    req: &InviteGroupRequest,
) -> Result<ProjectInviteDto, FrontendError> {
    client::post_json(&format!("/projects/{}/invites", id.0), req).await
}

/// Drop a collaborator group (owner-group leaders only), revoking its access.
pub async fn remove_collaborator(project: ProjectId, group: GroupId) -> Result<(), FrontendError> {
    client::del(&format!(
        "/projects/{}/collaborators/{}",
        project.0, group.0
    ))
    .await
}

/// Pending invites addressed to a group (`GET /project-invites?group=…`).
pub async fn list_invites_for_group(
    group: GroupId,
) -> Result<Vec<ProjectInviteDto>, FrontendError> {
    let gid = group.0.to_string();
    let q = client::query(&[("group", &gid)]);
    client::get_json(&format!("/project-invites{q}")).await
}

/// Accept or decline an invite (leaders of the invited group, not the project
/// owner); accepting adds the group as a collaborator.
pub async fn respond_invite(
    invite: ProjectInviteId,
    req: &RespondInviteRequest,
) -> Result<ProjectInviteDto, FrontendError> {
    client::post_json(&format!("/project-invites/{}/respond", invite.0), req).await
}

/// Withdraw a still-pending invite (owner-group leaders only).
pub async fn revoke_invite(invite: ProjectInviteId) -> Result<ProjectInviteDto, FrontendError> {
    client::post_empty(&format!("/project-invites/{}/revoke", invite.0)).await
}

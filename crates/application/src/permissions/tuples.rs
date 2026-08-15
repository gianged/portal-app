//! Write-side authorization: the relation tuples that back a state change.
//!
//! Every method maps a backend rejection to `Conflict(AuthzWriteDenied)` and a
//! backend fault to `Repository`, so a caller distinguishes "the graph refused
//! this" from "the graph is down". Writes are idempotent by design: the adapter
//! treats an existing tuple and a missing delete as already-converged, which is
//! what makes the repair queue safe to replay.

use std::sync::Arc;

use domain::{
    ids::{ChannelId, GroupId, ProjectId, ServiceAccountId, TicketId, UserId},
    model::{GroupRole, Membership, SystemRole},
    ports::authz_client::{AuthzClient, RelationTuple},
    repository::GroupRepository,
};

use crate::{
    error::Result,
    permissions::rebac::{
        COMPANY_OBJECT, REL_ASSIGNEE, REL_COLLABORATOR_GROUP, REL_COMPANY, REL_IT_GROUP,
        REL_MEMBER, REL_OWNER_GROUP, REL_PARENT_GROUP, REL_REQUESTER, ServiceAccountScope,
        USER_WILDCARD, company_role_relation, map_authz_write, obj_general_channel, obj_group,
        obj_group_channel, obj_project, obj_ticket, role_relation, subj_group,
        subj_service_account, subj_user,
    },
};

/// Writes the `ReBAC` tuples that grant access, mirroring each state change
/// into the authz graph. Held only by the five services that provision access
/// plus the repair path; a gate-only service never sees it.
pub struct AccessProvisioner {
    groups: Arc<dyn GroupRepository>,
    authz: Arc<dyn AuthzClient>,
}

impl AccessProvisioner {
    #[must_use]
    pub fn new(groups: Arc<dyn GroupRepository>, authz: Arc<dyn AuthzClient>) -> Self {
        Self { groups, authz }
    }

    /// Writes the authz tuple granting `member` their role in the group.
    pub async fn grant_group_membership(&self, member: &Membership) -> Result<()> {
        self.authz
            .write_tuple(
                &subj_user(member.user_id),
                role_relation(member.role),
                &obj_group(member.group_id),
            )
            .await
            .map_err(map_authz_write)
    }

    /// Deletes the authz tuple for `member`'s role in the group.
    pub async fn revoke_group_membership(&self, member: &Membership) -> Result<()> {
        self.authz
            .delete_tuple(
                &subj_user(member.user_id),
                role_relation(member.role),
                &obj_group(member.group_id),
            )
            .await
            .map_err(map_authz_write)
    }

    /// Reconciles the user's role tuples on `group` to `desired`: deletes every
    /// other role tuple, writes the desired one. All legs are idempotent.
    pub async fn sync_group_role(
        &self,
        user: UserId,
        group: GroupId,
        desired: Option<GroupRole>,
    ) -> Result<()> {
        for role in [GroupRole::Leader, GroupRole::SubLeader, GroupRole::Member] {
            if Some(role) == desired {
                continue;
            }
            self.authz
                .delete_tuple(&subj_user(user), role_relation(role), &obj_group(group))
                .await
                .map_err(map_authz_write)?;
        }
        if let Some(role) = desired {
            self.authz
                .write_tuple(&subj_user(user), role_relation(role), &obj_group(group))
                .await
                .map_err(map_authz_write)?;
        }
        Ok(())
    }

    /// Mirror a user's org-wide `SystemRole` into `company#hr` / `company#director`
    /// so the model's `... or director from company` viewer branches resolve.
    pub async fn grant_company_role(&self, user: UserId, role: SystemRole) -> Result<()> {
        self.authz
            .write_tuple(
                &subj_user(user),
                company_role_relation(role),
                COMPANY_OBJECT,
            )
            .await
            .map_err(map_authz_write)
    }

    /// Removes a user's org-wide `SystemRole` tuple from the company singleton.
    pub async fn revoke_company_role(&self, user: UserId, role: SystemRole) -> Result<()> {
        self.authz
            .delete_tuple(
                &subj_user(user),
                company_role_relation(role),
                COMPANY_OBJECT,
            )
            .await
            .map_err(map_authz_write)
    }

    /// Seed the `company#member` wildcard (`user:*`) at startup. Idempotent: the
    /// `AuthzClient` adapter treats an already-existing tuple as a no-op.
    pub async fn seed_company_member_wildcard(&self) -> Result<()> {
        self.authz
            .write_tuple(USER_WILDCARD, REL_MEMBER, COMPANY_OBJECT)
            .await
            .map_err(map_authz_write)
    }

    /// Tie a group to the company singleton (so org-wide branches resolve).
    pub async fn grant_group_created(&self, group: GroupId) -> Result<()> {
        self.authz
            .write_tuple(COMPANY_OBJECT, REL_COMPANY, &obj_group(group))
            .await
            .map_err(map_authz_write)
    }

    /// Removes a group's tie to the company singleton (archive teardown).
    pub async fn revoke_group_created(&self, group: GroupId) -> Result<()> {
        self.authz
            .delete_tuple(COMPANY_OBJECT, REL_COMPANY, &obj_group(group))
            .await
            .map_err(map_authz_write)
    }

    /// On group-channel creation: tie it to its parent group (drives
    /// `parent_member`) and the company singleton.
    pub async fn grant_group_channel_created(
        &self,
        group: GroupId,
        channel: ChannelId,
    ) -> Result<()> {
        let object = obj_group_channel(channel);
        let writes = [
            RelationTuple::new(subj_group(group), REL_PARENT_GROUP, object.clone()),
            RelationTuple::new(COMPANY_OBJECT, REL_COMPANY, object),
        ];
        self.authz
            .write_tuples(&writes, &[])
            .await
            .map_err(map_authz_write)
    }

    /// Removes a group channel's parent-group and company ties (archive teardown).
    pub async fn revoke_group_channel_created(
        &self,
        group: GroupId,
        channel: ChannelId,
    ) -> Result<()> {
        let object = obj_group_channel(channel);
        let deletes = [
            RelationTuple::new(subj_group(group), REL_PARENT_GROUP, object.clone()),
            RelationTuple::new(COMPANY_OBJECT, REL_COMPANY, object),
        ];
        self.authz
            .write_tuples(&[], &deletes)
            .await
            .map_err(map_authz_write)
    }

    /// Tie the general channel to the company singleton; its viewer is
    /// `member from company`, i.e. every user.
    pub async fn grant_general_channel_company(&self, channel: ChannelId) -> Result<()> {
        self.authz
            .write_tuple(COMPANY_OBJECT, REL_COMPANY, &obj_general_channel(channel))
            .await
            .map_err(map_authz_write)
    }

    /// On project creation: tie it to its owner group and the company singleton,
    /// atomically so a half-written project can't exist.
    pub async fn grant_project_created(
        &self,
        owner_group: GroupId,
        project: ProjectId,
    ) -> Result<()> {
        let object = obj_project(project);
        let writes = [
            RelationTuple::new(subj_group(owner_group), REL_OWNER_GROUP, object.clone()),
            RelationTuple::new(COMPANY_OBJECT, REL_COMPANY, object),
        ];
        self.authz
            .write_tuples(&writes, &[])
            .await
            .map_err(map_authz_write)
    }

    /// Writes the authz tuple making `group` a collaborator on `project`.
    pub async fn grant_project_collaborator(
        &self,
        group: GroupId,
        project: ProjectId,
    ) -> Result<()> {
        self.authz
            .write_tuple(
                &subj_group(group),
                REL_COLLABORATOR_GROUP,
                &obj_project(project),
            )
            .await
            .map_err(map_authz_write)
    }

    /// Deletes the authz tuple making `group` a collaborator on `project`.
    pub async fn revoke_project_collaborator(
        &self,
        group: GroupId,
        project: ProjectId,
    ) -> Result<()> {
        self.authz
            .delete_tuple(
                &subj_group(group),
                REL_COLLABORATOR_GROUP,
                &obj_project(project),
            )
            .await
            .map_err(map_authz_write)
    }

    /// On ticket creation: writes the requester, IT group, and company-singleton
    /// tuples that drive the ticket viewer. The IT group is resolved here.
    ///
    /// # Errors
    /// Returns `Conflict` if the authz backend rejects the write, or a
    /// repository error.
    pub async fn grant_ticket_created(&self, requester: UserId, ticket: TicketId) -> Result<()> {
        let object = obj_ticket(ticket);
        let mut writes = vec![
            RelationTuple::new(subj_user(requester), REL_REQUESTER, object.clone()),
            RelationTuple::new(COMPANY_OBJECT, REL_COMPANY, object.clone()),
        ];
        // unprovisioned IT group only defers the IT-member branch, not requester/director
        if let Some(it_group) = self.groups.find_it_group().await? {
            writes.push(RelationTuple::new(
                subj_group(it_group.id),
                REL_IT_GROUP,
                object,
            ));
        }
        self.authz
            .write_tuples(&writes, &[])
            .await
            .map_err(map_authz_write)
    }

    /// Writes the authz tuple assigning `ticket` to `assignee`.
    pub async fn grant_ticket_assignee(&self, assignee: UserId, ticket: TicketId) -> Result<()> {
        self.authz
            .write_tuple(&subj_user(assignee), REL_ASSIGNEE, &obj_ticket(ticket))
            .await
            .map_err(map_authz_write)
    }

    /// Grants the given read scopes to a service account, atomically.
    pub async fn grant_service_account_scopes(
        &self,
        account: ServiceAccountId,
        scopes: &[ServiceAccountScope],
    ) -> Result<()> {
        let subject = subj_service_account(account);
        let writes: Vec<RelationTuple> = scopes
            .iter()
            .map(|s| RelationTuple::new(subject.clone(), s.relation(), COMPANY_OBJECT))
            .collect();
        self.authz
            .write_tuples(&writes, &[])
            .await
            .map_err(map_authz_write)
    }

    /// Best-effort cleanup of every scope tuple on revocation. Correctness does
    /// not depend on it (revoked keys no longer authenticate), so a missing
    /// tuple is ignored: the single-tuple delete path is idempotent.
    pub async fn revoke_service_account_scopes(&self, account: ServiceAccountId) {
        let subject = subj_service_account(account);
        for scope in ServiceAccountScope::ALL {
            if let Err(e) = self
                .authz
                .delete_tuple(&subject, scope.relation(), COMPANY_OBJECT)
                .await
            {
                tracing::warn!(error = %e, scope = scope.relation(), "service account scope cleanup failed");
            }
        }
    }
}

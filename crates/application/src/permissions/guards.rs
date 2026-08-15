//! Read-side authorization: resolves an actor through the user/group
//! repositories and answers "may they?".
//!
//! Role checks (`require_hr`, `require_group_leader`, ...) read the org graph
//! straight from Postgres. Resource reads (`require_can_view_*`) go through the
//! `OpenFGA` `viewer` relation, which unions `director from company`, so a
//! Director reads everything except direct messages (invariant 7).
//!
//! Nothing here writes a tuple; provisioning lives in
//! [`AccessProvisioner`](super::AccessProvisioner).

use std::{collections::HashSet, sync::Arc};

use domain::{
    ids::{GroupId, ProjectId, ServiceAccountId, TicketId, UserId},
    model::{Channel, GroupRole, SystemRole, User, UserStatus},
    ports::authz_client::AuthzClient,
    repository::{GroupRepository, UserRepository},
};

use crate::{
    error::{Error, Result},
    permissions::rebac::{
        COMPANY_OBJECT, REL_CAN_ASSIGN_REQUEST, REL_VIEWER, ServiceAccountScope, obj_group_channel,
        obj_project, obj_ticket, subj_service_account,
    },
};

/// Authorization gate over the org graph. Injected into every service that
/// needs to answer a permission question; the 15 services that only gate take
/// this and nothing else.
pub struct Permissions {
    users: Arc<dyn UserRepository>,
    groups: Arc<dyn GroupRepository>,
    authz: Arc<dyn AuthzClient>,
}

impl Permissions {
    #[must_use]
    pub fn new(
        users: Arc<dyn UserRepository>,
        groups: Arc<dyn GroupRepository>,
        authz: Arc<dyn AuthzClient>,
    ) -> Self {
        Self {
            users,
            groups,
            authz,
        }
    }

    async fn load_user(&self, actor: UserId) -> Result<User> {
        self.users
            .find_by_id(actor)
            .await?
            .ok_or(Error::NotFound("user"))
    }

    /// Loads the actor and verifies they are `Active`. Use to gate any write.
    pub async fn require_active(&self, actor: UserId) -> Result<User> {
        let user = self.load_user(actor).await?;
        if user.status == UserStatus::Active {
            Ok(user)
        } else {
            Err(Error::Forbidden)
        }
    }

    /// Reports whether the actor holds the org-wide `Director` system role.
    pub async fn is_director(&self, actor: UserId) -> Result<bool> {
        let user = self.load_user(actor).await?;
        Ok(matches!(user.system_role, Some(SystemRole::Director)))
    }

    /// Reports whether the actor holds the org-wide `Hr` system role.
    pub async fn is_hr(&self, actor: UserId) -> Result<bool> {
        let user = self.load_user(actor).await?;
        Ok(matches!(user.system_role, Some(SystemRole::Hr)))
    }

    /// Reports whether the given user's status is `Active`.
    pub async fn is_user_active(&self, user_id: UserId) -> Result<bool> {
        let user = self.load_user(user_id).await?;
        Ok(user.status == UserStatus::Active)
    }

    /// Verifies the actor is active and holds the org-wide `Hr` system role.
    pub async fn require_hr(&self, actor: UserId) -> Result<()> {
        let user = self.require_active(actor).await?;
        if matches!(user.system_role, Some(SystemRole::Hr)) {
            Ok(())
        } else {
            Err(Error::Forbidden)
        }
    }

    /// Verifies the actor is active and holds the org-wide `Director` system role.
    pub async fn require_director(&self, actor: UserId) -> Result<()> {
        let user = self.require_active(actor).await?;
        if matches!(user.system_role, Some(SystemRole::Director)) {
            Ok(())
        } else {
            Err(Error::Forbidden)
        }
    }

    /// Verifies the actor is active and holds an org-wide system role (Director or
    /// HR), the admin tier that may read the audit log.
    pub async fn require_admin(&self, actor: UserId) -> Result<()> {
        let user = self.require_active(actor).await?;
        if user.system_role.is_some() {
            Ok(())
        } else {
            Err(Error::Forbidden)
        }
    }

    /// Returns the actor's role in `group` only if their membership is active.
    pub async fn group_role(&self, actor: UserId, group: GroupId) -> Result<Option<GroupRole>> {
        let Some(membership) = self.groups.find_membership(group, actor).await? else {
            return Ok(None);
        };
        if membership.is_active() {
            Ok(Some(membership.role))
        } else {
            Ok(None)
        }
    }

    /// Verifies the actor is the active leader of `group`.
    pub async fn require_group_leader(&self, actor: UserId, group: GroupId) -> Result<()> {
        match self.group_role(actor, group).await? {
            Some(GroupRole::Leader) => Ok(()),
            _ => Err(Error::Forbidden),
        }
    }

    /// Verifies the actor is the active leader or sub-leader of `group`.
    pub async fn require_group_leader_or_sub(&self, actor: UserId, group: GroupId) -> Result<()> {
        match self.group_role(actor, group).await? {
            Some(GroupRole::Leader | GroupRole::SubLeader) => Ok(()),
            _ => Err(Error::Forbidden),
        }
    }

    /// Reports whether the actor is the active leader of at least one group the
    /// `member` actively belongs to. Backs leader review/approval of a member's
    /// attendance records (daily reports, leave, overtime, flex).
    pub async fn is_leader_of_member(&self, actor: UserId, member: UserId) -> Result<bool> {
        let member_groups = self.groups.list_active_memberships_for_user(member).await?;
        if member_groups.is_empty() {
            return Ok(false);
        }
        let led: HashSet<GroupId> = self
            .groups
            .list_active_memberships_for_user(actor)
            .await?
            .into_iter()
            .filter(|m| m.role == GroupRole::Leader)
            .map(|m| m.group_id)
            .collect();
        Ok(member_groups.iter().any(|m| led.contains(&m.group_id)))
    }

    /// Verifies the actor is active and the leader of at least one of `member`'s groups.
    pub async fn require_leader_of_member(&self, actor: UserId, member: UserId) -> Result<()> {
        self.require_active(actor).await?;
        if self.is_leader_of_member(actor, member).await? {
            Ok(())
        } else {
            Err(Error::Forbidden)
        }
    }

    /// Verifies the actor holds any active role in `group`.
    pub async fn require_group_member(&self, actor: UserId, group: GroupId) -> Result<()> {
        match self.group_role(actor, group).await? {
            Some(_) => Ok(()),
            None => Err(Error::Forbidden),
        }
    }

    /// Reports whether the actor holds any active role in the IT group.
    pub async fn is_it_member(&self, actor: UserId) -> Result<bool> {
        let Some(it_group) = self.groups.find_it_group().await? else {
            return Ok(false);
        };
        Ok(self.group_role(actor, it_group.id).await?.is_some())
    }

    /// Verifies the actor holds an active role in the IT group.
    pub async fn require_it_member(&self, actor: UserId) -> Result<()> {
        if self.is_it_member(actor).await? {
            Ok(())
        } else {
            Err(Error::Forbidden)
        }
    }

    /// Run an `OpenFGA` check and map a negative result to `Forbidden`. Shared by
    /// the resource read gates below.
    async fn require_relation(&self, actor: UserId, relation: &str, object: &str) -> Result<()> {
        if self.authz.check(actor, relation, object).await? {
            Ok(())
        } else {
            Err(Error::Forbidden)
        }
    }

    /// Reports whether the actor has the `viewer` relation on `project`.
    pub async fn can_view_project(&self, actor: UserId, project: ProjectId) -> Result<bool> {
        Ok(self
            .authz
            .check(actor, REL_VIEWER, &obj_project(project))
            .await?)
    }

    /// Verifies the actor can view `project`.
    pub async fn require_can_view_project(&self, actor: UserId, project: ProjectId) -> Result<()> {
        if self.can_view_project(actor, project).await? {
            Ok(())
        } else {
            Err(Error::Forbidden)
        }
    }

    /// Verifies the actor can assign requests within `project`.
    pub async fn require_can_assign_request(
        &self,
        actor: UserId,
        project: ProjectId,
    ) -> Result<()> {
        self.require_relation(actor, REL_CAN_ASSIGN_REQUEST, &obj_project(project))
            .await
    }

    /// Verifies the actor can view `ticket`.
    pub async fn require_can_view_ticket(&self, actor: UserId, ticket: TicketId) -> Result<()> {
        self.require_relation(actor, REL_VIEWER, &obj_ticket(ticket))
            .await
    }

    /// Verifies the actor can read `channel`: group channels resolve through the
    /// authz `viewer` relation, the general channel requires an active user, and
    /// direct channels are restricted to their two participants.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor cannot view the channel, `NotFound` if
    /// the actor does not exist (general channel path), or a repository error.
    pub async fn require_can_view_channel(&self, actor: UserId, channel: &Channel) -> Result<()> {
        match channel {
            // Group reads go through OpenFGA so Directors can read any group's chat.
            Channel::Group(c) => {
                self.require_relation(actor, REL_VIEWER, &obj_group_channel(c.id))
                    .await
            }
            Channel::General(_) => {
                self.require_active(actor).await?;
                Ok(())
            }
            // participant-only by identity: no OpenFGA branch, no Director backdoor
            Channel::Direct(c) => {
                if actor == c.user_low_id || actor == c.user_high_id {
                    Ok(())
                } else {
                    Err(Error::Forbidden)
                }
            }
        }
    }

    /// Verifies the actor may post in `channel`: group members may post in their
    /// group channel, `Hr` may post in the general channel, and direct channels
    /// are restricted to their two participants.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor may not post in the channel, `NotFound`
    /// if the actor does not exist (general channel path), or a repository
    /// error.
    pub async fn require_can_post_in_channel(
        &self,
        actor: UserId,
        channel: &Channel,
    ) -> Result<()> {
        match channel {
            Channel::Group(c) => self.require_group_member(actor, c.group_id).await,
            Channel::General(_) => self.require_hr(actor).await,
            Channel::Direct(c) => {
                if actor == c.user_low_id || actor == c.user_high_id {
                    Ok(())
                } else {
                    Err(Error::Forbidden)
                }
            }
        }
    }

    /// Verifies the actor may post an announcement in `channel`: group leaders or
    /// sub-leaders for their group channel, `Hr` for the general channel; direct
    /// channels never permit announcements.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor may not announce in the channel,
    /// `NotFound` if the actor does not exist (general channel path), or a
    /// repository error.
    pub async fn require_can_announce_in_channel(
        &self,
        actor: UserId,
        channel: &Channel,
    ) -> Result<()> {
        match channel {
            Channel::Group(c) => self.require_group_leader_or_sub(actor, c.group_id).await,
            Channel::General(_) => self.require_hr(actor).await,
            Channel::Direct(_) => Err(Error::Forbidden),
        }
    }

    /// Group-channel leaders can delete any message in their channel at any
    /// time. Other channels have no moderator beyond the sender.
    pub async fn is_channel_moderator(&self, actor: UserId, channel: &Channel) -> Result<bool> {
        match channel {
            Channel::Group(c) => Ok(matches!(
                self.group_role(actor, c.group_id).await?,
                Some(GroupRole::Leader)
            )),
            Channel::General(_) | Channel::Direct(_) => Ok(false),
        }
    }

    /// Verifies the service account holds `scope` on the company singleton.
    ///
    /// # Errors
    /// Returns `Forbidden` when the scope was not granted, or a repository
    /// error.
    pub async fn require_service_account_scope(
        &self,
        account: ServiceAccountId,
        scope: ServiceAccountScope,
    ) -> Result<()> {
        if self
            .authz
            .check_subject(
                &subj_service_account(account),
                scope.relation(),
                COMPANY_OBJECT,
            )
            .await?
        {
            Ok(())
        } else {
            Err(Error::Forbidden)
        }
    }
}

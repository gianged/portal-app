use std::sync::Arc;

use domain::{
    ids::{ChannelId, MessageId, UserId},
    model::{Announcement, Message},
    repository::{AnnouncementRepository, ChannelRepository, MessageRepository},
};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    commands::chat::PostAnnouncementCommand,
    error::{Error, Result},
    events::{DomainEvent, EventBus},
    permissions::Permissions,
};

/// Cap on the announcement rail; the partition only grows over company lifetime.
const LIST_MAX: u32 = 200;

/// The announcement rail: leader or sub-leader posts to a group channel, HR to
/// the general channel. Immutable after a 15-minute grace period, so edits and
/// deletes are gated on the post time, not only the actor.
pub struct AnnouncementService {
    channels: Arc<dyn ChannelRepository>,
    messages: Arc<dyn MessageRepository>,
    announcements: Arc<dyn AnnouncementRepository>,
    perms: Arc<Permissions>,
    events: Arc<EventBus>,
}

impl AnnouncementService {
    #[must_use]
    pub fn new(
        channels: Arc<dyn ChannelRepository>,
        messages: Arc<dyn MessageRepository>,
        announcements: Arc<dyn AnnouncementRepository>,
        perms: Arc<Permissions>,
        events: Arc<EventBus>,
    ) -> Self {
        Self {
            channels,
            messages,
            announcements,
            perms,
            events,
        }
    }

    /// Posts an announcement to a channel the actor may announce in.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor is not active or cannot announce in the
    /// channel, `NotFound` if the channel does not exist, or a repository error.
    #[tracing::instrument(skip_all, fields(actor = ?actor))]
    pub async fn post(&self, actor: UserId, cmd: PostAnnouncementCommand) -> Result<Announcement> {
        self.perms.require_active(actor).await?;
        let channel = self
            .channels
            .find_channel(cmd.channel_id)
            .await?
            .ok_or(Error::NotFound("channel"))?;
        self.perms
            .require_can_announce_in_channel(actor, &channel)
            .await?;

        let now = OffsetDateTime::now_utc();
        let id = MessageId(Uuid::now_v7());

        let message = Message {
            id,
            channel_id: cmd.channel_id,
            sender_user_id: actor,
            body: cmd.body.clone(),
            mentions: Vec::new(),
            attachment_keys: Vec::new(),
            is_announcement: true,
            edited_at: None,
            deleted_at: None,
        };
        let announcement = Announcement {
            id,
            channel_id: cmd.channel_id,
            sender_user_id: actor,
            body: cmd.body,
            edited_at: None,
            created_at: now,
        };

        // One atomic write: rail row + timeline copy cannot diverge.
        self.announcements
            .save_announcement_with_message(&announcement, &message)
            .await?;
        self.events
            .emit(DomainEvent::AnnouncementPosted {
                announcement_id: id,
                channel_id: cmd.channel_id,
                sender: actor,
                at: now,
                after: announcement.clone(),
            })
            .await;
        Ok(announcement)
    }

    /// Edits an announcement the actor authored, within the edit grace period.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor is not active or is not the author,
    /// `NotFound` if the announcement does not exist, `Transition` if the edit
    /// grace period has elapsed, or a repository error.
    #[tracing::instrument(skip_all, fields(actor = ?actor, channel_id = ?channel_id, announcement_id = ?announcement_id))]
    pub async fn edit(
        &self,
        actor: UserId,
        channel_id: ChannelId,
        announcement_id: MessageId,
        body: String,
    ) -> Result<Announcement> {
        self.perms.require_active(actor).await?;
        let mut announcement = self
            .announcements
            .find_announcement(channel_id, announcement_id)
            .await?
            .ok_or(Error::NotFound("announcement"))?;
        if announcement.sender_user_id != actor {
            return Err(Error::Forbidden);
        }
        let now = OffsetDateTime::now_utc();
        announcement.edit(body, now)?;
        // missing timeline row (earlier partial write) rebuilt from rail
        let message = match self
            .messages
            .find_message(channel_id, announcement_id)
            .await?
        {
            Some(mut m) => {
                m.edit(announcement.body.clone(), now);
                m
            }
            None => Message {
                id: announcement_id,
                channel_id,
                sender_user_id: announcement.sender_user_id,
                body: announcement.body.clone(),
                mentions: Vec::new(),
                attachment_keys: Vec::new(),
                is_announcement: true,
                edited_at: announcement.edited_at,
                deleted_at: None,
            },
        };
        self.announcements
            .save_announcement_with_message(&announcement, &message)
            .await?;
        self.events
            .emit(DomainEvent::AnnouncementEdited {
                announcement_id,
                channel_id,
                actor,
                at: now,
                after: announcement.clone(),
            })
            .await;
        Ok(announcement)
    }

    /// Deletes an announcement. The author may delete it within the edit grace
    /// period; HR may delete it at any time as moderation.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor is not active, is not the author within
    /// the grace period, and is not HR, `NotFound` if the announcement does not
    /// exist, or a repository error.
    #[tracing::instrument(skip_all, fields(actor = ?actor, channel_id = ?channel_id, announcement_id = ?announcement_id))]
    pub async fn delete(
        &self,
        actor: UserId,
        channel_id: ChannelId,
        announcement_id: MessageId,
    ) -> Result<()> {
        self.perms.require_active(actor).await?;
        let announcement = self
            .announcements
            .find_announcement(channel_id, announcement_id)
            .await?
            .ok_or(Error::NotFound("announcement"))?;
        let now = OffsetDateTime::now_utc();
        let author_within_grace =
            announcement.sender_user_id == actor && announcement.within_edit_grace(now);
        if !author_within_grace && !self.perms.is_hr(actor).await? {
            return Err(Error::Forbidden);
        }
        self.announcements
            .delete_announcement_with_message(channel_id, announcement_id)
            .await?;
        self.events
            .emit(DomainEvent::AnnouncementDeleted {
                announcement_id,
                channel_id,
                actor,
                at: now,
            })
            .await;
        Ok(())
    }

    /// Lists announcements in a channel the actor may view.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor is not active or cannot view the channel,
    /// `NotFound` if the channel does not exist, or a repository error.
    #[tracing::instrument(skip_all, fields(actor = ?actor, channel_id = ?channel_id))]
    pub async fn list_for_channel(
        &self,
        actor: UserId,
        channel_id: ChannelId,
    ) -> Result<Vec<Announcement>> {
        self.perms.require_active(actor).await?;
        let channel = self
            .channels
            .find_channel(channel_id)
            .await?
            .ok_or(Error::NotFound("channel"))?;
        self.perms.require_can_view_channel(actor, &channel).await?;
        Ok(self
            .announcements
            .list_announcements(channel_id, LIST_MAX)
            .await?)
    }
}

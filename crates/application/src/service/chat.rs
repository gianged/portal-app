mod ingest;

use std::sync::Arc;

use domain::{
    ids::{ChannelId, ChatAttachmentId, MessageId, UserId},
    model::{
        Channel, ChannelKind, ChannelMembership, ChatAttachment, DirectChannel, Message, UserStatus,
    },
    ports::file_storage::FileStorage,
    repository::{ChannelRepository, ChatAttachmentRepository, MessageRepository, UserRepository},
};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    commands::chat::{AddChatAttachmentCommand, PostMessageCommand},
    error::{ConflictCode, Error, Result},
    events::{DomainEvent, EventBus},
    permissions::Permissions,
};

pub use ingest::{ChatIngest, ChatIngestConfig};

/// Senders may edit or delete their own messages within this window after
/// posting. Channel moderators bypass it for deletion, never for edits.
const SENDER_GRACE_WINDOW: Duration = Duration::minutes(15);

/// Max attachments per message; mirrors
/// `shared::validation::common::ATTACHMENT_KEYS_MAX` (cannot import it).
const MAX_MESSAGE_ATTACHMENTS: usize = 10;

/// A channel-list row enriched with its latest-activity timestamp and an unread
/// flag (latest message newer than the member's `last_read_at`).
#[derive(Debug, Clone)]
pub struct ChannelOverview {
    pub membership: ChannelMembership,
    pub last_message_at: Option<OffsetDateTime>,
    pub unread: bool,
}

/// Recover the creation timestamp embedded in a `UUIDv7` ID. Used for the
/// sender grace window since `Message` doesn't store `created_at`; the time is
/// implicit in the id. Ids are store-sourced, so a non-v7 row falls back to
/// the epoch (grace window treated as long expired) instead of panicking.
fn uuid_v7_created_at(id: Uuid) -> OffsetDateTime {
    id.get_timestamp()
        .and_then(|ts| {
            let (secs, nanos) = ts.to_unix();
            let total_nanos = i128::from(secs) * 1_000_000_000 + i128::from(nanos);
            OffsetDateTime::from_unix_timestamp_nanos(total_nanos).ok()
        })
        .unwrap_or(OffsetDateTime::UNIX_EPOCH)
}

/// Chat reads and the non-buffered writes: channel listing, history paging,
/// message edit/delete, and attachment presigning. The hot send path does not
/// live here - the WebSocket enqueues into `ChatIngest`, which batches into
/// Scylla. Direct channels are participant-only, with no Director branch.
pub struct ChatService {
    channels: Arc<dyn ChannelRepository>,
    messages: Arc<dyn MessageRepository>,
    users: Arc<dyn UserRepository>,
    attachments: Arc<dyn ChatAttachmentRepository>,
    storage: Arc<dyn FileStorage>,
    perms: Arc<Permissions>,
    events: Arc<EventBus>,
}

impl ChatService {
    #[must_use]
    pub fn new(
        channels: Arc<dyn ChannelRepository>,
        messages: Arc<dyn MessageRepository>,
        users: Arc<dyn UserRepository>,
        attachments: Arc<dyn ChatAttachmentRepository>,
        storage: Arc<dyn FileStorage>,
        perms: Arc<Permissions>,
        events: Arc<EventBus>,
    ) -> Self {
        Self {
            channels,
            messages,
            users,
            attachments,
            storage,
            perms,
            events,
        }
    }

    /// Looks up a channel by id, returning `None` if it does not exist.
    ///
    /// # Errors
    /// Returns a repository error.
    #[tracing::instrument(skip_all, fields(id = ?id))]
    pub async fn find_channel(&self, id: ChannelId) -> Result<Option<Channel>> {
        Ok(self.channels.find_channel(id).await?)
    }

    /// Idempotent: returns an existing direct channel between the two users if
    /// one exists, otherwise creates one. The pair is canonicalised by
    /// `DirectChannel::new` so order doesn't matter.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor is not active, `Validation` if the actor
    /// targets themselves, `NotFound` if the other user does not exist, `Conflict`
    /// if the recipient is not active, or a repository error.
    #[tracing::instrument(skip_all, fields(actor = ?actor, other_user = ?other_user))]
    pub async fn open_direct_channel(&self, actor: UserId, other_user: UserId) -> Result<Channel> {
        self.perms.require_active(actor).await?;
        if actor == other_user {
            return Err(Error::Validation("cannot_dm_self".into()));
        }
        let other = self
            .users
            .find_by_id(other_user)
            .await?
            .ok_or(Error::NotFound("user"))?;
        if other.status != UserStatus::Active {
            return Err(Error::Conflict(ConflictCode::RecipientNotActive));
        }

        if let Some(existing) = self.channels.find_direct_channel(actor, other_user).await? {
            // Heal a half-built channel: subscribe is an idempotent upsert.
            self.channels
                .subscribe_member(actor, existing.id(), ChannelKind::Direct)
                .await?;
            self.channels
                .subscribe_member(other_user, existing.id(), ChannelKind::Direct)
                .await?;
            return Ok(existing);
        }

        let now = OffsetDateTime::now_utc();
        let id = ChannelId(Uuid::now_v7());
        let direct = DirectChannel::new(id, actor, other_user, now);
        let channel = Channel::Direct(direct);
        self.channels.save_channel(&channel).await?;
        // read access by identity, not OpenFGA; no participant tuple, no Director backdoor
        self.channels
            .subscribe_member(actor, id, ChannelKind::Direct)
            .await?;
        self.channels
            .subscribe_member(other_user, id, ChannelKind::Direct)
            .await?;
        Ok(channel)
    }

    /// Lists the channels the actor is subscribed to.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor is not active, or a repository error.
    #[tracing::instrument(skip_all, fields(actor = ?actor))]
    pub async fn list_channels(&self, actor: UserId) -> Result<Vec<ChannelMembership>> {
        self.perms.require_active(actor).await?;
        Ok(self.channels.list_channels_for_user(actor).await?)
    }

    /// Channel list with per-channel unread state and last-activity time. Reads
    /// the single latest message per channel (`list_messages(_, None, 1)`); an
    /// N-read pass that is acceptable at this scale.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor is not active, or a repository error.
    #[tracing::instrument(skip_all, fields(actor = ?actor))]
    pub async fn channel_overviews(&self, actor: UserId) -> Result<Vec<ChannelOverview>> {
        let memberships = self.list_channels(actor).await?;
        let mut out = Vec::with_capacity(memberships.len());
        for membership in memberships {
            let latest = self
                .messages
                .list_messages(membership.channel_id, None, 1)
                .await?
                .into_iter()
                .next();
            let last_message_at = latest.as_ref().map(|m| uuid_v7_created_at(m.id.0));
            let unread = match (last_message_at, membership.last_read_at) {
                (Some(at), Some(read)) => at > read,
                (Some(_), None) => true,
                (None, _) => false,
            };
            out.push(ChannelOverview {
                membership,
                last_message_at,
                unread,
            });
        }
        Ok(out)
    }

    /// Lists messages in a channel the actor may view, newest first.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor is not active or cannot view the channel,
    /// `NotFound` if the channel does not exist, or a repository error.
    #[tracing::instrument(skip_all, fields(actor = ?actor, channel_id = ?channel_id, limit = ?limit))]
    pub async fn list_messages(
        &self,
        actor: UserId,
        channel_id: ChannelId,
        before: Option<MessageId>,
        limit: u32,
    ) -> Result<Vec<Message>> {
        self.perms.require_active(actor).await?;
        let channel = self
            .channels
            .find_channel(channel_id)
            .await?
            .ok_or(Error::NotFound("channel"))?;
        self.perms.require_can_view_channel(actor, &channel).await?;
        Ok(self
            .messages
            .list_messages(channel_id, before, limit)
            .await?)
    }

    /// Validates a post and builds the `Message`, without persisting or emitting.
    /// Shared by `post_message` and the write-behind `ChatIngest` buffer so the
    /// permission and attachment-ownership checks live in exactly one place.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor is not active or cannot post in the
    /// channel, `NotFound` if the channel does not exist, `Validation` if the
    /// attachments exceed the cap or are not owned by the actor in this channel,
    /// or a repository error.
    async fn prepare_message(&self, actor: UserId, cmd: PostMessageCommand) -> Result<Message> {
        self.perms.require_active(actor).await?;
        let channel = self
            .channels
            .find_channel(cmd.channel_id)
            .await?
            .ok_or(Error::NotFound("channel"))?;
        self.perms
            .require_can_post_in_channel(actor, &channel)
            .await?;
        // Keys trusted only if the actor uploaded them to this channel.
        if !cmd.attachment_keys.is_empty() {
            if cmd.attachment_keys.len() > MAX_MESSAGE_ATTACHMENTS {
                return Err(Error::Validation("too_many_attachments".into()));
            }
            let known = self.attachments.find_by_keys(&cmd.attachment_keys).await?;
            for key in &cmd.attachment_keys {
                let valid = known.iter().any(|a| {
                    a.storage_key == *key
                        && a.channel_id == cmd.channel_id
                        && a.uploaded_by_user_id == actor
                });
                if !valid {
                    return Err(Error::Validation("unknown_attachment".into()));
                }
            }
        }

        Ok(Message {
            id: MessageId(Uuid::now_v7()),
            channel_id: cmd.channel_id,
            sender_user_id: actor,
            body: cmd.body,
            mentions: cmd.mentions,
            attachment_keys: cmd.attachment_keys,
            is_announcement: false,
            edited_at: None,
            deleted_at: None,
        })
    }

    /// Posts a message to a channel the actor may post in.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor is not active or cannot post in the
    /// channel, `NotFound` if the channel does not exist, `Validation` if the
    /// attachments exceed the cap or are not owned by the actor in this channel,
    /// a repository error.
    #[tracing::instrument(skip_all, fields(actor = ?actor))]
    pub async fn post_message(&self, actor: UserId, cmd: PostMessageCommand) -> Result<Message> {
        let message = self.prepare_message(actor, cmd).await?;
        self.messages.save_message(&message).await?;
        self.events
            .emit(DomainEvent::MessagePosted {
                message_id: message.id,
                channel_id: message.channel_id,
                sender: message.sender_user_id,
                mentions: message.mentions.clone(),
                at: uuid_v7_created_at(message.id.0),
                after: message.clone(),
            })
            .await;
        Ok(message)
    }

    /// Stores a chat upload and its metadata for a channel the actor may post
    /// in; the returned attachment's `storage_key` goes into a later
    /// `post_message`'s `attachment_keys`.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor is not active or cannot post in the
    /// channel, `NotFound` if the channel does not exist, `Validation` for an
    /// oversized payload, or a repository/storage error.
    #[tracing::instrument(skip_all, fields(actor = ?actor, channel_id = ?channel_id))]
    pub async fn add_attachment(
        &self,
        actor: UserId,
        channel_id: ChannelId,
        cmd: AddChatAttachmentCommand,
    ) -> Result<ChatAttachment> {
        self.perms.require_active(actor).await?;
        let channel = self
            .channels
            .find_channel(channel_id)
            .await?
            .ok_or(Error::NotFound("channel"))?;
        self.perms
            .require_can_post_in_channel(actor, &channel)
            .await?;

        let now = OffsetDateTime::now_utc();
        let id = ChatAttachmentId(Uuid::now_v7());
        let storage_key = format!(
            "chat-attachments/{}/{}/{}",
            channel_id.0, id.0, cmd.filename
        );
        let size_bytes = u64::try_from(cmd.bytes.len())
            .map_err(|_| Error::Validation("attachment_too_large".into()))?;
        self.storage
            .put(&storage_key, &cmd.content_type, cmd.bytes)
            .await?;
        let attachment = ChatAttachment {
            id,
            channel_id,
            uploaded_by_user_id: actor,
            filename: cmd.filename,
            content_type: cmd.content_type,
            size_bytes,
            storage_key,
            created_at: now,
        };
        if let Err(e) = self.attachments.save(&attachment).await {
            // Best-effort cleanup; sweep_orphan_uploads is the backstop.
            if let Err(del) = self.storage.delete(&attachment.storage_key).await {
                tracing::warn!(key = %attachment.storage_key, error = %del,
                    "orphan attachment cleanup failed");
            }
            return Err(e.into());
        }
        Ok(attachment)
    }

    /// Metadata for a set of attachment keys, for message rendering. No extra
    /// authz: callers already passed the channel view gate to obtain the
    /// messages carrying these keys.
    ///
    /// # Errors
    /// Returns a repository error.
    #[tracing::instrument(skip_all)]
    pub async fn attachments_by_keys(&self, keys: &[String]) -> Result<Vec<ChatAttachment>> {
        Ok(self.attachments.find_by_keys(keys).await?)
    }

    /// Deletes a message. The sender may delete within the grace window;
    /// channel moderators may delete at any time.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor is not active or is neither the sender
    /// within the grace window nor a channel moderator, `NotFound` if the channel
    /// or message does not exist, or a repository error.
    #[tracing::instrument(skip_all, fields(actor = ?actor, channel_id = ?channel_id, message_id = ?message_id))]
    pub async fn delete_message(
        &self,
        actor: UserId,
        channel_id: ChannelId,
        message_id: MessageId,
    ) -> Result<()> {
        self.perms.require_active(actor).await?;
        let channel = self
            .channels
            .find_channel(channel_id)
            .await?
            .ok_or(Error::NotFound("channel"))?;

        let mut message = self
            .messages
            .find_message(channel_id, message_id)
            .await?
            .ok_or(Error::NotFound("message"))?;
        if message.is_deleted() {
            return Ok(());
        }

        let now = OffsetDateTime::now_utc();
        let is_sender = message.sender_user_id == actor;
        let within_grace = now - uuid_v7_created_at(message.id.0) <= SENDER_GRACE_WINDOW;
        let is_moderator = self.perms.is_channel_moderator(actor, &channel).await?;

        if !((is_sender && within_grace) || is_moderator) {
            return Err(Error::Forbidden);
        }

        message.delete(now);
        self.messages.save_message(&message).await?;
        self.events
            .emit(DomainEvent::MessageDeleted {
                message_id,
                channel_id,
                actor,
                at: now,
            })
            .await;
        Ok(())
    }

    /// Edit a regular message. Sender-only (moderators delete, they don't
    /// rewrite others' words) and only within the post grace window. Announcements
    /// have their own edit path and are rejected here.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor is not active or is not the sender within
    /// the grace window, `NotFound` if the message does not exist, `Conflict` if
    /// the message is deleted or is an announcement, a repository error.
    #[tracing::instrument(skip_all, fields(actor = ?actor, channel_id = ?channel_id, message_id = ?message_id))]
    pub async fn edit_message(
        &self,
        actor: UserId,
        channel_id: ChannelId,
        message_id: MessageId,
        body: String,
    ) -> Result<Message> {
        self.perms.require_active(actor).await?;
        let mut message = self
            .messages
            .find_message(channel_id, message_id)
            .await?
            .ok_or(Error::NotFound("message"))?;
        if message.is_deleted() {
            return Err(Error::Conflict(ConflictCode::MessageDeleted));
        }
        if message.is_announcement {
            return Err(Error::Conflict(ConflictCode::CannotEditAnnouncement));
        }

        let now = OffsetDateTime::now_utc();
        let within_grace = now - uuid_v7_created_at(message.id.0) <= SENDER_GRACE_WINDOW;
        if message.sender_user_id != actor || !within_grace {
            return Err(Error::Forbidden);
        }

        message.edit(body, now);
        self.messages.save_message(&message).await?;
        self.events
            .emit(DomainEvent::MessageEdited {
                message_id,
                channel_id,
                actor,
                at: now,
                after: message.clone(),
            })
            .await;
        Ok(message)
    }

    /// Authoritative view check for a channel: identity for direct channels,
    /// `OpenFGA` for group channels, active-status for the general channel. The
    /// WebSocket layer calls this to validate and re-validate subscriptions
    /// instead of caching memberships at connect time.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor is not active or cannot view the channel,
    /// `NotFound` if the channel does not exist, or a repository error.
    #[tracing::instrument(skip_all, fields(actor = ?actor, channel_id = ?channel_id))]
    pub async fn ensure_can_view(&self, actor: UserId, channel_id: ChannelId) -> Result<()> {
        self.perms.require_active(actor).await?;
        let channel = self
            .channels
            .find_channel(channel_id)
            .await?
            .ok_or(Error::NotFound("channel"))?;
        self.perms.require_can_view_channel(actor, &channel).await?;
        Ok(())
    }

    /// Marks the channel read for the actor up to the current time.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor is not active or cannot view the channel,
    /// `NotFound` if the channel does not exist, or a repository error.
    #[tracing::instrument(skip_all, fields(actor = ?actor, channel_id = ?channel_id))]
    pub async fn mark_read(&self, actor: UserId, channel_id: ChannelId) -> Result<()> {
        self.perms.require_active(actor).await?;
        let channel = self
            .channels
            .find_channel(channel_id)
            .await?
            .ok_or(Error::NotFound("channel"))?;
        self.perms.require_can_view_channel(actor, &channel).await?;
        let now = OffsetDateTime::now_utc();
        self.channels
            .update_last_read(actor, channel_id, now)
            .await?;
        Ok(())
    }
}

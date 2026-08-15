use domain::{
    ids::ChannelId,
    model::{Channel, GeneralChannel},
    repository::ChannelRepository,
};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{error::Result, permissions::AccessProvisioner};

/// Well-known id of the single company-wide general channel, fixed so the
/// find-or-create below is idempotent across concurrent boots.
const GENERAL_CHANNEL_ID: Uuid = Uuid::from_u128(0x0000_0000_0000_7000_8000_0000_0000_00a1);

/// Idempotent org bootstrap run by each composition root at startup: seeds the
/// `company#member` wildcard, the single general channel row (find-or-create), and
/// the general channel's `company` tuple. Each step is a no-op when already applied.
///
/// # Errors
/// Returns `Conflict` if the authz backend rejects a tuple write, or a repository error if the chat datastore or authz backend is unavailable.
pub async fn seed_company(chats: &dyn ChannelRepository, access: &AccessProvisioner) -> Result<()> {
    access.seed_company_member_wildcard().await?;

    let channel = if let Some(channel) = chats.find_general_channel().await? {
        channel
    } else {
        let channel = Channel::General(GeneralChannel {
            id: ChannelId(GENERAL_CHANNEL_ID),
            created_at: OffsetDateTime::now_utc(),
        });
        chats.save_channel(&channel).await?;
        channel
    };
    access.grant_general_channel_company(channel.id()).await?;
    Ok(())
}

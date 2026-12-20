//! Return a local action only after authorizing and encoding the native quick-chat row.
use super::*;

impl Session {
    pub(super) fn route_quick_chat(
        &self,
        inner: &[u8],
        world: &SharedWorld,
    ) -> (Vec<Delivery>, Option<u32>) {
        if let Some(refusal) = moderation::muted_chat(self, inner) {
            return (refusal, None);
        }
        let request = match social_chat::decode_quick_chat_request(inner, &self.quick_chat) {
            Ok(request) => request,
            Err(error) => return (chat_error_delivery(error, self.id), None),
        };
        let phrase_id = match &request {
            QuickChatRequest::Channel { phrase_id, .. }
            | QuickChatRequest::Tell { phrase_id, .. } => *phrase_id,
        };
        // (R) Animated phrases follow the recovered emote restrictions; a refusal
        // is a silent drop, like the client's disabled emotes button.
        if self
            .quick_chat
            .authorize_emote(phrase_id, self.emote)
            .is_err()
        {
            return (Vec::new(), None);
        }
        let channel = match &request {
            QuickChatRequest::Channel { channel, .. } => *channel,
            QuickChatRequest::Tell { .. } => social_chat::ChatChannel::Tell,
        };
        let sessions = world.chat_candidates(self.id, channel);
        let ignores = world.social.chat_ignore_lists();
        let recipients = match social_chat::resolve_quick_chat_recipients(
            &request, self.id.0, &sessions, &ignores,
        ) {
            Ok(recipients) => recipients,
            Err(error) => return (chat_error_delivery(error, self.id), None),
        };
        // W173: drop listeners that switched this channel off (never the sender's echo).
        let recipients = world
            .chat_settings
            .listeners(channel, self.id.0, &sessions, recipients);
        let Some(sender) = world.chat_session(self.id) else {
            return (Vec::new(), None);
        };
        let encoded = match &request {
            QuickChatRequest::Tell {
                phrase_id,
                target_name,
            } => social_chat::encode_quick_chat_tell(
                &self.quick_chat,
                *phrase_id,
                sender.character_guid,
                &sender.name,
                target_name,
            ),
            QuickChatRequest::Channel {
                phrase_id,
                channel,
                guild_guid,
            } => social_chat::encode_quick_chat_channel(
                &self.quick_chat,
                *phrase_id,
                *channel,
                sender.character_guid,
                &sender.name,
                *guild_guid,
            ),
        };
        let Ok(bytes) = encoded else {
            return (Vec::new(), None);
        };
        // Whispers, remote channels and unanimated phrases are not local actions.
        let action = (channel == social_chat::ChatChannel::Say && self.quick_chat.is_animated(phrase_id))
            .then_some(phrase_id as u32);
        let deliveries = recipients
            .into_iter()
            .map(|id| Delivery {
                recipient: SessionId(id),
                bytes: wrap_application(&bytes),
            })
            .collect();
        (deliveries, action)
    }
}

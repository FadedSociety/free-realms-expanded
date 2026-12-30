//! A character's identity entering its progression save.
use super::*;

impl Gameplay {
    /// The name in self-data, including the startup avatar in a solo session.
    pub fn session_avatar_name(&self) -> &str {
        &self.character_name
    }
    // The identity-free gateway sends the startup avatar, not an unknown wearer.
    // Match build_self_message without granting creation clothing or changing the save.
    pub(crate) fn use_session_avatar(
        &mut self,
        template: &crate::startup_selfdata::SelfData,
        identity: Option<&CharacterIdentity>,
    ) {
        if let Some(identity) = identity {
            self.gender = identity.gender;
            self.set_character_name(identity.display_name());
        } else {
            self.gender = template.gender as i32;
            let mut name = template.name.first.clone();
            if !template.name.last.is_empty() {
                if !name.is_empty() { name.push(' '); }
                name.push_str(&template.name.last);
            }
            self.set_character_name(name);
        }
    }

    /// Solo sessions without a created identity still have the avatar sent in self-data.
    pub(crate) fn set_avatar_gender(&mut self, gender: i32) {
        self.gender = gender;
    }

    pub fn apply_identity(&mut self, identity: &CharacterIdentity) -> io::Result<bool> {
        self.remember_identity_look(identity);
        self.set_character_name(identity.display_name());
        // A reduced content package can have a store without progression profiles.
        identity.validate()?;
        if let Some(shop) = &mut self.npc_coin_shop {
            shop.set_pack_gender(identity.gender);
        }
        if self.profiles.is_none() {
            return Ok(false);
        }
        self.gender = identity.gender;
        self.creation_clothes = identity
            .attachments
            .iter()
            .map(|attachment| (attachment.definition, attachment.tint_id))
            .collect();
        let fingerprint = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(identity).map_err(invalid)?)
        );
        if let Some(saved) = &self.identity_fingerprint {
            if saved != &fingerprint {
                return Err(invalid(
                    "character identity differs from this progression save",
                ));
            }
            return Ok(false);
        }
        for attachment in &identity.attachments {
            self.inventory
                .grant_with_tint(0, attachment.definition, 1, attachment.tint_id)?;
            self.inventory
                .equip_owned_definition(attachment.definition, 1)?;
        }
        self.identity_fingerprint = Some(fingerprint);
        Ok(true)
    }
}

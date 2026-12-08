//! The texts of the character screen's dialogs (`info` packets).
//!
//! The reference server takes them from its translations, per client language, by key; the keys are given per text.
//! They are content data: these English defaults stand in until texts come from the content repository
//! (`docs/spec/characters/selection.md`, open questions).

/// Every text the character screen shows. `{minutes}` and `{word}` are replaced where noted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Texts {
    /// The new name is too short, too long or has a character outside the allowed set
    /// (`CHARACTER_CREATION_INFO_INVALID_CHARNAME`).
    pub invalid_name: String,
    /// The new name is taken, or the character could not be stored (`CHARACTER_CREATION_INFO_ALREADY_TAKEN`).
    pub name_taken: String,
    /// The new name contains the forbidden `{word}` (`CHARACTER_CREATION_INFO_BANNED_CHARNAME`).
    pub forbidden_name: String,
    /// The account created a character less than the cooldown ago; one minute left
    /// (`CHARACTER_CREATION_INFO_CREATE_COOLDOWN_MINUTE`).
    pub cooldown_minute: String,
    /// The same with `{minutes}` left, more than one (`CHARACTER_CREATION_INFO_CREATE_COOLDOWN_MINUTES`).
    pub cooldown_minutes: String,
    /// The password sent to delete a character is wrong (`ACCOUNT_INFO_BAD_ID`).
    pub wrong_password: String,
    /// No character in the slot to delete (`CHARACTER_DELETION_INFO_UNABLE_TO_RETRIEVE_CHARACTER`).
    pub no_character: String,
    /// The deletion failed on the server (`CHARACTER_DELETION_INFO_FAILED`).
    pub deletion_failed: String,
    /// The character heads a family: it hands the family over or disbands it first (ours, R1-2).
    pub deletion_family_head: String,
    /// The character has bazaar listings: it claims them first (ours, review R1-5).
    pub deletion_bazaar_listings: String,
}

impl Default for Texts {
    fn default() -> Self {
        Self {
            invalid_name: "This name is not allowed.".into(),
            name_taken: "This name is already taken.".into(),
            forbidden_name: "This name contains a forbidden word: {word}".into(),
            cooldown_minute: "You can create a new character in 1 minute.".into(),
            cooldown_minutes: "You can create a new character in {minutes} minutes.".into(),
            wrong_password: "The password is wrong.".into(),
            no_character: "This character could not be found.".into(),
            deletion_failed: "The character could not be deleted.".into(),
            deletion_family_head: "The head of a family cannot be deleted: hand the family over or disband it first."
                .into(),
            deletion_bazaar_listings:
                "A character with NosBazaar listings cannot be deleted: claim every listing first.".into(),
        }
    }
}

impl Texts {
    /// The cooldown text for `minutes` left (already rounded up).
    #[must_use]
    pub fn cooldown(&self, minutes: u64) -> String {
        if minutes == 1 {
            self.cooldown_minute.clone()
        } else {
            self.cooldown_minutes.replace("{minutes}", &minutes.to_string())
        }
    }

    /// The forbidden-name text for `word`.
    #[must_use]
    pub fn forbidden(&self, word: &str) -> String {
        self.forbidden_name.replace("{word}", word)
    }
}

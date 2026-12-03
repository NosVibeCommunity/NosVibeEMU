//! The rules of the lobby that need no I/O: the launcher login's client version, launcher codes, and the character screen's checks.
//!
//! Each names its source; `docs/spec/connection/login.md` and `docs/spec/characters/selection.md` list them.

use ids::{Class, HairColor, HairStyle};
use persistence::{CHARACTER_SLOTS, Character, CharacterName, Role};
use std::time::Duration;

/// The longest password an account may have, in characters (ASCII, so also in bytes).
///
/// The client sends the password in clear twice: as the handshake's third line, in one write with the other two into
/// its 8 KiB send buffer, and in `Char_DEL`, one packet within the server's 8 KiB frame limit. Packed, a character
/// takes at most two bytes (a chunk of its own), so 128 leaves either packet far inside its limit (under 300 bytes;
/// test: `the_longest_password_fits_the_clients_packets`). Ours: the reference server stores only a digest and sets no
/// limit, and the length the client's password field takes is not known (`docs/spec/connection/sessions.md` §8).
pub const MAX_PASSWORD_LEN: usize = 128;

/// Whether an account may have this password: 1 to [`MAX_PASSWORD_LEN`] printable ASCII characters, without `^`.
///
/// The channel handshake carries the password in clear as the first word of a channel line, where spaces and `^`
/// separate words (reference server: channel session, entry point); outside ASCII the client's codepage bytes and the
/// digest of the UTF-8 text would differ. Source: `docs/spec/connection/sessions.md` §3 and §8.
#[must_use]
pub fn password_allowed(password: &str) -> bool {
    (1..=MAX_PASSWORD_LEN).contains(&password.len()) && password.bytes().all(|b| b.is_ascii_graphic() && b != b'^')
}

/// Whether a launcher login (`NoS0577`) of client `version` may sign in when the server pins `pinned` (`None` accepts
/// every client). The password login is not checked (`docs/spec/connection/login.md` §4).
#[must_use]
pub fn version_accepted(pinned: Option<&str>, version: Option<&str>) -> bool {
    pinned.is_none_or(|pinned| version == Some(pinned))
}

/// The longest launcher code read, in bytes. The game's launcher hands out a GUID (36 characters); a longer code is
/// refused before any lookup.
pub const MAX_LAUNCHER_CODE: usize = 64;

/// The launcher code a `NoS0577` carries in hexadecimal, decoded into `out`: the code's bytes, or `None` when the text
/// is not an even number of hex digits, is empty, or decodes to more than [`MAX_LAUNCHER_CODE`] bytes or to blank text.
///
/// Source: reference server, pipe login handler (pairs of hex digits, each one byte of an ASCII text; a blank code
/// signs nobody in).
#[must_use]
pub fn decode_launcher_code<'o>(hex: &str, out: &'o mut [u8; MAX_LAUNCHER_CODE]) -> Option<&'o [u8]> {
    let digits = hex.as_bytes();
    if digits.is_empty() || !digits.len().is_multiple_of(2) || digits.len() / 2 > MAX_LAUNCHER_CODE {
        return None;
    }
    let len = digits.len() / 2;
    let (pairs, _) = digits.as_chunks::<2>();
    for (slot, [high, low]) in out.iter_mut().zip(pairs) {
        let high = char::from(*high).to_digit(16)?;
        let low = char::from(*low).to_digit(16)?;
        *slot = u8::try_from(high << 4 | low).ok()?;
    }
    let code = out.get(..len)?;
    if code.iter().all(u8::is_ascii_whitespace) {
        return None;
    }
    Some(code)
}

/// Whether the slot exists on an account (reference server: creation answers nothing for a slot above 3).
#[must_use]
pub fn slot_exists(slot: ids::CharacterSlot) -> bool {
    slot.get() < CHARACTER_SLOTS
}

/// Whether a new name has an allowed length: 3 to 14 characters, any length for trial game masters and above.
///
/// Source: reference server, creation handlers (`Length is < 3 or >= 15 && Authority < ControlledGameMaster`).
#[must_use]
pub fn name_length_allowed(name: &str, role: Role) -> bool {
    role >= Role::TrialGameMaster || (3..=14).contains(&name.chars().count())
}

/// Whether a new character may look like this: hair colour 0 to 9, hair style A or B.
///
/// Source: reference server, creation handlers ("COLOR NOT VALID", "HAIRSTYLE NOT VALID").
#[must_use]
pub fn appearance_allowed(style: HairStyle, color: HairColor) -> bool {
    color.code() <= 9 && (style == HairStyle::A || style == HairStyle::B)
}

/// The stored name of a new character: `None` when it breaks the name pattern (`^[a-zA-Z0-9_\-\*]*$`) or the column's
/// 30 characters, which only a game master's name can reach.
///
/// Source: reference server, creation handlers (the pattern); `docs/spec/characters/data.md` (the stored name).
#[must_use]
pub fn new_name(name: &str) -> Option<CharacterName> {
    CharacterName::new(name).ok()
}

/// The first forbidden word the lower-cased name contains, for accounts up to trial game master.
///
/// Source: reference server, creation handlers (forbidden names checked on the lower-cased name, for authorities up to
/// controlled game master).
#[must_use]
pub fn forbidden_word<'w>(name: &str, role: Role, words: &'w [String]) -> Option<&'w str> {
    if role > Role::TrialGameMaster {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    words
        .iter()
        .map(String::as_str)
        .find(|word| !word.is_empty() && lower.contains(word))
}

/// The whole minutes left of a creation cooldown, rounded up; `None` when it is over.
///
/// Source: reference server, creation handlers (a lock of 20 minutes after each creation; the dialog shows its time to
/// live rounded up to minutes).
#[must_use]
pub fn cooldown_minutes(left: Duration) -> Option<u64> {
    if left.is_zero() {
        return None;
    }
    // Whole seconds, a started second counting as one, then whole minutes rounded up.
    let seconds = left.as_secs() + u64::from(left.subsec_nanos() > 0);
    Some(seconds.div_ceil(60))
}

/// Whether an account with these characters may create a martial artist: it has none yet, and one of its characters
/// has level 80 or more.
///
/// Source: reference server, martial artist creation handler.
#[must_use]
pub fn martial_artist_allowed(characters: &[Character]) -> bool {
    !characters.iter().any(|c| c.class == Class::MartialArtist) && characters.iter().any(|c| c.stats.level >= 80)
}

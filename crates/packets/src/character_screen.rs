//! The character selection screen: the character list, creating, deleting and selecting characters, and the hand-over
//! to the world.
//!
//! Sources: reference server, character screen packets and handlers (entry point, create, create martial artist,
//! delete, select).

use ids::{CharacterSlot, Class, Gender, HairColor, HairStyle, ItemVnum, MonsterVnum};
use proto::{DecodeError, Field, Nullable, Reader, Writer};
use proto_derive::Packet;

/// `clist_start`, server to client: the character list follows.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "clist_start")]
pub struct CharacterListStart {
    /// Always `0`; meaning unknown.
    pub unknown: i32,
}

/// `clist`, server to client: one character of the list.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "clist")]
pub struct CharacterListEntry<'a> {
    /// The character's slot.
    #[packet(as = u8)]
    pub slot: CharacterSlot,
    /// The character's name.
    pub name: &'a str,
    /// Always `0`; meaning unknown.
    pub unknown_2: i32,
    /// The character's gender.
    #[packet(as = u8)]
    pub gender: Gender,
    /// The character's hair style.
    #[packet(as = u8)]
    pub hair_style: HairStyle,
    /// The character's hair colour.
    #[packet(as = u8)]
    pub hair_color: HairColor,
    /// Always `0`; meaning unknown.
    pub unknown_6: i32,
    /// The character's class.
    #[packet(as = u8)]
    pub class: Class,
    /// The character's level.
    pub level: u8,
    /// The character's hero level.
    pub hero_level: u8,
    /// What the character wears.
    pub equipment: CharacterListEquipment,
    /// The character's job level.
    pub job_level: u8,
    /// Always `1`: act progress, by the reference server's comment.
    pub act_progress_1: i32,
    /// Always `1`: act progress, by the reference server's comment.
    pub act_progress_2: i32,
    /// The character's mates.
    pub mates: CharacterListMates,
    /// The design of a dyeable hat, `0` otherwise.
    pub hat_design: i16,
    /// Whether the client offers to rename the character.
    pub can_rename: bool,
}

/// What a listed character wears: the item of each slot, `-1` when the slot is empty.
#[derive(Packet, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[packet(sep = '.')]
pub struct CharacterListEquipment {
    /// The hat; `0` (not `-1`) when the character hides it.
    #[packet(as = u32)]
    pub hat: Nullable<ItemVnum>,
    /// The armour.
    #[packet(as = u32)]
    pub armor: Nullable<ItemVnum>,
    /// The weapon, or the weapon skin worn over it.
    #[packet(as = u32)]
    pub weapon: Nullable<ItemVnum>,
    /// The secondary weapon.
    #[packet(as = u32)]
    pub secondary_weapon: Nullable<ItemVnum>,
    /// The mask.
    #[packet(as = u32)]
    pub mask: Nullable<ItemVnum>,
    /// The fairy.
    #[packet(as = u32)]
    pub fairy: Nullable<ItemVnum>,
    /// The costume.
    #[packet(as = u32)]
    pub costume_suit: Nullable<ItemVnum>,
    /// The costume hat; `0` when the character hides its hat.
    #[packet(as = u32)]
    pub costume_hat: Nullable<ItemVnum>,
}

/// The number of mate slots in a `clist` entry.
pub const MATE_SLOTS: usize = 26;

/// A listed character's mates: one field of [`MATE_SLOTS`] slots joined by `.`, each `-1` when empty or
/// `<skin>.<monster>` (so a full slot takes two elements).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CharacterListMates(pub [Option<MateLook>; MATE_SLOTS]);

/// How a listed mate looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MateLook {
    /// The mate's skin, `0` for none.
    pub skin: u16,
    /// The mate's monster.
    pub monster: MonsterVnum,
}

impl Field<'_> for CharacterListMates {
    fn encode(&self, w: &mut Writer<'_>) {
        for (index, slot) in self.0.iter().enumerate() {
            if index > 0 {
                w.separator(b'.');
            }
            match slot {
                Some(mate) => {
                    mate.skin.encode(w);
                    w.separator(b'.');
                    mate.monster.get().encode(w);
                }
                None => w.push_str("-1"),
            }
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let mut nested = Reader::nested(r.token()?, b'.');
        let mut mates = [None; MATE_SLOTS];
        for slot in &mut mates {
            if nested.peek() == Some("-1") {
                nested.token()?;
            } else {
                let skin = u16::decode(&mut nested)?;
                let monster = MonsterVnum::new(u32::decode(&mut nested)?);
                *slot = Some(MateLook { skin, monster });
            }
        }
        nested.finish()?;
        Ok(Self(mates))
    }
}

/// `clist_end`, server to client: the character list is complete.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "clist_end")]
pub struct CharacterListEnd;

/// `Char_NEW`, client to server: create a character (of class [`Class::Adventurer`]).
///
/// The server answers with the whole character list on success, and with an `info` dialog for a refused name; other
/// refusals get no answer.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "Char_NEW")]
pub struct CreateCharacter<'a> {
    /// The new character's name.
    pub name: &'a str,
    /// The slot to create it in.
    #[packet(as = u8)]
    pub slot: CharacterSlot,
    /// Its gender.
    #[packet(as = u8)]
    pub gender: Gender,
    /// Its hair style.
    #[packet(as = u8)]
    pub hair_style: HairStyle,
    /// Its hair colour.
    #[packet(as = u8)]
    pub hair_color: HairColor,
}

/// `Char_NEW_JOB`, client to server: create a martial artist. The fields of [`CreateCharacter`], then the index of the
/// creation button pressed.
///
/// The character creation window has five class buttons: button 0 sends `Char_NEW`, buttons 1 to 4 send this packet
/// with their index (the client's creation handler, `docs/spec/connection/packets.md`). Which class each of the four
/// buttons stands for is an open question; the server creates a martial artist for any of them.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "Char_NEW_JOB")]
pub struct CreateMartialArtist<'a> {
    /// The new character's name.
    pub name: &'a str,
    /// The slot to create it in.
    #[packet(as = u8)]
    pub slot: CharacterSlot,
    /// Its gender.
    #[packet(as = u8)]
    pub gender: Gender,
    /// Its hair style.
    #[packet(as = u8)]
    pub hair_style: HairStyle,
    /// Its hair colour.
    #[packet(as = u8)]
    pub hair_color: HairColor,
    /// The index of the creation button pressed: 1 to 4 from the client.
    pub button: u8,
}

/// `Char_DEL`, client to server: delete a character, confirmed with the account's password.
///
/// The server answers with the character list on success, and with an `info` dialog otherwise.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "Char_DEL")]
pub struct DeleteCharacter<'a> {
    /// The character's slot.
    #[packet(as = u8)]
    pub slot: CharacterSlot,
    /// The account's password, in plain text.
    pub password: &'a str,
}

/// `select`, client to server: play the character in this slot. The server answers [`CharacterSelected`], or closes
/// the connection.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "select")]
pub struct SelectCharacter {
    /// The character's slot.
    #[packet(as = u8)]
    pub slot: CharacterSlot,
}

/// `OK`, server to client: the character is selected; the client loads and answers [`GameStart`].
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "OK")]
pub struct CharacterSelected;

/// `game_start`, client to server: the client is ready to enter the world with the selected character.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "game_start")]
pub struct GameStart;

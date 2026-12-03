//! Every packet survives encoding and decoding, for random values (a seeded generator, so every run checks the same
//! cases).

use std::borrow::Cow;

use ids::{ChannelId, CharacterSlot, ItemVnum, MonsterVnum, ServerId};
use packets::character::{Class, Gender, HairColor, HairStyle};
use packets::character_screen::{
    CharacterListEnd, CharacterListEntry, CharacterListEquipment, CharacterListMates, CharacterListStart,
    CharacterSelected, CreateCharacter, CreateMartialArtist, DeleteCharacter, GameStart, MATE_SLOTS, MateLook,
    SelectCharacter,
};
use packets::handshake::{AccountLine, PasswordLine, SessionLine};
use packets::login::{
    ChannelEntry, ChannelList, ChannelLocation, CharacterCounts, LauncherLogin, LoginRefusal, LoginRefused,
    PasswordLogin, SERVER_LIST_UNKNOWN, ServerList,
};
use packets::ui::Info;
use proto::channel::SessionKey;
use proto::{Blank, Fields, Nullable, Reader, Region, Rest, Writer, decode_line, encode_into};

use crate::support::Rng;

const CASES: usize = 200;

/// Characters of a text field: no space, and none of the separators of the sub-packets they may sit in.
const WORD: &[u8] = b"abcXYZ019_-*#!?";

/// Encodes `$packet`, decodes it as `$ty`, and compares.
macro_rules! round_trip {
    ($packet:expr, $ty:ty) => {{
        let packet = $packet;
        let mut line = String::new();
        encode_into(&packet, &mut line);
        let back: $ty = decode_line(&line).unwrap_or_else(|e| panic!("{line:?}: {e}"));
        assert_eq!(back, packet, "{line:?}");
    }};
}

/// The same for a line without a header.
macro_rules! round_trip_line {
    ($line:expr, $ty:ty) => {{
        let value = $line;
        let mut line = String::new();
        value.encode_fields(&mut Writer::new(&mut line));
        let back = <$ty>::decode_fields(&mut Reader::channel_line(&line)).unwrap_or_else(|e| panic!("{line:?}: {e}"));
        assert_eq!(back, value, "{line:?}");
    }};
}

struct Gen {
    rng: Rng,
    words: Vec<&'static str>,
    sentences: Vec<&'static str>,
}

impl Gen {
    fn new(seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        // Leaked once per test so the packets can borrow them as `'static` while the generator stays mutable.
        let words: Vec<&'static str> = (0..64)
            .map(|_| {
                let len = 1 + rng.below(14);
                let word = String::from_utf8(rng.bytes(len, WORD)).unwrap();
                &*Box::leak(word.into_boxed_str())
            })
            .collect();
        // Words joined by single spaces: a rest-of-line text never starts with a space.
        let sentences = (0..64)
            .map(|_| {
                let count = 1 + rng.below(5);
                let sentence: Vec<&str> = (0..count).map(|_| words[rng.below(words.len())]).collect();
                &*Box::leak(sentence.join(" ").into_boxed_str())
            })
            .collect();
        Self { rng, words, sentences }
    }

    fn word(&mut self) -> &'static str {
        self.words[self.rng.below(self.words.len())]
    }

    fn sentence(&mut self) -> &'static str {
        self.sentences[self.rng.below(self.sentences.len())]
    }

    fn u8(&mut self) -> u8 {
        self.rng.next() as u8
    }

    fn i32(&mut self) -> i32 {
        self.rng.next() as i32
    }

    fn bool(&mut self) -> bool {
        self.rng.next() & 1 == 1
    }

    fn pick<T: Copy>(&mut self, options: &[T]) -> T {
        options[self.rng.below(options.len())]
    }

    fn maybe<T>(&mut self, value: T) -> Option<T> {
        self.bool().then_some(value)
    }

    fn key(&mut self) -> SessionKey {
        SessionKey::new(self.rng.next() as u32 | 1).unwrap()
    }

    fn slot(&mut self) -> CharacterSlot {
        CharacterSlot::new(self.u8())
    }

    fn gender(&mut self) -> Gender {
        self.pick(&[Gender::Male, Gender::Female])
    }

    fn hair_style(&mut self) -> HairStyle {
        self.pick(&[
            HairStyle::A,
            HairStyle::B,
            HairStyle::Gel,
            HairStyle::Wax,
            HairStyle::NoHair,
            HairStyle::FrenchBraid,
            HairStyle::ChoppyBangs,
            HairStyle::FemaleSpecial,
            HairStyle::FauxHawk,
            HairStyle::MaleSpecial,
            HairStyle::JellyRolls,
        ])
    }

    fn item(&mut self) -> Nullable<ItemVnum> {
        let item = ItemVnum::new(self.rng.next() as u32);
        Nullable(self.maybe(item))
    }
}

#[test]
fn login_packets() {
    let mut g = Gen::new(0x5EED_1001);
    for _ in 0..CASES {
        let tail = g.sentence();
        let tail = g.maybe(Rest(tail));
        round_trip!(
            PasswordLogin {
                session_number: g.i32(),
                name: g.word(),
                password_hash: g.word(),
                installation_id: g.word(),
                client_data: tail,
            },
            PasswordLogin<'_>
        );

        // Optional fields stop at the first absent one.
        let present = g.rng.below(6);
        let field = |i: usize, g: &mut Gen| (present > i).then(|| g.word());
        round_trip!(
            LauncherLogin {
                token_hex: g.word(),
                installation_id: field(0, &mut g),
                random_hex: field(1, &mut g),
                client_version: field(2, &mut g),
                client_language: field(3, &mut g),
                client_hash: field(4, &mut g),
            },
            LauncherLogin<'_>
        );

        let channels: Vec<ChannelEntry<'static>> = (0..g.rng.below(6))
            .map(|_| ChannelEntry {
                address: g.pick(&["127.0.0.1", "10.1.2.3", "192.168.0.254"]),
                port: g.rng.next() as u16,
                load: g.u8() % 21,
                location: ChannelLocation {
                    server: ServerId::new(g.u8()),
                    channel: ChannelId::new(g.u8()),
                    server_name: Rest(g.pick(&["Nos^Vibe", "a.b", "S", "x.y.z"])),
                },
            })
            .collect();
        round_trip!(
            ServerList {
                blank: Blank,
                region: g.pick(&[Region::English, Region::German, Region::Turkish]),
                account: g.word(),
                unknown: SERVER_LIST_UNKNOWN,
                character_counts: g.pick(&[CharacterCounts::PasswordLogin, CharacterCounts::LauncherLogin]),
                session_key: g.key(),
                channels: ChannelList(Cow::Owned(channels)),
            },
            ServerList<'_>
        );

        round_trip!(
            LoginRefused {
                reason: g.pick(&[LoginRefusal::OldClient, LoginRefusal::Banned, LoginRefusal::WrongCaps]),
            },
            LoginRefused
        );
    }
}

#[test]
fn handshake_lines() {
    let mut g = Gen::new(0x5EED_1002);
    for _ in 0..CASES {
        round_trip_line!(SessionLine { key: g.key() }, SessionLine);
        let extra = g.sentence();
        round_trip_line!(
            AccountLine {
                account: g.word(),
                extra: g.maybe(Rest(extra)),
            },
            AccountLine<'_>
        );
        let extra = g.sentence();
        round_trip_line!(
            PasswordLine {
                password: g.word(),
                extra: g.maybe(Rest(extra)),
            },
            PasswordLine<'_>
        );
    }
}

#[test]
fn character_screen_packets() {
    let mut g = Gen::new(0x5EED_1003);
    for _ in 0..CASES {
        let mut mates = [None; MATE_SLOTS];
        for slot in &mut mates {
            let look = MateLook {
                skin: g.rng.next() as u16,
                monster: MonsterVnum::new(g.rng.next() as u32),
            };
            *slot = g.maybe(look);
        }
        round_trip!(
            CharacterListEntry {
                slot: g.slot(),
                name: g.word(),
                unknown_2: g.i32(),
                gender: g.gender(),
                hair_style: g.hair_style(),
                hair_color: HairColor(g.u8()),
                unknown_6: g.i32(),
                class: g.pick(&[
                    Class::Adventurer,
                    Class::Swordsman,
                    Class::Archer,
                    Class::Mage,
                    Class::MartialArtist
                ]),
                level: g.u8(),
                hero_level: g.u8(),
                equipment: CharacterListEquipment {
                    hat: g.item(),
                    armor: g.item(),
                    weapon: g.item(),
                    secondary_weapon: g.item(),
                    mask: g.item(),
                    fairy: g.item(),
                    costume_suit: g.item(),
                    costume_hat: g.item(),
                },
                job_level: g.u8(),
                act_progress_1: g.i32(),
                act_progress_2: g.i32(),
                mates: CharacterListMates(mates),
                hat_design: g.rng.next() as i16,
                can_rename: g.bool(),
            },
            CharacterListEntry<'_>
        );
        round_trip!(CharacterListStart { unknown: g.i32() }, CharacterListStart);
        round_trip!(CharacterListEnd, CharacterListEnd);
        round_trip!(
            CreateCharacter {
                name: g.word(),
                slot: g.slot(),
                gender: g.gender(),
                hair_style: g.hair_style(),
                hair_color: HairColor(g.u8()),
            },
            CreateCharacter<'_>
        );
        round_trip!(
            CreateMartialArtist {
                name: g.word(),
                slot: g.slot(),
                gender: g.gender(),
                hair_style: g.hair_style(),
                hair_color: HairColor(g.u8()),
            },
            CreateMartialArtist<'_>
        );
        round_trip!(
            DeleteCharacter {
                slot: g.slot(),
                password: g.word(),
            },
            DeleteCharacter<'_>
        );
        round_trip!(SelectCharacter { slot: g.slot() }, SelectCharacter);
        round_trip!(CharacterSelected, CharacterSelected);
        round_trip!(GameStart, GameStart);
        round_trip!(
            Info {
                message: Rest(g.sentence())
            },
            Info<'_>
        );
    }
}

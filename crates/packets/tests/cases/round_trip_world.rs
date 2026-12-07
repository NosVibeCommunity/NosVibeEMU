//! Every packet of the world survives encoding and decoding, for random values (a seeded generator, so every run
//! checks the same cases).

use std::borrow::Cow;

use ids::{CharacterId, CharacterSlot, Class, Gender, HairColor, HairStyle, ItemVnum, MapId, PortalId, PortalType};
use packets::channel::{ChannelMove, ChannelTravel, Travel};
use packets::chat::{ChatColor, ChatText, MessageKind, Say, ScreenMessage, Speech};
use packets::entity::EntityRef;
use packets::handshake::CrossChannelLogin;
use packets::movement::{Condition, Moved, Rest, RestEntities, RestState, TakePortal, Teleported, Turn, Turned, Walk};
use packets::world::{
    Appearance, CharacterInfo, CharacterMode, ClientMap, EntityOut, EquipmentList, EquippedItem, EquippedItems,
    FamilyRef, Levels, MapArrival, OptionToggle, PaddedUpgradeRarity, PlayerIn, PlayerTag, PortalOnMap, Statistics,
    UpgradeRarity, Vitals, WornItems,
};
use proto::Nullable;

use crate::support::{Rng, round_trip};

const CASES: usize = 200;

/// Characters of a text field: no space, and none of the separators of the sub-packets around.
const WORD: &[u8] = b"abcXYZ019_-*#!?()|";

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
        // Words joined by single spaces, never starting with one (a rest-of-line text cannot).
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

    fn u16(&mut self) -> u16 {
        self.rng.next() as u16
    }

    fn u32(&mut self) -> u32 {
        self.rng.next() as u32
    }

    fn i16(&mut self) -> i16 {
        self.rng.next() as i16
    }

    fn i32(&mut self) -> i32 {
        self.rng.next() as i32
    }

    fn u64(&mut self) -> u64 {
        self.rng.next()
    }

    fn bool(&mut self) -> bool {
        self.rng.next() & 1 == 1
    }

    fn pick<T: Copy>(&mut self, options: &[T]) -> T {
        options[self.rng.below(options.len())]
    }

    fn character(&mut self) -> CharacterId {
        CharacterId::new(self.u64())
    }

    fn entity(&mut self) -> EntityRef {
        // Only players are built in Phase 2; other kinds are decoded (`movement` tests).
        EntityRef::player(self.character())
    }

    fn gender(&mut self) -> Gender {
        self.pick(&[Gender::Male, Gender::Female])
    }

    fn class(&mut self) -> Class {
        self.pick(&[
            Class::Adventurer,
            Class::Swordsman,
            Class::Archer,
            Class::Mage,
            Class::MartialArtist,
        ])
    }

    fn item(&mut self) -> Nullable<ItemVnum> {
        let item = ItemVnum::new(self.u32());
        Nullable(self.bool().then_some(item))
    }

    fn worn(&mut self) -> WornItems {
        WornItems {
            hat: self.item(),
            armor: self.item(),
            main_weapon: self.item(),
            secondary_weapon: self.item(),
            mask: self.item(),
            fairy: self.item(),
            costume_suit: self.item(),
            costume_hat: self.item(),
            weapon_skin: self.item(),
            wings: self.item(),
            mini_pet: self.item(),
        }
    }

    fn marks(&mut self) -> UpgradeRarity {
        let rarity = i8::try_from(self.rng.below(19)).unwrap() - 9;
        UpgradeRarity::new(self.u8(), rarity).unwrap()
    }

    fn family(&mut self) -> Nullable<FamilyRef> {
        let family = FamilyRef {
            family: self.u64(),
            unknown_1: -1,
        };
        Nullable(self.bool().then_some(family))
    }

    fn group(&mut self) -> Nullable<u64> {
        let group = self.u64();
        Nullable(self.bool().then_some(group))
    }
}

#[test]
fn world_packets() {
    let mut g = Gen::new(0x5EED_3001);
    for _ in 0..CASES {
        round_trip!(
            CharacterInfo {
                name: g.word(),
                unknown_1: "-",
                group: g.group(),
                family: g.family(),
                family_name: g.word(),
                character: g.character(),
                authority: g.u8(),
                gender: g.gender(),
                hair_style: HairStyle::new(g.u8()),
                hair_color: HairColor::new(g.u8()),
                class: g.class(),
                reputation_icon: g.i16(),
                compliment: g.i16(),
                morph: g.u32(),
                invisible: g.bool(),
                family_level: g.u8(),
                specialist_upgrade: g.u8(),
                morph_upgrade: g.u8(),
                arena_winner: g.u8(),
            },
            CharacterInfo<'_>
        );
        round_trip!(
            CharacterMode {
                entity: g.entity(),
                morph: g.u32(),
                morph_upgrade: g.u8(),
                morph_upgrade_2: g.u8(),
                arena_winner: g.u8(),
                size: g.u8(),
                wings_morph: g.u32(),
            },
            CharacterMode
        );
        round_trip!(
            Appearance {
                character: g.character(),
                gm_mode: g.u8(),
                gender: g.gender(),
                hair_style: HairStyle::new(g.u8()),
                hair_color: HairColor::new(g.u8()),
                class: g.class(),
                worn: g.worn(),
                main_weapon: PaddedUpgradeRarity(g.marks()),
                armor: PaddedUpgradeRarity(g.marks()),
            },
            Appearance
        );
        let items: Vec<EquippedItem> = (0..g.rng.below(4))
            .map(|_| EquippedItem {
                slot: g.u8(),
                item: ItemVnum::new(g.u32()),
                rarity: g.u8() as i8,
                upgrade: g.u16(),
                unknown_4: 0,
                rune_upgrade: g.u8(),
            })
            .collect();
        round_trip!(
            EquippedItems {
                main_weapon: g.marks(),
                armor: g.marks(),
                items: (!items.is_empty()).then(|| EquipmentList(Cow::Borrowed(&items))),
            },
            EquippedItems<'_>
        );
        round_trip!(
            Levels {
                level: g.u8(),
                level_xp: g.u64(),
                job_level: g.u8(),
                job_level_xp: g.u64(),
                level_xp_max: g.u64(),
                job_level_xp_max: g.u32(),
                reputation: g.u64() as i64,
                cp: g.i32(),
                hero_level_xp: g.u64(),
                hero_level: g.u8(),
                hero_level_xp_max: g.u32(),
                unknown_11: 0,
            },
            Levels
        );
        round_trip!(
            Vitals {
                hp: g.u32(),
                hp_max: g.u32(),
                mp: g.u32(),
                mp_max: g.u32(),
                transformed: g.bool(),
                options: g.u32(),
            },
            Vitals
        );
        round_trip!(
            OptionToggle {
                option: g.u8(),
                on: g.bool(),
            },
            OptionToggle
        );
        round_trip!(
            Statistics {
                main_attack_type: g.u8(),
                main_weapon_upgrade: g.u8(),
                main_min_damage: g.i32(),
                main_max_damage: g.i32(),
                main_hit_rate: g.i32(),
                main_critical_chance: g.i32(),
                main_critical_damage: g.i32(),
                secondary_attack_type: g.u8(),
                secondary_weapon_upgrade: g.u8(),
                secondary_min_damage: g.i32(),
                secondary_max_damage: g.i32(),
                secondary_hit_rate: g.i32(),
                secondary_critical_chance: g.i32(),
                secondary_critical_damage: g.i32(),
                armor_upgrade: g.u8(),
                melee_defense: g.i32(),
                melee_dodge: g.i32(),
                ranged_defense: g.i32(),
                ranged_dodge: g.i32(),
                magic_defense: g.i32(),
                fire_resistance: g.i32(),
                water_resistance: g.i32(),
                light_resistance: g.i32(),
                shadow_resistance: g.i32(),
            },
            Statistics
        );
        round_trip!(
            MapArrival {
                character: g.character(),
                map: MapId::new(g.u16()),
                x: g.u16(),
                y: g.u16(),
                direction: g.u8(),
                gm_flag: g.u8(),
                music: g.u32(),
                unknown_7: -1,
            },
            MapArrival
        );
        round_trip!(
            ClientMap {
                unknown_0: 0,
                name_id: g.u32(),
                entering: g.bool(),
            },
            ClientMap
        );
        round_trip!(
            PortalOnMap {
                x: g.u16(),
                y: g.u16(),
                destination: MapId::new(g.u16()),
                portal_type: PortalType::new(g.u8() as i8),
                portal: PortalId::new(g.u32()),
                disabled: g.bool(),
            },
            PortalOnMap
        );
        round_trip!(
            PlayerIn {
                kind: PlayerTag,
                name: g.word(),
                unknown_2: "-",
                character: g.character(),
                x: g.u16(),
                y: g.u16(),
                direction: g.u8(),
                gm_flag: g.u8(),
                gender: g.gender(),
                hair_style: HairStyle::new(g.u8()),
                hair_color: HairColor::new(g.u8()),
                class: g.class(),
                worn: g.worn(),
                hp_percent: g.u8(),
                mp_percent: g.u8(),
                sitting: g.bool(),
                group: g.group(),
                fairy_flag: g.u8(),
                fairy_element: g.u8(),
                fairy_boosted: g.bool(),
                fairy_morph: g.u32(),
                no_entry_effect: g.bool(),
                morph: g.u32(),
                main_weapon: g.marks(),
                armor: g.marks(),
                family: g.family(),
                family_name: g.word(),
                reputation_icon: g.i16(),
                invisible: g.bool(),
                morph_upgrade: g.u8(),
                faction: g.u8(),
                morph_upgrade_2: g.u8(),
                level: g.u8(),
                family_level: g.u8(),
                unknown_33: "0|0|0",
                arena_winner: g.u8(),
                compliment: g.i16(),
                size: g.u8(),
                hero_level: g.u8(),
                title: ItemVnum::new(g.u32()),
            },
            PlayerIn<'_>
        );
        round_trip!(EntityOut { entity: g.entity() }, EntityOut);
    }
}

#[test]
fn movement_packets() {
    let mut g = Gen::new(0x5EED_3002);
    for _ in 0..CASES {
        let (x, y) = (g.u16(), g.u16());
        round_trip!(
            Walk {
                x,
                y,
                check: Walk::check_of(x, y),
                speed: g.u8(),
            },
            Walk
        );
        round_trip!(
            Moved {
                entity: g.entity(),
                x: g.u16(),
                y: g.u16(),
                speed: g.u8(),
            },
            Moved
        );
        round_trip!(
            Condition {
                entity: g.entity(),
                cannot_attack: g.bool(),
                cannot_move: g.bool(),
                speed: g.u8(),
            },
            Condition
        );
        round_trip!(
            Teleported {
                entity: g.entity(),
                x: g.u16(),
                y: g.u16(),
                unknown_4: 0,
            },
            Teleported
        );
        let entities: Vec<EntityRef> = (0..1 + g.rng.below(RestEntities::CAPACITY))
            .map(|_| g.entity())
            .collect();
        round_trip!(
            Rest {
                count: g.u8(),
                entities: RestEntities::new(&entities).unwrap(),
            },
            Rest
        );
        round_trip!(
            RestState {
                entity: g.entity(),
                sitting: g.bool(),
            },
            RestState
        );
        round_trip!(
            Turn {
                direction: g.u8(),
                entity: g.entity(),
            },
            Turn
        );
        round_trip!(
            Turned {
                entity: g.entity(),
                direction: g.u8(),
            },
            Turned
        );
        let confirmed = g.bool();
        round_trip!(
            TakePortal {
                confirmed: g.bool().then_some(confirmed),
            },
            TakePortal
        );
    }
}

#[test]
fn chat_and_channel_packets() {
    let mut g = Gen::new(0x5EED_3003);
    for _ in 0..CASES {
        round_trip!(
            Say {
                message: ChatText::new(g.sentence()),
            },
            Say<'_>
        );
        round_trip!(
            Speech {
                speaker: g.entity().into(),
                color: ChatColor::new(g.u8()),
                message: ChatText::new(g.sentence()),
            },
            Speech<'_>
        );
        round_trip!(
            ScreenMessage {
                kind: g.pick(&[
                    MessageKind::Middle,
                    MessageKind::BottomCard,
                    MessageKind::MiddleYellow,
                    MessageKind::SmallMiddle,
                    MessageKind::BottomRed,
                    MessageKind::MiddleAndBottomCard,
                ]),
                message: ChatText::new(g.sentence()),
            },
            ScreenMessage<'_>
        );
        round_trip!(
            ChannelMove {
                address: g.word(),
                port: g.u16(),
                slot: CharacterSlot::new(g.u8()),
            },
            ChannelMove<'_>
        );
        round_trip!(
            ChannelTravel {
                mode: g.pick(&[Travel::ShipToAct4, Travel::ToAct4, Travel::ToPortAlveus]),
            },
            ChannelTravel
        );
        let region = g.u8();
        round_trip!(
            CrossChannelLogin {
                account: g.word(),
                slot: CharacterSlot::new(g.u8()),
                region: g.bool().then_some(region),
            },
            CrossChannelLogin<'_>
        );
    }
}

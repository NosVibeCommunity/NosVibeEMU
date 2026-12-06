//! Simulators on the synthetic content with characters carrying items, and items to give them.

use content::{CellPos, Content, ItemAttributes, ItemStats};
use game_api::Role;
use game_api::items::{ItemInstance, ItemPlace, ItemsSnapshot};
use ids::{
    AccountId, ChannelId, CharacterId, Class, EquipSlot, Gender, HairColor, HairStyle, ItemInstanceId, ItemVnum,
};
use ids::{MapId, Pocket};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use testkit::sim::{CharacterRecord, Login, Region, SessionId, SimConfig, Simulator};

pub const TOWN: MapId = MapId::new(1);
pub const CH1: ChannelId = ChannelId::new(1);

/// The synthetic content's items this crate's tests use (`synthetic-content/README.md`).
pub mod vnum {
    use ids::ItemVnum;
    pub const SWORD: ItemVnum = ItemVnum::new(1);
    pub const ARMOR: ItemVnum = ItemVnum::new(12);
    pub const HAT: ItemVnum = ItemVnum::new(20);
    pub const RING: ItemVnum = ItemVnum::new(30);
    pub const FAIRY: ItemVnum = ItemVnum::new(40);
    pub const CARD: ItemVnum = ItemVnum::new(50);
    pub const SUIT: ItemVnum = ItemVnum::new(60);
    pub const COSTUME_HAT: ItemVnum = ItemVnum::new(61);
    pub const GLOVES: ItemVnum = ItemVnum::new(62);
    pub const BOOTS: ItemVnum = ItemVnum::new(63);
    pub const MASK: ItemVnum = ItemVnum::new(64);
    pub const HEROIC: ItemVnum = ItemVnum::new(65);
    pub const PLATE: ItemVnum = ItemVnum::new(66);
    pub const HUNTER_BOW: ItemVnum = ItemVnum::new(67);
    pub const NECKLACE: ItemVnum = ItemVnum::new(68);
    pub const AMULET: ItemVnum = ItemVnum::new(69);
    pub const MINI_PET: ItemVnum = ItemVnum::new(70);
    pub const SKIN: ItemVnum = ItemVnum::new(72);
    pub const CROSSBOW: ItemVnum = ItemVnum::new(74);
    pub const POTION: ItemVnum = ItemVnum::new(1001);
    pub const PEBBLE: ItemVnum = ItemVnum::new(1002);
    /// No definition: an inert item.
    pub const GONE: ItemVnum = ItemVnum::new(999);
}

/// The synthetic content, loaded once.
pub fn content() -> Arc<Content> {
    static CONTENT: OnceLock<Arc<Content>> = OnceLock::new();
    let content = CONTENT.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../synthetic-content");
        Arc::new(content::load(&root).expect("the synthetic content loads"))
    });
    Arc::clone(content)
}

/// An item's stats and attributes in the synthetic content.
pub fn stats(item: ItemVnum) -> (&'static ItemStats, &'static ItemAttributes) {
    static CONTENT: OnceLock<Arc<Content>> = OnceLock::new();
    let content = CONTENT.get_or_init(content);
    content
        .item(item)
        .map(|def| (def.stats(), def.attributes()))
        .expect("a synthetic item")
}

/// Where the tests' item numbers start: above the simulator's first blocks (it numbers new items from 1).
pub const FIRST_ITEM: u64 = 100_000;

/// An item numbered `FIRST_ITEM + n`.
pub fn item(n: u64, vnum: ItemVnum, amount: u16) -> ItemInstance {
    ItemInstance::new(ItemInstanceId::new(FIRST_ITEM + n), vnum, amount)
}

/// In the equipment pocket's `slot`.
pub const fn gear(slot: u8) -> ItemPlace {
    ItemPlace::Pocket(Pocket::Equipment, slot)
}

/// Worn in `slot`.
pub const fn worn(slot: EquipSlot) -> ItemPlace {
    ItemPlace::Worn(slot)
}

/// A level-1 adventurer `Hero<n>` saved on (12, 6) of the town, carrying `items`.
pub fn hero(n: u64, items: Vec<(ItemPlace, ItemInstance)>) -> CharacterRecord {
    CharacterRecord {
        id: CharacterId::new(n),
        name: format!("Hero{n}").into(),
        class: Class::Adventurer,
        gender: Gender::Male,
        hair_style: HairStyle::new(0),
        hair_color: HairColor::new(0),
        level: 1,
        job_level: 1,
        hero_level: 0,
        hp: 221,
        mp: 60,
        map: TOWN,
        cell: CellPos::new(12, 6),
        items: Box::new(ItemsSnapshot {
            items,
            ..ItemsSnapshot::default()
        }),
        progress: Default::default(),
        save_version: 1,
    }
}

/// Account `n` plays character `n` on channel 1.
pub fn login(n: u64) -> Login {
    Login {
        account: AccountId::new(n),
        role: Role::Player,
        character: CharacterId::new(n),
        channel: CH1,
        region: Region::English,
    }
}

/// The game's systems with `record` stored and entered; what it received on entering is read and dropped.
pub fn entered(record: CharacterRecord) -> (Simulator, SessionId) {
    let mut sim = Simulator::with_game(content(), SimConfig::default()).expect("the game's registry builds");
    let n = record.id.get();
    sim.store_mut().insert(record);
    let session = sim.enter(login(n)).expect("the character enters");
    sim.received(session).expect("the session is open");
    (sim, session)
}

/// Sends `line` and returns what came back.
pub fn exchange(sim: &mut Simulator, session: SessionId, line: &str) -> Vec<String> {
    sim.send(session, &[line]).expect("the session is open");
    sim.received(session).expect("the session is open")
}

/// The player's items as the shard holds them, in place order.
pub fn items_of(sim: &Simulator, character: u64) -> Vec<(ItemPlace, ItemVnum, u16)> {
    let shard = sim.shard(0).expect("one shard");
    let (_, player) = shard
        .world()
        .players()
        .find(|(_, p)| p.character() == CharacterId::new(character))
        .expect("the player is in the world");
    player
        .items()
        .items()
        .map(|(place, item)| (place, item.vnum, item.amount))
        .collect()
}

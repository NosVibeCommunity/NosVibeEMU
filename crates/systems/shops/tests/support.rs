//! The simulator with one character in the world.

use content::{CellPos, ChangeSet, Content};
use game_api::items::{ItemInstance, ItemPlace, ItemsSnapshot};
use game_api::{OpenWindow, Player, ProgressRecord, Role, Standing};
use ids::{
    AccountId, ChannelId, CharacterId, Class, Gender, HairColor, HairStyle, ItemInstanceId, ItemVnum, MapId, SkillVnum,
};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use testkit::sim::{CharacterRecord, Login, Region, SessionId, SimConfig, Simulator};

pub fn content() -> Arc<Content> {
    static CONTENT: OnceLock<Arc<Content>> = OnceLock::new();
    let content = CONTENT.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../synthetic-content");
        Arc::new(content::load(&root).expect("the synthetic content loads"))
    });
    Arc::clone(content)
}

/// Near the town's NPC 1: (18, 3) is 2 cells from (20, 2).
pub const NEAR: (u16, u16) = (18, 3);
/// Far from it: (12, 6) is 8 cells away.
pub const FAR: (u16, u16) = (12, 6);

/// A level-1 adventurer of job level 1 to enter the town.
pub struct Hero {
    pub map: u16,
    pub cell: (u16, u16),
    pub job_level: u8,
    pub skills: Vec<u16>,
    pub gold: u64,
    pub standing: Standing,
    pub items: Vec<(ItemPlace, ItemInstance)>,
}

impl Hero {
    pub fn near(gold: u64) -> Self {
        Self {
            map: 1,
            cell: NEAR,
            job_level: 1,
            skills: Vec::new(),
            gold,
            standing: Standing::default(),
            items: Vec::new(),
        }
    }

    /// On the field near its skill teacher (NPC 2 on (16, 1)), with `gold` and `job_level`.
    pub fn at_teacher(gold: u64, job_level: u8) -> Self {
        Self {
            map: 2,
            cell: (16, 3),
            job_level,
            ..Self::near(gold)
        }
    }

    /// With `amount` of `vnum` at `place` (numbers from 9000).
    pub fn with(mut self, place: ItemPlace, vnum: u32, amount: u16) -> Self {
        let id = ItemInstanceId::new(9000 + self.items.len() as u64);
        self.items
            .push((place, ItemInstance::new(id, ItemVnum::new(vnum), amount)));
        self
    }

    /// Enters the world; what it received on entering is read and dropped.
    pub fn enter(self) -> (Simulator, SessionId) {
        let mut sim = Simulator::with_game(content(), SimConfig::default()).expect("the game's registry builds");
        sim.store_mut().insert(CharacterRecord {
            id: CharacterId::new(1),
            name: "Buyer".into(),
            class: Class::Adventurer,
            gender: Gender::Male,
            hair_style: HairStyle::new(0),
            hair_color: HairColor::new(0),
            level: 1,
            job_level: self.job_level,
            hero_level: 0,
            hp: 221,
            mp: 60,
            map: MapId::new(self.map),
            cell: CellPos::new(self.cell.0, self.cell.1),
            items: Box::new(ItemsSnapshot {
                items: self.items,
                ..ItemsSnapshot::default()
            }),
            progress: Box::new(ProgressRecord {
                gold: self.gold,
                standing: self.standing,
                skills: self.skills.into_iter().map(SkillVnum::new).collect(),
                ..ProgressRecord::default()
            }),
            save_version: 1,
        });
        let session = sim
            .enter(Login {
                account: AccountId::new(1),
                role: Role::Player,
                character: CharacterId::new(1),
                channel: ChannelId::new(1),
                region: Region::English,
            })
            .expect("the character enters");
        sim.received(session).expect("the session is open");
        (sim, session)
    }
}

pub fn exchange(sim: &mut Simulator, session: SessionId, line: &str) -> Vec<String> {
    sim.send(session, &[line]).expect("the session is open");
    sim.received(session).expect("the session is open")
}

/// The one player of the simulator.
pub fn player(sim: &Simulator) -> &Player {
    let shard = sim.shard(0).expect("one shard");
    shard.world().players().next().expect("the player is in the world").1
}

pub fn window(sim: &Simulator) -> Option<OpenWindow> {
    player(sim).window().copied()
}

/// The lines of `header`.
pub fn of<'a>(lines: &'a [String], header: &str) -> Vec<&'a str> {
    lines
        .iter()
        .filter(|line| line.split(' ').next() == Some(header))
        .map(String::as_str)
        .collect()
}

/// A content version made by editing a text file of `current`, committed to the simulator.
pub fn commit(sim: &mut Simulator, current: &Content, path: &str, from: &str, to: &str) -> Arc<Content> {
    let text = String::from_utf8(current.source().file(path).unwrap().to_vec()).unwrap();
    assert!(text.contains(from), "{path} holds {from:?}");
    let mut changes = ChangeSet::new();
    changes.write(path, text.replacen(from, to, 1).into_bytes());
    let prepared = content::prepare(current, changes).expect("the change set is valid");
    let (content, diff, _) = prepared.into_parts();
    let content = Arc::new(content);
    sim.commit_content(Arc::clone(&content), Arc::new(diff)).unwrap();
    content
}

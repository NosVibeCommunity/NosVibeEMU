//! The tests of `system-npcs` (`AGENTS.md` §5: one integration-test binary): the simulator running the game's systems
//! on the synthetic content, a client through the real codec. The town (map 1) has NPC placement 1 (client ID 1) on
//! (20, 2) with dialog 100 and a shop; the field (map 2) has NPC placement 2 with dialog 7.

use content::{CellPos, Content};
use game_api::{OpenWindow, Role, WindowKind};
use ids::{AccountId, ChannelId, CharacterId, Class, Gender, HairColor, HairStyle, MapId};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use testkit::sim::{CharacterRecord, Login, Region, SessionId, SimConfig, Simulator};

fn content() -> Arc<Content> {
    static CONTENT: OnceLock<Arc<Content>> = OnceLock::new();
    let content = CONTENT.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../synthetic-content");
        Arc::new(content::load(&root).expect("the synthetic content loads"))
    });
    Arc::clone(content)
}

/// A level-1 adventurer saved on `cell` of the town, in the world; what it received on entering is read and dropped.
fn entered(cell: (u16, u16)) -> (Simulator, SessionId) {
    let mut sim = Simulator::with_game(content(), SimConfig::default()).expect("the game's registry builds");
    sim.store_mut().insert(CharacterRecord {
        id: CharacterId::new(1),
        name: "Talker".into(),
        class: Class::Adventurer,
        gender: Gender::Male,
        hair_style: HairStyle::new(0),
        hair_color: HairColor::new(0),
        level: 1,
        job_level: 1,
        hero_level: 0,
        hp: 221,
        mp: 60,
        map: MapId::new(1),
        cell: CellPos::new(cell.0, cell.1),
        items: Box::default(),
        progress: Default::default(),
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

fn exchange(sim: &mut Simulator, session: SessionId, line: &str) -> Vec<String> {
    sim.send(session, &[line]).expect("the session is open");
    sim.received(session).expect("the session is open")
}

fn window(sim: &Simulator) -> Option<OpenWindow> {
    let shard = sim.shard(0).expect("one shard");
    let (_, player) = shard.world().players().next().expect("the player is in the world");
    player.window().copied()
}

/// Near the town's NPC: (18, 3) is 2 cells from (20, 2) (octile, truncated).
const NEAR: (u16, u16) = (18, 3);
/// Far from it: (12, 6) is 8 cells away.
const FAR: (u16, u16) = (12, 6);

#[test]
fn an_npc_in_reach_answers_its_dialog_and_one_out_of_reach_nothing() {
    let (mut sim, session) = entered(NEAR);
    assert_eq!(exchange(&mut sim, session, "npc_req 2 1"), ["npc_req 2 1 100"]);
    // A player's shop is Phase 8's; an NPC that does not exist says nothing.
    assert!(exchange(&mut sim, session, "npc_req 1 1").is_empty());
    assert!(exchange(&mut sim, session, "npc_req 2 999").is_empty());

    let (mut sim, session) = entered(FAR);
    assert!(exchange(&mut sim, session, "npc_req 2 1").is_empty());
}

#[test]
fn a_dialog_button_opens_its_window_and_records_it() {
    let (mut sim, session) = entered(NEAR);
    assert_eq!(exchange(&mut sim, session, "n_run 2 0 2 1"), ["wopen 1 0"]);
    let open = window(&sim).expect("the upgrade window is open");
    assert_eq!(open.window, WindowKind::Npc { code: 1 });
    assert!(open.npc.is_some());

    // The next window replaces it.
    assert_eq!(exchange(&mut sim, session, "n_run 10 0 2 1"), ["wopen 3 0"]);
    assert_eq!(window(&sim).map(|w| w.window), Some(WindowKind::Npc { code: 3 }));
    assert_eq!(exchange(&mut sim, session, "n_run 12 41 2 1"), ["wopen 41 0"]);
    assert_eq!(window(&sim).map(|w| w.window), Some(WindowKind::Npc { code: 41 }));
}

/// The upgrade, jewellery, rarity, sum and specialist windows are tabs of the shop window its sign names
/// (`shoptype.dat`), not buttons of the dialog: dialog 100 has none of them, its sign 1 has their services (council
/// P7A N1). The upgrade window's tab may send any argument.
#[test]
fn a_service_of_the_shop_sign_opens_its_window() {
    let (mut sim, session) = entered(NEAR);
    assert_eq!(exchange(&mut sim, session, "n_run 2 5 2 1"), ["wopen 1 0"]);
    assert_eq!(exchange(&mut sim, session, "n_run 12 7 2 1"), ["wopen 7 0"]);
    assert_eq!(exchange(&mut sim, session, "n_run 12 9 2 1"), ["wopen 9 0"]);
    assert_eq!(window(&sim).map(|w| w.window), Some(WindowKind::Npc { code: 9 }));
}

#[test]
fn a_request_the_dialog_cannot_send_is_refused() {
    let (mut sim, session) = entered(NEAR);
    // The NPC's sign offers `n_run 12` with 7, 8, 9 and 41: not 32 (the bazaar), which the reference would open.
    assert!(exchange(&mut sim, session, "n_run 12 32 2 1").is_empty());
    // A known kind with an argument the dialog lacks, and no service of the sign sends it.
    assert!(exchange(&mut sim, session, "n_run 14 1 2 1").is_empty());
    // Without the NPC, or naming something else than an NPC.
    assert!(exchange(&mut sim, session, "n_run 2 0").is_empty());
    assert!(exchange(&mut sim, session, "n_run 2 0 1 1").is_empty());
    // A kind no system handles.
    assert!(exchange(&mut sim, session, "n_run 15 0 2 1").is_empty());
    assert_eq!(window(&sim), None);
}

#[test]
fn a_button_out_of_reach_is_refused() {
    let (mut sim, session) = entered(FAR);
    assert!(exchange(&mut sim, session, "n_run 2 0 2 1").is_empty());
    assert_eq!(window(&sim), None);
}

//! The families system in the simulator, a family loaded into the realm before its members enter (review fixes of
//! Phase 8 batch B: R1-5 to R1-9, R1-12, R1-18).

use content::{CellPos, ChangeSet, Content};
use game_api::items::{ItemInstance, ItemsSnapshot};
use game_api::realm::RealmWrite;
use game_api::realm::families::{
    Authority, FamilyRights, FamilyRow, FamilyWrite, LoadedFamilies, LoadedFamily, Member, StashItem, StashSlot,
};
use game_api::stash::item_text;
use ids::{
    AccountId, ChannelId, CharacterId, Class, FamilyId, Gender, HairColor, HairStyle, ItemInstanceId, ItemVnum, MapId,
};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use testkit::sim::{CharacterRecord, CommandCaller, Login, Region, Role, SessionId, SimConfig, Simulator};

fn content() -> Arc<Content> {
    static CONTENT: OnceLock<Arc<Content>> = OnceLock::new();
    let content = CONTENT.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../synthetic-content");
        Arc::new(content::load(&root).expect("the synthetic content loads"))
    });
    Arc::clone(content)
}

const CH1: ChannelId = ChannelId::new(1);
const CH2: ChannelId = ChannelId::new(2);
/// Salim on the plaza (map 7): his client number.
const SALIM: u32 = 2;

fn c(id: u64) -> CharacterId {
    CharacterId::new(id)
}

fn member(id: u64, name: &str, authority: Authority) -> Member {
    Member {
        character: c(id),
        name: name.into(),
        authority,
        title: 0,
        level: 10,
        hero_level: 0,
        class: 1,
        gender: 0,
        daily_message: "".into(),
        daily_message_day: 0,
        experience: 0,
        joined_at: 0,
        last_online_at: 0,
    }
}

/// Hearth (family 1): Ada (1) its head, Bo (2) a deputy, Cy (3) a member; `upgrades` bought; `stash` in its warehouse.
fn hearth(upgrades: &[u32], stash: Vec<StashSlot>) -> LoadedFamilies {
    LoadedFamilies {
        families: vec![LoadedFamily {
            row: FamilyRow {
                id: FamilyId::new(1),
                name: "Hearth".into(),
                level: 2,
                experience: 100,
                faction: 1,
                head_gender: 0,
                notice: "".into(),
                rights: FamilyRights::default(),
                version: 1,
                upgrades: upgrades.into(),
                members: Box::new([
                    member(1, "Ada", Authority::Head),
                    member(2, "Bo", Authority::Deputy),
                    member(3, "Cy", Authority::Member),
                ]),
            },
            stash,
            logs: Vec::new(),
            stash_logs: Vec::new(),
        }],
        next_id: 2,
    }
}

struct World {
    sim: Simulator,
}

impl World {
    fn new(families: LoadedFamilies, channels: &[ChannelId]) -> Self {
        let config = SimConfig {
            channels: channels.to_vec(),
            shards: channels.len(),
            ..SimConfig::default()
        };
        let mut sim = Simulator::with_game(content(), config).expect("the game's registry builds");
        // The store holds what the realm loads (a durable operation's write checks the family's version there).
        for family in &families.families {
            let mut row = family.row.clone();
            row.version -= 1;
            let write = |w| RealmWrite::Family(Box::new(w));
            sim.store_mut()
                .apply_realm(&write(FamilyWrite::Create { family: Box::new(row) }));
            sim.store_mut().apply_realm(&write(FamilyWrite::Stash {
                family: family.row.id,
                version: family.row.version - 1,
                slots: family.stash.clone().into_boxed_slice(),
                log: None,
                max_logs: 1,
            }));
        }
        sim.realm_mut().load_families(families);
        Self { sim }
    }

    /// Character `id` named `name` enters on `channel`, on the plaza near Salim, with `gold`.
    fn enter(&mut self, id: u64, name: &str, role: Role, channel: ChannelId, gold: u64) -> SessionId {
        self.sim.store_mut().insert(CharacterRecord {
            id: c(id),
            name: name.into(),
            class: Class::Swordsman,
            gender: Gender::Male,
            hair_style: HairStyle::new(0),
            hair_color: HairColor::new(0),
            level: 10,
            job_level: 1,
            hero_level: 0,
            hp: 221,
            mp: 60,
            map: MapId::new(7),
            cell: CellPos::new(5, 3),
            items: Box::new(ItemsSnapshot::default()),
            progress: Box::new(game_api::ProgressRecord {
                gold,
                ..game_api::ProgressRecord::default()
            }),
            save_version: 1,
        });
        let session = self
            .sim
            .enter(Login {
                account: AccountId::new(id),
                role,
                character: c(id),
                channel,
                region: Region::English,
            })
            .expect("the character enters");
        self.sim.received(session).expect("the session is open");
        session
    }

    fn exchange(&mut self, session: SessionId, lines: &[&str]) -> Vec<String> {
        self.sim.send(session, lines).expect("the session is open");
        self.sim.received(session).expect("the session is open")
    }

    fn received(&mut self, session: SessionId) -> Vec<String> {
        self.sim.received(session).expect("the session is open")
    }

    fn command(&mut self, name: &str, args: &str) -> String {
        self.sim
            .command(CH1, name, args, CommandCaller::Operator)
            .unwrap()
            .unwrap_or_else(|e| panic!("{name} {args}: {e}"))
    }

    fn stash(&mut self) -> Vec<(u16, u32, u16)> {
        let family = self.sim.realm_mut().families().get(FamilyId::new(1)).unwrap();
        family
            .stash
            .iter()
            .map(|(&slot, item)| (slot, item.vnum, item.amount))
            .collect()
    }

    /// A content version made by editing a text file, committed.
    fn commit(&mut self, path: &str, from: &str, to: &str) {
        let current = content();
        let text = String::from_utf8(current.source().file(path).unwrap().to_vec()).unwrap();
        assert!(text.contains(from), "{path} holds {from:?}");
        let mut changes = ChangeSet::new();
        changes.write(path, text.replacen(from, to, 1).into_bytes());
        let prepared = content::prepare(&current, changes).expect("the change set is valid");
        let (content, diff, _) = prepared.into_parts();
        self.sim.commit_content(Arc::new(content), Arc::new(diff)).unwrap();
    }
}

fn of<'a>(lines: &'a [String], header: &str) -> Vec<&'a str> {
    lines
        .iter()
        .filter(|line| line.split(' ').next() == Some(header))
        .map(String::as_str)
        .collect()
}

/// A warehouse slot holding `amount` of `vnum` (number `id`).
fn slot(slot: u16, id: u64, vnum: u32, amount: u16) -> StashSlot {
    let item = ItemInstance::new(ItemInstanceId::new(id), ItemVnum::new(vnum), amount);
    StashSlot {
        slot,
        item: Some(StashItem {
            id: ItemInstanceId::new(id),
            vnum,
            amount,
            stacks: true,
            reference: 0,
            data: item_text(&item),
        }),
    }
}

/// Review R1-7: on the sender's channel the speech and the blue line, on another the blue line with the channel;
/// nothing else.
#[test]
fn family_chat_reaches_each_channel_in_its_forms() {
    let mut world = World::new(hearth(&[], Vec::new()), &[CH1, CH2]);
    let ada = world.enter(1, "Ada", Role::Player, CH1, 0);
    let bo = world.enter(2, "Bo", Role::Player, CH1, 0);
    let cy = world.enter(3, "Cy", Role::Player, CH2, 0);
    world.received(ada);
    world.received(bo);
    world.received(cy);
    let own = world.exchange(ada, &[":hello all"]);
    let speech = ["spk 1 1 1 Ada hello all", "say 1 -1 6 [Ada]:hello all"];
    assert_eq!(own, speech);
    assert_eq!(world.received(bo), speech);
    assert_eq!(world.received(cy), ["say 1 -1 6 <Channel: 1>[Ada]:hello all"]);
}

/// Review R1-12: an invisible game master's family tag reaches itself only.
#[test]
fn an_invisible_game_masters_tag_stays_hidden() {
    let mut world = World::new(hearth(&[], Vec::new()), &[CH1]);
    let ada = world.enter(1, "Ada", Role::GameMaster, CH1, 0);
    let bo = world.enter(2, "Bo", Role::Player, CH1, 0);
    world.command("player.invisible", "state=on player=Ada");
    world.received(ada);
    world.received(bo);
    // Family experience: every member's level changes, each tag is drawn again.
    world.command("family.xp", "player=Ada amount=200");
    let seen = world.received(bo);
    let tags = of(&seen, "gidx");
    assert!(tags.iter().any(|t| t.starts_with("gidx 1 2 ")), "{seen:?}");
    assert!(!tags.iter().any(|t| t.starts_with("gidx 1 1 ")), "{seen:?}");
    let own = world.received(ada);
    assert!(of(&own, "gidx").iter().any(|t| t.starts_with("gidx 1 1 ")), "{own:?}");
}

/// Review R1-18: the members' lines of a notice count an offline member's hours from now.
#[test]
fn an_offline_members_hours_count_from_now() {
    let mut world = World::new(hearth(&[], Vec::new()), &[CH1]);
    let ada = world.enter(1, "Ada", Role::Player, CH1, 0);
    world.received(ada);
    world.sim.jump(2 * 3_600_000).unwrap();
    world.received(ada);
    let lines = world.exchange(ada, &["%Notice Hello all"]);
    let members = of(&lines, "gmbr");
    let cy = members[0]
        .split(' ')
        .find(|entry| entry.starts_with("3|"))
        .unwrap_or_else(|| panic!("{members:?}"));
    assert!(cy.ends_with("|2"), "two hours offline: {cy}");
}

/// Review R1-5: a withdrawal of more than one inventory slot holds is refused, nothing changes; within it, it goes.
#[test]
fn a_withdrawal_never_overfills_a_slot() {
    // 900 stacks to 10 in the inventory; the warehouse holds 20.
    let mut world = World::new(hearth(&[1282], vec![slot(0, 50, 900, 20)]), &[CH1]);
    let ada = world.enter(1, "Ada", Role::Player, CH1, 0);
    world.received(ada);
    let open = world.exchange(ada, &[&format!("n_run 1600 0 2 {SALIM}")]);
    assert_eq!(of(&open, "f_stash_all").len(), 1, "{open:?}");
    let lines = world.exchange(ada, &["f_withdraw 0 20"]);
    assert!(
        lines.contains(&"info You can take at most 10 of this item at once.".to_owned()),
        "{lines:?}"
    );
    assert!(of(&lines, "ivn").is_empty(), "{lines:?}");
    assert_eq!(world.stash(), [(0, 900, 20)]);
    let lines = world.exchange(ada, &["f_withdraw 0 10"]);
    assert_eq!(of(&lines, "ivn").len(), 1, "{lines:?}");
    assert_eq!(world.stash(), [(0, 900, 10)]);
}

/// Review R1-6: a warehouse action whose window closed before the realm answered changes nothing and shows nothing.
#[test]
fn a_closed_window_takes_nothing_out() {
    let mut world = World::new(hearth(&[1282], vec![slot(0, 50, 900, 5)]), &[CH1]);
    let ada = world.enter(1, "Ada", Role::Player, CH1, 0);
    world.received(ada);
    world.exchange(ada, &[&format!("n_run 1600 0 2 {SALIM}")]);
    let lines = world.exchange(ada, &["f_withdraw 0 5", "f_stash_end"]);
    assert!(
        lines.contains(&"info The family warehouse is closed.".to_owned()),
        "{lines:?}"
    );
    assert!(
        of(&lines, "ivn").is_empty() && of(&lines, "f_stash").is_empty(),
        "{lines:?}"
    );
    assert_eq!(world.stash(), [(0, 900, 5)]);
}

/// Review R1-9: Salim's button charges the shop row's own price; the shop's `buy` under a listing older than the
/// content lists again and buys nothing.
#[test]
fn salim_charges_the_rows_price_and_never_sells_under_an_old_listing() {
    let mut world = World::new(hearth(&[], Vec::new()), &[CH1]);
    let ada = world.enter(1, "Ada", Role::Player, CH1, 10_000);
    world.received(ada);
    world.exchange(ada, &[&format!("shopping 0 0 2 {SALIM}")]);
    world.commit("shops/7.toml", "{ item = 1282 }", "{ item = 1282, price = 77 }");
    world.received(ada);
    let lines = world.exchange(ada, &[&format!("buy 2 {SALIM} 2 1")]);
    assert_eq!(of(&lines, "n_inv").len(), 1, "listed again: {lines:?}");
    assert!(of(&lines, "gold").is_empty(), "{lines:?}");
    let lines = world.exchange(ada, &[&format!("n_run 1602 0 2 {SALIM}")]);
    assert!(lines.contains(&"gold 9923 0".to_owned()), "the row's price: {lines:?}");
}

/// Review R1-8: a reload of an upgrade item's `family_upgrade` reaches the members' summaries.
#[test]
fn an_upgrade_items_reload_reaches_the_summaries() {
    let mut world = World::new(hearth(&[1284], Vec::new()), &[CH1]);
    let ada = world.enter(1, "Ada", Role::Player, CH1, 0);
    world.received(ada);
    let before = world.command("family.inspect", "player=Ada");
    assert!(before.contains("\"capacity\":7,\"stash\":0"), "{before}");
    world.commit(
        "items/01.toml",
        "family_upgrade = { min_family_level = 2, kind = \"members\", level = 1 }",
        "family_upgrade = { min_family_level = 2, kind = \"warehouse\", level = 1 }",
    );
    let after = world.command("family.inspect", "player=Ada");
    assert!(after.contains("\"capacity\":5,\"stash\":3"), "{after}");
}

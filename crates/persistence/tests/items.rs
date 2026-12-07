//! The item suite: every backend gives these results (`docs/spec/items/instances.md` §4, `docs/spec/world/saves.md`).

use crate::support::{both_backends, hasher};
use ids::{AccountId, CharacterId, CharacterSlot, EquipSlot, Gender, HairColor, HairStyle, ItemInstanceId, ItemVnum};
use ids::{Pocket, Rarity};
use persistence::{
    Account, AccountStatus, Character, CharacterName, CharacterSnapshot, ClientPasswordDigest, IdRun, ItemEventKind,
    ItemLines, ItemPlace, ItemValues, LoginName, NewAccount, NewCharacter, NewItem, NewItemEvent, ReplaceAccount,
    RepoError, Repositories, Role, SaveCharacterError, StartingValues, StoredBonus, StoredItem, StoredOptionLine,
    StoredRuneLine, StoredRunes, StoredShell, StoredShellGrade, StoredShellLine, StoredTattoo, Timestamp,
};
use std::collections::BTreeSet;

both_backends!(
    a_new_character_gets_its_starting_items_numbered_and_logged,
    the_list_shows_worn_items_and_the_slot_every_item,
    a_save_replaces_the_item_rows_with_every_value,
    a_swap_of_two_items_is_one_save,
    an_event_carried_twice_is_stored_once,
    a_stale_save_writes_no_item_and_no_event,
    a_refused_save_writes_nothing,
    a_save_without_items_leaves_the_rows,
    tattoos_are_saved_in_extra,
    a_tattoo_change_is_an_event_of_no_item,
    item_numbers_are_never_handed_out_twice,
    items_are_counted_per_vnum_without_the_deleted,
    a_replacement_stores_its_items_as_a_fixture,
    a_refused_creation_stores_no_item,
    two_saves_carrying_one_new_number_never_both_commit,
);

fn t0() -> Timestamp {
    Timestamp::from_unix_micros(1_764_720_000_123_457)
}

async fn account(repos: &Repositories, name: &str) -> Account {
    let credential = hasher()
        .hash(&ClientPasswordDigest::from_password("password"))
        .await
        .expect("hashing");
    repos
        .accounts
        .create_account(NewAccount {
            login: LoginName::new(name).unwrap(),
            credential,
            role: Role::Player,
            status: AccountStatus::Active,
        })
        .await
        .expect("creating an account")
}

fn new_character(account: AccountId, index: u8, name: &str) -> NewCharacter {
    NewCharacter::new(
        account,
        CharacterSlot::new(index),
        CharacterName::new(name).unwrap(),
        (Gender::Male, HairStyle::A, HairColor::new(0)),
        &starting(),
    )
}

/// An adventurer with the reference server's base inventory (D77), as the lobby fills it from the content.
fn starting() -> StartingValues {
    let item = |place, vnum, amount| NewItem {
        place,
        values: ItemValues::new(ItemVnum::new(vnum), amount),
    };
    StartingValues {
        items: vec![
            item(ItemPlace::Worn(EquipSlot::MainWeapon), 1, 1),
            item(ItemPlace::Worn(EquipSlot::Armor), 12, 1),
            item(ItemPlace::Worn(EquipSlot::SecondaryWeapon), 8, 1),
            item(ItemPlace::Pocket(Pocket::Etc, 0), 2024, 10),
            item(ItemPlace::Pocket(Pocket::Etc, 1), 2081, 1),
        ],
        ..StartingValues::adventurer()
    }
}

async fn created(repos: &Repositories, name: &str) -> Character {
    let owner = account(repos, name).await;
    repos
        .characters
        .create_character(new_character(owner.id, 0, name))
        .await
        .unwrap()
}

async fn read(repos: &Repositories, character: &Character) -> Character {
    repos
        .characters
        .character_in_slot(character.account, character.slot)
        .await
        .unwrap()
        .expect("stored")
}

fn snapshot(character: &Character, items: Vec<StoredItem>, events: Vec<NewItemEvent>) -> CharacterSnapshot {
    CharacterSnapshot {
        items: Some(items),
        events,
        ..CharacterSnapshot::of_stats(character.id, character.stats.clone())
    }
}

fn event(key: (u64, u32), item: ItemInstanceId, kind: ItemEventKind, source: &str) -> NewItemEvent {
    NewItemEvent {
        key,
        at: t0(),
        kind,
        item: Some(item),
        vnum: ItemVnum::new(4129),
        amount: 1,
        source: source.to_owned(),
        detail: Some(r#"{"rarity": 7}"#.to_owned()),
    }
}

/// An item with every value set.
fn full_item(id: ItemInstanceId, bound_to: CharacterId) -> StoredItem {
    StoredItem {
        id,
        place: ItemPlace::Pocket(Pocket::Equipment, 47),
        values: ItemValues {
            vnum: ItemVnum::new(4129),
            amount: 1,
            rarity: Rarity::MIN,
            upgrade: 13,
            bound_to: Some(bound_to),
            expires_at: Some(Timestamp::from_unix_micros(1_900_000_000_000_001)),
            lines: ItemLines {
                bonus: StoredBonus {
                    min_damage: 12,
                    max_damage: 30,
                    hit_rate: -4,
                    ..StoredBonus::default()
                },
                shell: Some(StoredShell {
                    level: 90,
                    lines: vec![
                        StoredShellLine {
                            grade: StoredShellGrade::Pvp,
                            option: 1,
                            value: 180,
                            weight: 2,
                        },
                        StoredShellLine {
                            grade: StoredShellGrade::C,
                            option: 9,
                            value: 12,
                            weight: 0,
                        },
                    ],
                    last: Some(0),
                    solvent_used: true,
                }),
                runes: Some(StoredRunes {
                    level: 21,
                    lines: vec![StoredRuneLine { rune: 7, tier: 3 }],
                    ruined: true,
                    solvent_used: false,
                }),
                cellons: vec![StoredOptionLine { option: 0, value: 400 }],
                fairy_rate: Some(9),
                specialist: Some(persistence::StoredSpecialist {
                    level: 99,
                    xp: 7,
                    points: [410, 0, 1, 2],
                    wings: 12,
                    destroyed: true,
                    perfections: 40,
                    perfection: [50, 0, 3, 4, 1, 1, 1, 1],
                    gem_element: Some(2),
                    wings_look: 7,
                }),
                partner: None,
                fixed: true,
                charges: Some(3),
                resistances: [4, 4, 0, -1],
                original: Some(28),
            },
        },
    }
}

/// The events of an item, without their times (the creation's are the store's clock).
async fn events_of(
    repos: &Repositories,
    item: ItemInstanceId,
) -> Vec<(CharacterId, (u64, u32), ItemEventKind, String)> {
    repos
        .items
        .item_events(item)
        .await
        .unwrap()
        .into_iter()
        .map(|stored| {
            (
                stored.character,
                stored.event.key,
                stored.event.kind,
                stored.event.source,
            )
        })
        .collect()
}

async fn fresh_id(repos: &Repositories) -> ItemInstanceId {
    let runs = repos.items.reserve_item_ids(1).await.unwrap();
    assert_eq!(runs.len(), 1);
    runs[0].first
}

/// D77: the reference server's base inventory, as rows numbered from the sequence, each logged as created.
async fn a_new_character_gets_its_starting_items_numbered_and_logged(repos: Repositories) {
    let hero = created(&repos, "Hero").await;
    let places: Vec<(ItemPlace, u32, u16)> = hero
        .items
        .iter()
        .map(|item| (item.place, item.values.vnum.get(), item.values.amount))
        .collect();
    assert_eq!(
        places,
        [
            (ItemPlace::Pocket(Pocket::Etc, 0), 2024, 10),
            (ItemPlace::Pocket(Pocket::Etc, 1), 2081, 1),
            (ItemPlace::Worn(EquipSlot::MainWeapon), 1, 1),
            (ItemPlace::Worn(EquipSlot::Armor), 12, 1),
            (ItemPlace::Worn(EquipSlot::SecondaryWeapon), 8, 1),
        ]
    );
    let ids: BTreeSet<ItemInstanceId> = hero.items.iter().map(|item| item.id).collect();
    assert_eq!(ids.len(), 5);
    assert_eq!(read(&repos, &hero).await, hero);
    for item in &hero.items {
        let events = events_of(&repos, item.id).await;
        assert_eq!(events.len(), 1);
        let (character, (version, _), kind, source) = &events[0];
        assert_eq!(
            (*character, *version, *kind, source.as_str()),
            (hero.id, 0, ItemEventKind::Created, "start")
        );
    }
}

async fn the_list_shows_worn_items_and_the_slot_every_item(repos: Repositories) {
    let hero = created(&repos, "Hero").await;
    let listed = repos.characters.list_characters(hero.account).await.unwrap();
    assert_eq!(listed.len(), 1);
    let worn: Vec<ItemPlace> = listed[0].items.iter().map(|item| item.place).collect();
    assert_eq!(
        worn,
        [
            ItemPlace::Worn(EquipSlot::MainWeapon),
            ItemPlace::Worn(EquipSlot::Armor),
            ItemPlace::Worn(EquipSlot::SecondaryWeapon),
        ]
    );
    assert_eq!(read(&repos, &hero).await.items.len(), 5);
}

async fn a_save_replaces_the_item_rows_with_every_value(repos: Repositories) {
    let hero = created(&repos, "Hero").await;
    let other = created(&repos, "Other").await;
    let mut items = hero.items.clone();
    // One taken off into the equipment pocket, one destroyed, one new with every value set.
    let destroyed = items.remove(0);
    let armour = items
        .iter_mut()
        .find(|item| item.place == ItemPlace::Worn(EquipSlot::Armor))
        .unwrap();
    armour.place = ItemPlace::Pocket(Pocket::Equipment, 3);
    armour.values.upgrade = 7;
    let new = full_item(fresh_id(&repos).await, other.id);
    items.push(new.clone());
    let events = vec![
        event((1, 0), destroyed.id, ItemEventKind::Destroyed, "client b_i"),
        event((1, 1), new.id, ItemEventKind::Created, "command item.create by 1"),
    ];
    repos
        .characters
        .save_character(snapshot(&hero, items.clone(), events), 1)
        .await
        .unwrap();

    let stored = read(&repos, &hero).await;
    items.sort_by_key(|item| item.place);
    assert_eq!(stored.items, items);
    assert_eq!(stored.save_version, 1);
    assert_eq!(
        events_of(&repos, destroyed.id).await.last(),
        Some(&(hero.id, (1, 0), ItemEventKind::Destroyed, "client b_i".to_owned()))
    );
    let logged = repos.items.item_events(new.id).await.unwrap();
    assert_eq!(logged.len(), 1);
    assert_eq!(logged[0].event.at, t0());
    let detail: serde_json::Value = serde_json::from_str(logged[0].event.detail.as_deref().unwrap()).unwrap();
    assert_eq!(detail, serde_json::json!({ "rarity": 7 }));
}

/// Two items trade places in one save: the one-item-per-place rule holds at the end of the save, not row by row.
async fn a_swap_of_two_items_is_one_save(repos: Repositories) {
    let hero = created(&repos, "Hero").await;
    let mut items = hero.items.clone();
    let [a, b] = [
        ItemPlace::Worn(EquipSlot::MainWeapon),
        ItemPlace::Worn(EquipSlot::SecondaryWeapon),
    ];
    for item in &mut items {
        if item.place == a {
            item.place = b;
        } else if item.place == b {
            item.place = a;
        }
    }
    repos
        .characters
        .save_character(snapshot(&hero, items.clone(), Vec::new()), 1)
        .await
        .unwrap();
    items.sort_by_key(|item| item.place);
    assert_eq!(read(&repos, &hero).await.items, items);
}

/// `docs/spec/world/saves.md` §4: a snapshot carries every event not known to be stored, so a later one may carry an
/// event an earlier stored one did; it is stored once.
async fn an_event_carried_twice_is_stored_once(repos: Repositories) {
    let hero = created(&repos, "Hero").await;
    let item = hero.items[0].id;
    let first = event((3, 0), item, ItemEventKind::Changed, "command item.shell by 1");
    let second = event((4, 0), item, ItemEventKind::Changed, "command item.runes by 1");
    let items = hero.items.clone();
    repos
        .characters
        .save_character(snapshot(&hero, items.clone(), vec![first.clone()]), 3)
        .await
        .unwrap();
    repos
        .characters
        .save_character(snapshot(&hero, items, vec![first, second]), 4)
        .await
        .unwrap();
    let keys: Vec<(u64, u32)> = events_of(&repos, item).await.into_iter().map(|e| e.1).collect();
    assert_eq!(keys[1..], [(3, 0), (4, 0)]);
    assert_eq!(keys[0].0, 0, "the creation");
}

/// Plan §9 and D67: a save whose version is not above the stored one writes nothing: no core column, no item row, no
/// event.
async fn a_stale_save_writes_no_item_and_no_event(repos: Repositories) {
    let hero = created(&repos, "Hero").await;
    repos
        .characters
        .save_character(snapshot(&hero, hero.items.clone(), Vec::new()), 5)
        .await
        .unwrap();
    let before = read(&repos, &hero).await;
    let mut stale = snapshot(
        &hero,
        Vec::new(),
        vec![event((4, 0), hero.items[0].id, ItemEventKind::Destroyed, "x")],
    );
    stale.stats.gold = 99;
    for version in [5, 4] {
        let refused = repos.characters.save_character(stale.clone(), version).await;
        assert!(matches!(refused, Err(SaveCharacterError::Stale)), "{refused:?}");
    }
    assert_eq!(read(&repos, &hero).await, before);
    assert_eq!(events_of(&repos, hero.items[0].id).await.len(), 1, "only the creation");
}

/// Values that cannot be stored refuse the whole save: nothing of it is written.
async fn a_refused_save_writes_nothing(repos: Repositories) {
    let hero = created(&repos, "Hero").await;
    let other = created(&repos, "Other").await;
    let before = read(&repos, &hero).await;
    let unstorable = |column: &'static str| move |result: Result<(), SaveCharacterError>| matches!(result, Err(SaveCharacterError::Repo(RepoError::Unstorable { column: c })) if c == column);
    // An item of another character.
    let mut foreign = hero.items.clone();
    foreign.push(StoredItem {
        place: ItemPlace::Pocket(Pocket::Main, 9),
        ..other.items[0].clone()
    });
    // Two items in one place, one number twice, a slot beyond the pocket, an amount of 0.
    let mut twice_placed = hero.items.clone();
    twice_placed[1].place = twice_placed[0].place;
    let mut twice_numbered = hero.items.clone();
    twice_numbered[1].id = twice_numbered[0].id;
    let mut beyond = hero.items.clone();
    beyond[0].place = ItemPlace::Pocket(Pocket::Etc, 48);
    let mut empty = hero.items.clone();
    empty[0].values.amount = 0;
    // Bound to a character that does not exist.
    let mut unbound = hero.items.clone();
    unbound[0].values.bound_to = Some(CharacterId::new(999_999));
    let cases = [
        (foreign, Vec::new(), "items.id"),
        (twice_placed, Vec::new(), "items.place"),
        (twice_numbered, Vec::new(), "items.id"),
        (beyond, Vec::new(), "items.slot"),
        (empty, Vec::new(), "items.amount"),
        (unbound, Vec::new(), "items.bound_to"),
    ];
    for (items, events, column) in cases {
        let result = repos.characters.save_character(snapshot(&hero, items, events), 1).await;
        assert!(unstorable(column)(result), "{column}");
    }
    let mut bad_detail = event((1, 0), hero.items[0].id, ItemEventKind::Changed, "x");
    bad_detail.detail = Some("[1, 2]".to_owned());
    let result = repos
        .characters
        .save_character(snapshot(&hero, hero.items.clone(), vec![bad_detail]), 1)
        .await;
    assert!(unstorable("item_events.detail")(result));
    assert_eq!(read(&repos, &hero).await, before);
    assert_eq!(read(&repos, &other).await.items, other.items);
}

async fn a_save_without_items_leaves_the_rows(repos: Repositories) {
    let hero = created(&repos, "Hero").await;
    let mut stats = hero.stats.clone();
    stats.gold = 5;
    repos
        .characters
        .save_character(CharacterSnapshot::of_stats(hero.id, stats.clone()), 1)
        .await
        .unwrap();
    let stored = read(&repos, &hero).await;
    assert_eq!((stored.stats, stored.items), (stats, hero.items));
}

async fn tattoos_are_saved_in_extra(repos: Repositories) {
    let hero = created(&repos, "Hero").await;
    assert_eq!(hero.stats.extra.tattoos, [None, None]);
    let mut stats = hero.stats.clone();
    stats.extra.tattoos = [None, Some(StoredTattoo { skill: 700, level: 9 })];
    repos
        .characters
        .save_character(CharacterSnapshot::of_stats(hero.id, stats.clone()), 1)
        .await
        .unwrap();
    assert_eq!(read(&repos, &hero).await.stats, stats);
}

/// PR #12 P2 (`instances.md` §4): a tattoo change is an item event of kind `tattoo` and no item, saved with the
/// tattoos under the same version guard and stored once by its key; an item's event without an item, or a tattoo
/// event with one, cannot be stored.
async fn a_tattoo_change_is_an_event_of_no_item(repos: Repositories) {
    let hero = created(&repos, "Hero").await;
    let mut stats = hero.stats.clone();
    stats.extra.tattoos = [Some(StoredTattoo { skill: 700, level: 9 }), None];
    let tattoo = NewItemEvent {
        key: (2, 0),
        at: t0(),
        kind: ItemEventKind::Tattoo,
        item: None,
        vnum: ItemVnum::new(4200),
        amount: 1,
        source: "command player.tattoo by 1".to_owned(),
        detail: Some(r#"{"slot":0,"before":null,"after":{"skill":700,"level":9}}"#.to_owned()),
    };
    let save = |version: u64, events: Vec<NewItemEvent>| {
        let snapshot = CharacterSnapshot {
            items: Some(hero.items.clone()),
            events,
            ..CharacterSnapshot::of_stats(hero.id, stats.clone())
        };
        let repos = repos.clone();
        async move { repos.characters.save_character(snapshot, version).await }
    };
    save(2, vec![tattoo.clone()]).await.unwrap();
    // A retry of the save carries it again (a later snapshot too): stored once.
    save(3, vec![tattoo.clone()]).await.unwrap();
    // A stale save writes no event.
    let mut stale = tattoo.clone();
    stale.key = (1, 0);
    assert!(matches!(save(1, vec![stale]).await, Err(SaveCharacterError::Stale)));
    let stored = repos.items.tattoo_events(hero.id).await.unwrap();
    assert_eq!(stored.len(), 1, "{stored:?}");
    assert_eq!(stored[0].character, hero.id);
    let got = &stored[0].event;
    assert_eq!(
        (got.key, got.kind, got.item, got.vnum, got.amount, got.source.as_str()),
        (
            (2, 0),
            ItemEventKind::Tattoo,
            None,
            ItemVnum::new(4200),
            1,
            "command player.tattoo by 1"
        )
    );
    let detail: serde_json::Value = serde_json::from_str(got.detail.as_deref().unwrap()).unwrap();
    assert_eq!(
        detail,
        serde_json::json!({ "slot": 0, "before": null, "after": { "skill": 700, "level": 9 } })
    );
    assert_eq!(read(&repos, &hero).await.stats.extra.tattoos, stats.extra.tattoos);
    // Not an item's history, and no other character's.
    assert!(
        events_of(&repos, hero.items[0].id)
            .await
            .iter()
            .all(|e| e.2 != ItemEventKind::Tattoo)
    );
    let other = created(&repos, "Other").await;
    assert_eq!(repos.items.tattoo_events(other.id).await.unwrap(), []);
    // The kind and the item go together.
    let mut with_item = tattoo.clone();
    with_item.key = (5, 0);
    with_item.item = Some(hero.items[0].id);
    let mut without_item = event((5, 0), hero.items[0].id, ItemEventKind::Changed, "x");
    without_item.item = None;
    for wrong in [with_item, without_item] {
        let result = save(5, vec![wrong]).await;
        assert!(
            matches!(
                result,
                Err(SaveCharacterError::Repo(RepoError::Unstorable {
                    column: "item_events.item_id"
                }))
            ),
            "{result:?}"
        );
    }
    assert_eq!(repos.items.tattoo_events(hero.id).await.unwrap().len(), 1);
}

/// D66: blocks of numbers, never one number twice, whoever takes them and in whatever order; the starting items of
/// a new character take theirs from the same sequence.
async fn item_numbers_are_never_handed_out_twice(repos: Repositories) {
    assert_eq!(repos.items.reserve_item_ids(0).await.unwrap(), []);
    let mut tasks = Vec::new();
    for _ in 0..4 {
        let repos = repos.clone();
        tasks.push(tokio::spawn(async move {
            repos.items.reserve_item_ids(1024).await.unwrap()
        }));
    }
    let mut seen = BTreeSet::new();
    for task in tasks {
        let runs: Vec<IdRun> = task.await.unwrap();
        assert_eq!(runs.iter().map(|run| u64::from(run.count)).sum::<u64>(), 1024);
        assert!(
            runs.windows(2).all(|pair| pair[0].first < pair[1].first),
            "ascending runs"
        );
        for run in runs {
            for n in 0..u64::from(run.count) {
                assert!(seen.insert(run.first.get() + n), "a number twice");
            }
        }
    }
    let hero = created(&repos, "Hero").await;
    for item in hero.items {
        assert!(seen.insert(item.id.get()), "a starting item took a reserved number");
    }
    assert!(!seen.contains(&0));
}

async fn items_are_counted_per_vnum_without_the_deleted(repos: Repositories) {
    let first = created(&repos, "First").await;
    created(&repos, "Second").await;
    let gone = created(&repos, "Gone").await;
    repos
        .characters
        .delete_character(gone.account, gone.slot, t0())
        .await
        .unwrap();
    let vnums = [12, 2024, 1, 2024, 5].map(ItemVnum::new);
    let counted = repos.items.count_by_vnum(&vnums).await.unwrap();
    assert_eq!(
        counted,
        [(ItemVnum::new(1), 2), (ItemVnum::new(12), 2), (ItemVnum::new(2024), 2)],
        "ascending, a vnum listed twice counted once, the deleted character's and the absent left out"
    );
    assert_eq!(repos.items.count_by_vnum(&[]).await.unwrap(), []);
    let _ = first;
}

async fn a_replacement_stores_its_items_as_a_fixture(repos: Repositories) {
    let owner = account(&repos, "owner").await;
    let mut geared = new_character(owner.id, 0, "Geared");
    geared.items = vec![NewItem {
        place: ItemPlace::Worn(EquipSlot::Fairy),
        values: ItemValues {
            rarity: Rarity::new(8).unwrap(),
            ..ItemValues::new(ItemVnum::new(800), 1)
        },
    }];
    let replaced = repos
        .characters
        .replace_characters(ReplaceAccount::Existing(owner.id), vec![geared], 2, t0())
        .await
        .unwrap();
    let stored = &replaced.characters[0];
    assert_eq!(stored.items.len(), 1);
    assert_eq!(stored.items[0].values.rarity.get(), 8);
    assert_eq!(&read(&repos, stored).await, stored);
    assert_eq!(
        events_of(&repos, stored.items[0].id).await,
        [(stored.id, (0, 0), ItemEventKind::Created, "fixture".to_owned())]
    );
}

async fn a_refused_creation_stores_no_item(repos: Repositories) {
    let owner = account(&repos, "owner").await;
    repos
        .characters
        .create_character(new_character(owner.id, 0, "Taken"))
        .await
        .unwrap();
    let counted = |repos: Repositories| async move { repos.items.count_by_vnum(&[ItemVnum::new(1)]).await.unwrap() };
    assert_eq!(counted(repos.clone()).await, [(ItemVnum::new(1), 1)]);
    for (slot, name) in [(0, "Other"), (1, "taken")] {
        assert!(
            repos
                .characters
                .create_character(new_character(owner.id, slot, name))
                .await
                .is_err()
        );
    }
    // A starting item bound to a character is refused before anything is stored.
    let mut bound = new_character(owner.id, 2, "Bound");
    bound.items[0].values.bound_to = Some(CharacterId::new(1));
    assert!(repos.characters.create_character(bound).await.is_err());
    assert_eq!(counted(repos).await, [(ItemVnum::new(1), 1)]);
}

/// Y1: two characters' saves carrying the same unused number at the same time: exactly one commits, and the other is
/// refused whole (no version, no event), whatever the order the database runs them in.
async fn two_saves_carrying_one_new_number_never_both_commit(repos: Repositories) {
    let first = created(&repos, "First").await;
    let second = created(&repos, "Second").await;
    for round in 0..8_u64 {
        let id = fresh_id(&repos).await;
        let mut item = full_item(id, first.id);
        item.values.bound_to = None;
        let save = |character: &Character, source: &'static str| {
            let mut items = character.items.clone();
            items.push(item.clone());
            let events = vec![event((round + 1, 0), id, ItemEventKind::Created, source)];
            let repos = repos.clone();
            let snapshot = snapshot(character, items, events);
            tokio::spawn(async move { repos.characters.save_character(snapshot, round + 1).await })
        };
        let (a, b) = (save(&first, "first"), save(&second, "second"));
        let results = [a.await.unwrap(), b.await.unwrap()];
        let won: Vec<bool> = results.iter().map(Result::is_ok).collect();
        assert_eq!(won.iter().filter(|&&w| w).count(), 1, "round {round}: {results:?}");
        let loser = results.iter().find(|r| r.is_err()).unwrap();
        assert!(
            matches!(
                loser,
                Err(SaveCharacterError::Repo(RepoError::Unstorable { column: "items.id" }))
            ),
            "{loser:?}"
        );
        let (winner, lost) = if won[0] { (&first, &second) } else { (&second, &first) };
        let owners: Vec<CharacterId> = events_of(&repos, id).await.into_iter().map(|e| e.0).collect();
        assert_eq!(owners, [winner.id], "only the winner's event");
        assert!(read(&repos, winner).await.items.iter().any(|i| i.id == id));
        let stored = read(&repos, lost).await;
        assert!(stored.items.iter().all(|i| i.id != id));
        // The loser's version was not taken: the same version saves now.
        let retry = CharacterSnapshot::of_stats(lost.id, stored.stats.clone());
        repos.characters.save_character(retry, round + 1).await.unwrap();
    }
}

/// A partner's places are `200 + slot × 8 + part` with `slot` 0 (migration 0005); every code of the schema reads back
/// as the place it was written from, and the codes between parts or beyond the last partner name none.
#[test]
fn partner_places_round_trip_through_their_columns() {
    use ids::PartnerPart;
    for mate in [0, 1, 31] {
        for &part in PartnerPart::ALL {
            let place = ItemPlace::Partner { mate, part };
            let (code, slot) = place.columns();
            assert_eq!(code, 200 + i16::from(mate) * 8 + i16::from(part.code()));
            assert_eq!(slot, 0);
            assert_eq!(ItemPlace::from_columns(code, slot), Some(place));
            assert!(place.exists());
        }
    }
    assert_eq!(ItemPlace::from_columns(205, 0), None, "part 5 is none");
    assert_eq!(ItemPlace::from_columns(200, 1), None, "a partner place has slot 0");
    assert_eq!(
        ItemPlace::from_columns(200 + 32 * 8, 0),
        None,
        "beyond the last partner slot"
    );
    assert!(
        !ItemPlace::Partner {
            mate: 32,
            part: PartnerPart::Weapon
        }
        .exists()
    );
    assert!(
        ItemPlace::Worn(EquipSlot::MiniPet)
            < ItemPlace::Partner {
                mate: 0,
                part: PartnerPart::Weapon
            }
    );
}

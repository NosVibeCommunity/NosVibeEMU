//! Creating and deleting characters (`docs/spec/characters/selection.md`).

use crate::support::{assert_no_answer, both_backends, info, new_adventurer, server, server_with, texts};
use ids::{CharacterSlot, Class, EquipSlot, Gender, HairColor, HairStyle, Pocket};
use persistence::{AccountStatus, CharacterName, ItemPlace, NewCharacter, Repositories, Role, StartingValues};
use std::time::Duration;
use testkit::harness::synthetic_content;

both_backends!(
    a_new_character_appears_in_the_list,
    names_must_have_3_to_14_allowed_characters,
    game_masters_names_may_be_any_length,
    forbidden_words_are_refused_with_the_word,
    a_taken_name_is_refused_without_case,
    a_second_creation_waits_for_the_cooldown,
    a_refused_creation_does_not_start_the_cooldown,
    refusals_without_a_dialog_answer_nothing,
    a_martial_artist_needs_a_level_80_character,
    deleting_needs_the_password_and_a_character,
    a_hidden_hat_shows_as_0,
    a_new_character_starts_with_the_contents_items,
);

async fn a_new_character_appears_in_the_list(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let (mut client, _) = server.enter("alice", "secret").await.unwrap();
    client.send("Char_NEW Hero 2 1 1 5").await.unwrap();
    assert_eq!(
        client.character_list().await.unwrap(),
        [new_adventurer(2, "Hero", 1, 1, 5)]
    );
    client.send("Char_NEW Other 0 0 0 9").await.unwrap();
    assert_eq!(
        client.character_list().await.unwrap(),
        [new_adventurer(0, "Other", 0, 0, 9), new_adventurer(2, "Hero", 1, 1, 5)]
    );
}

async fn names_must_have_3_to_14_allowed_characters(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let (mut client, _) = server.enter("alice", "secret").await.unwrap();
    let invalid = info(&texts().invalid_name);
    for name in ["ab", "abcdefghijklmno", "Héro", "a.b.c"] {
        client.send(&format!("Char_NEW {name} 0 0 0 0")).await.unwrap();
        assert_eq!(client.recv().await.unwrap(), invalid, "{name}");
    }
    client.send("Char_NEW abcdefghijklmn 0 0 0 0").await.unwrap();
    assert_eq!(client.character_list().await.unwrap().len(), 1);
    client.send("Char_NEW a_b-c*1 1 0 0 0").await.unwrap();
    assert_eq!(client.character_list().await.unwrap().len(), 2);
}

async fn game_masters_names_may_be_any_length(repos: Repositories) {
    let server = server(repos).await;
    server
        .account_with("gm", "secret", Role::TrialGameMaster, AccountStatus::Active)
        .await;
    let (mut client, _) = server.enter("gm", "secret").await.unwrap();
    client.send("Char_NEW GM 0 0 0 0").await.unwrap();
    assert_eq!(client.character_list().await.unwrap().len(), 1);
    client.send("Char_NEW AVeryLongGameMasterName 1 0 0 0").await.unwrap();
    assert_eq!(client.character_list().await.unwrap().len(), 2);
}

async fn forbidden_words_are_refused_with_the_word(repos: Repositories) {
    let server = server_with(repos, |c| c.forbidden_names = vec!["admin".into()]).await;
    server.account("alice", "secret").await;
    server
        .account_with("gm", "secret", Role::GameMaster, AccountStatus::Active)
        .await;
    let (mut client, _) = server.enter("alice", "secret").await.unwrap();
    client.send("Char_NEW TheAdMiN 0 0 0 0").await.unwrap();
    assert_eq!(client.recv().await.unwrap(), info(&texts().forbidden("admin")));
    let (mut gm, _) = server.enter("gm", "secret").await.unwrap();
    gm.send("Char_NEW TheAdMiN 0 0 0 0").await.unwrap();
    assert_eq!(gm.character_list().await.unwrap().len(), 1);
}

async fn a_taken_name_is_refused_without_case(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    server.account("bob", "secret").await;
    let (mut alice, _) = server.enter("alice", "secret").await.unwrap();
    alice.send("Char_NEW Hero 0 0 0 0").await.unwrap();
    alice.character_list().await.unwrap();
    let (mut bob, _) = server.enter("bob", "secret").await.unwrap();
    bob.send("Char_NEW hERO 0 0 0 0").await.unwrap();
    assert_eq!(bob.recv().await.unwrap(), info(&texts().name_taken));
}

async fn a_second_creation_waits_for_the_cooldown(repos: Repositories) {
    let server = server_with(repos, |c| c.creation_cooldown = Duration::from_secs(20 * 60)).await;
    server.account("alice", "secret").await;
    let (mut client, _) = server.enter("alice", "secret").await.unwrap();
    client.send("Char_NEW Hero 0 0 0 0").await.unwrap();
    client.character_list().await.unwrap();
    client.send("Char_NEW Second 1 0 0 0").await.unwrap();
    assert_eq!(client.recv().await.unwrap(), info(&texts().cooldown(20)));
}

/// The cooldown is taken before the insert and given back when the insert certainly stored nothing
/// (`docs/spec/characters/selection.md` §3.1).
async fn a_refused_creation_does_not_start_the_cooldown(repos: Repositories) {
    let server = server_with(repos, |c| c.creation_cooldown = Duration::from_secs(20 * 60)).await;
    server.account("alice", "secret").await;
    server.account("bob", "secret").await;
    let (mut alice, _) = server.enter("alice", "secret").await.unwrap();
    alice.send("Char_NEW Hero 0 0 0 0").await.unwrap();
    alice.character_list().await.unwrap();
    let (mut bob, _) = server.enter("bob", "secret").await.unwrap();
    bob.send("Char_NEW hERO 0 0 0 0").await.unwrap();
    assert_eq!(bob.recv().await.unwrap(), info(&texts().name_taken));
    bob.send("Char_NEW Other 0 0 0 0").await.unwrap();
    assert_eq!(bob.character_list().await.unwrap().len(), 1);
}

async fn refusals_without_a_dialog_answer_nothing(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let (mut client, _) = server.enter("alice", "secret").await.unwrap();
    client.send("Char_NEW Hero 0 0 0 0").await.unwrap();
    client.character_list().await.unwrap();
    for packet in [
        // The slot is taken.
        "Char_NEW Other 0 0 0 0",
        // No such slot.
        "Char_NEW Other 4 0 0 0",
        // Hair colour 10, hair style gel.
        "Char_NEW Other 1 0 0 10",
        "Char_NEW Other 1 0 2 0",
        // Gender 2 does not decode.
        "Char_NEW Other 1 2 0 0",
        // Missing fields.
        "Char_NEW Other",
        // Unknown packets and `game_start` before a selection.
        "c_close 1",
        "game_start",
    ] {
        client.send(packet).await.unwrap();
        assert_no_answer(&mut client).await;
    }
}

async fn a_martial_artist_needs_a_level_80_character(repos: Repositories) {
    let server = server(repos.clone()).await;
    let id = server.account("alice", "secret").await;
    let (mut client, _) = server.enter("alice", "secret").await.unwrap();
    // No character at all, then one below level 80.
    client.send("Char_NEW_JOB Fighter 1 0 0 0 1").await.unwrap();
    assert_no_answer(&mut client).await;
    client.send("Char_NEW Hero 0 0 0 0").await.unwrap();
    client.character_list().await.unwrap();
    client.send("Char_NEW_JOB Fighter 1 0 0 0 1").await.unwrap();
    assert_no_answer(&mut client).await;

    let mut start = StartingValues::adventurer();
    start.stats.level = 80;
    repos
        .characters
        .create_character(NewCharacter::new(
            id,
            CharacterSlot::new(2),
            CharacterName::new("Veteran").unwrap(),
            (Gender::Male, HairStyle::A, HairColor::new(0)),
            &start,
        ))
        .await
        .unwrap();
    client.send("Char_NEW_JOB Fighter 1 1 1 3 4").await.unwrap();
    let list = client.character_list().await.unwrap();
    assert_eq!(list.len(), 3);
    // Slot 1: class 4 (martial artist), level 81, job level 55.
    let fighter = list.iter().find(|l| l.starts_with("clist 1 ")).unwrap();
    assert!(fighter.starts_with("clist 1 Fighter 0 1 1 3 0 4 81 0 "), "{fighter}");
    assert!(fighter.contains(" 55 1 1 "), "{fighter}");
    // One martial artist per account.
    client.send("Char_NEW_JOB Second 3 0 0 0 1").await.unwrap();
    assert_no_answer(&mut client).await;
}

async fn deleting_needs_the_password_and_a_character(repos: Repositories) {
    let server = server(repos.clone()).await;
    let id = server.account("alice", "secret").await;
    let (mut client, _) = server.enter("alice", "secret").await.unwrap();
    client.send("Char_NEW Hero 0 0 0 0").await.unwrap();
    client.character_list().await.unwrap();
    client.send("Char_DEL 0 wrong").await.unwrap();
    assert_eq!(client.recv().await.unwrap(), info(&texts().wrong_password));
    client.send("Char_DEL 1 secret").await.unwrap();
    assert_eq!(client.recv().await.unwrap(), info(&texts().no_character));
    client.send("Char_DEL 7 secret").await.unwrap();
    assert_eq!(client.recv().await.unwrap(), info(&texts().no_character));
    // Review R1-16: a character whose saves are not settled is not deleted yet.
    let hero = repos
        .characters
        .character_in_slot(id, CharacterSlot::new(0))
        .await
        .unwrap()
        .unwrap()
        .id;
    server.world.set_unsettled(hero, true);
    client.send("Char_DEL 0 secret").await.unwrap();
    assert_eq!(client.recv().await.unwrap(), info(&texts().deletion_failed));
    assert!(
        repos
            .characters
            .character_in_slot(id, CharacterSlot::new(0))
            .await
            .unwrap()
            .is_some(),
        "still there"
    );
    server.world.set_unsettled(hero, false);
    // Review R1-2: a family's head is not deleted (the family would be left without one).
    server.world.set_family_head(hero, true);
    client.send("Char_DEL 0 secret").await.unwrap();
    assert_eq!(client.recv().await.unwrap(), info(&texts().deletion_family_head));
    server.world.set_family_head(hero, false);
    // Review R1-5: nor a seller with bazaar listings (they would stay buyable, their gold stranded).
    server.world.set_bazaar_seller(hero, true);
    client.send("Char_DEL 0 secret").await.unwrap();
    assert_eq!(client.recv().await.unwrap(), info(&texts().deletion_bazaar_listings));
    server.world.set_bazaar_seller(hero, false);
    client.send("Char_DEL 0 secret").await.unwrap();
    assert!(client.character_list().await.unwrap().is_empty());
    // The name is free again.
    client.send("Char_NEW Hero 3 0 0 0").await.unwrap();
    assert_eq!(client.character_list().await.unwrap().len(), 1);
}

async fn a_hidden_hat_shows_as_0(repos: Repositories) {
    let server = server(repos.clone()).await;
    let id = server.account("alice", "secret").await;
    let mut start = StartingValues::adventurer();
    start
        .stats
        .extra
        .options
        .set(persistence::CharacterOptions::HIDE_HAT, true);
    start.items = runtime::fixture::starting_items(&synthetic_content(), Class::Adventurer).unwrap();
    repos
        .characters
        .create_character(NewCharacter::new(
            id,
            CharacterSlot::new(0),
            CharacterName::new("Hatless").unwrap(),
            (Gender::Female, HairStyle::B, HairColor::new(1)),
            &start,
        ))
        .await
        .unwrap();
    let (_client, list) = server.enter("alice", "secret").await.unwrap();
    assert_eq!(list.len(), 1);
    // The hat and costume hat show as 0; the rest of its starting set as worn (armour 12, weapon 1, secondary 8).
    assert!(list[0].contains(" 0.12.1.8.-1.-1.-1.0 "), "{}", list[0]);
}

/// D77, task 4.7: a new character's items are the content's `start.items` of its class (the synthetic `world.toml`:
/// an adventurer wears weapon 1, armour 12 and secondary weapon 8 and carries 6 of item 1002; a martial artist
/// carries the tattoo design 901), not defaults in code.
async fn a_new_character_starts_with_the_contents_items(repos: Repositories) {
    let server = server(repos.clone()).await;
    let id = server.account("alice", "secret").await;
    let (mut client, _) = server.enter("alice", "secret").await.unwrap();
    client.send("Char_NEW Hero 0 0 0 0").await.unwrap();
    client.character_list().await.unwrap();
    let hero = repos
        .characters
        .character_in_slot(id, CharacterSlot::new(0))
        .await
        .unwrap()
        .expect("created");
    let items: Vec<(ItemPlace, u32, u16)> = hero
        .items
        .iter()
        .map(|item| (item.place, item.values.vnum.get(), item.values.amount))
        .collect();
    assert_eq!(
        items,
        [
            (ItemPlace::Pocket(Pocket::Etc, 0), 1002, 6),
            (ItemPlace::Worn(EquipSlot::MainWeapon), 1, 1),
            (ItemPlace::Worn(EquipSlot::Armor), 12, 1),
            (ItemPlace::Worn(EquipSlot::SecondaryWeapon), 8, 1),
        ]
    );

    let mut start = StartingValues::adventurer();
    start.stats.level = 80;
    repos
        .characters
        .create_character(NewCharacter::new(
            id,
            CharacterSlot::new(2),
            CharacterName::new("Veteran").unwrap(),
            (Gender::Male, HairStyle::A, HairColor::new(0)),
            &start,
        ))
        .await
        .unwrap();
    client.send("Char_NEW_JOB Fighter 1 0 0 0 1").await.unwrap();
    client.character_list().await.unwrap();
    let fighter = repos
        .characters
        .character_in_slot(id, CharacterSlot::new(1))
        .await
        .unwrap()
        .expect("created");
    let items: Vec<(ItemPlace, u32)> = fighter.items.iter().map(|i| (i.place, i.values.vnum.get())).collect();
    assert_eq!(items, [(ItemPlace::Pocket(Pocket::Main, 0), 901)]);
}

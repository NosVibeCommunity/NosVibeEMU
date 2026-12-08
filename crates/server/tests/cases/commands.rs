//! The commands' chat forms (D171), `$help` on the real command set (D172), and the account commands (D176), on the
//! real world's runtime and the in-memory store.

use super::admin::WAIT;
use super::admin::{World, on_memory, world};
use control::chat::lines;
use control::{CallError, GameAnswer, Mode, PlayerCaller};
use game_api::CommandError;
use ids::ChannelId;
use persistence::{NewBan, Repositories, Role as StoredRole, Timestamp};
use serde_json::{Value, json};
use world::{Role, SessionId};

fn caller(role: Role, name: &str) -> PlayerCaller {
    PlayerCaller {
        session: SessionId::new(900),
        channel: ChannelId::new(1),
        role,
        name: name.into(),
        line: 1,
    }
}

/// The chat lines of `command`'s recorded `answer`, strictly (a form that does not fit fails the test).
fn chat(world: &World, command: &str, answer: Value) -> Vec<String> {
    let command = world
        .control
        .commands()
        .get(command)
        .unwrap_or_else(|| panic!("{command}"));
    lines(command.chat, &answer.to_string()).unwrap_or_else(|error| panic!("{}: {error}", command.name))
}

#[test]
fn the_world_and_host_commands_read_as_sentences_and_lists() {
    on_memory(|repos| async move {
        let world = world(repos, Mode::Development).await;
        let player = json!({ "character": 1, "name": "Tester", "account": 1, "session": 3, "channel": 1, "map": 1,
            "x": 12, "y": 6, "level": 15, "class": 1, "class_name": "swordsman", "role": "gm" });
        assert_eq!(
            chat(&world, "players.list", json!([player, player])),
            [
                "2 online:",
                "Tester lv 15 swordsman, ch 1, map 1 (12, 6)",
                "Tester lv 15 swordsman, ch 1, map 1 (12, 6)"
            ]
        );
        assert_eq!(chat(&world, "players.list", json!([])), ["0 online:", "Nobody online."]);
        assert_eq!(
            chat(
                &world,
                "player.teleport",
                json!({ "player": "Tester", "map": 1, "x": 3, "y": 4, "changed_map": true })
            ),
            ["Teleported Tester to map 1 (3, 4)."]
        );
        assert_eq!(
            chat(
                &world,
                "maps.list",
                json!([{ "map": 1, "channel": 1, "instance": "instance 0#0", "players": 2, "state": "active",
                "warm_since_ms": null }])
            ),
            ["map 1 ch 1, instance 0#0: 2 players, active"]
        );
        assert_eq!(chat(&world, "maps.list", json!([])), ["No open map."]);
        assert_eq!(
            chat(
                &world,
                "player.position",
                json!({ "player": "Tester", "map": 1, "x": 12, "y": 6, "direction": 2,
                "channel": 1, "instance": "1:0" })
            ),
            ["Tester: map 1 (12, 6), facing 2, channel 1."]
        );
        assert_eq!(
            chat(
                &world,
                "player.goto",
                json!({ "player": "Other", "map": 2, "x": 5, "y": 5, "changed_map": true })
            ),
            ["Went to Other on map 2 (5, 5)."]
        );
        assert_eq!(
            chat(
                &world,
                "player.summon",
                json!({ "player": "Other", "map": 1, "x": 12, "y": 6, "changed_map": false })
            ),
            ["Summoned Other to map 1 (12, 6)."]
        );
        assert_eq!(
            chat(
                &world,
                "player.unstuck",
                json!({ "player": "Tester", "map": 1, "x": 12, "y": 6, "changed_map": true })
            ),
            ["Map reloaded."]
        );
        assert_eq!(
            chat(
                &world,
                "session.kick",
                json!({ "player": "Other", "character": 2, "channel": 2 })
            ),
            ["Kicked Other (channel 2)."]
        );
        assert_eq!(
            chat(
                &world,
                "item.transfer",
                json!({ "item": 9, "ref": 10, "to_slot": 0, "vnum": 1,
                "amount": 1, "to": "Other" })
            ),
            ["Gave 1 × item 1 to Other."]
        );
        assert_eq!(
            chat(
                &world,
                "channel.move",
                json!({ "player": "Tester", "character": 1, "channel": 2 })
            ),
            ["Moving Tester to channel 2."]
        );
        assert_eq!(
            chat(
                &world,
                "sessions.list",
                json!([{ "session": 3, "shard": 0, "account": 1, "character": 1, "name": "Tester",
                "channel": 1, "role": "gm", "state": "in_world", "final_save": null,
                "save": { "version": 4, "confirmed": 3, "dirty": true }, "queued_bytes": 0, "captured": false }])
            ),
            ["#3 Tester (account 1) ch 1, in_world, save v4 (confirmed v3), dirty: yes"]
        );
        assert_eq!(
            chat(
                &world,
                "audit.check",
                json!({ "character": 1, "name": "Tester", "clean": true, "gold": 1500,
                "gold_events": 2, "items": 3, "item_events": 4, "mismatch": null })
            ),
            ["Audit of Tester: clean yes; 1,500 gold, 3 items, 2 gold events, 4 item events."]
        );
        assert_eq!(
            chat(
                &world,
                "audit.check",
                json!({ "character": 1, "name": "Tester", "clean": false, "gold": 0,
                "gold_events": 1, "items": 1, "item_events": 1, "mismatch": { "kind": "lost", "item": 7 } })
            ),
            ["Audit of Tester: clean no; 0 gold, 1 items, 1 gold events, 1 item events; first mismatch: lost, item 7."]
        );
        // A tool's dump reads as key: value pairs, never JSON.
        let dump = chat(
            &world,
            "map.inspect",
            json!({ "map": 1, "base": true, "portals": [{ "id": 1, "to": [1, 2] }] }),
        );
        assert_eq!(dump, ["base: true, map: 1", "portals (1):", "- id: 1, to: 1, 2"]);
        world.server.stop().await;
    });
}

#[test]
fn the_account_commands_read_as_sentences_and_lists() {
    on_memory(|repos| async move {
        let world = world(repos, Mode::Development).await;
        let until = Timestamp::from_unix_micros(1_796_738_400_000_000).unix_micros();
        assert_eq!(
            chat(
                &world,
                "account.ban",
                json!({ "player": "Tester", "account": 1, "length": "for 7 days", "until": until,
                "reason": "spam", "kicked": true })
            ),
            ["Tester's account is banned for 7 days (until 2026-12-08 14:00 UTC): spam."]
        );
        assert_eq!(
            chat(
                &world,
                "account.ban",
                json!({ "player": "Tester", "account": 1, "length": "for good", "until": null,
                "reason": "bot", "kicked": false })
            ),
            ["Tester's account is banned for good: bot."]
        );
        assert_eq!(
            chat(
                &world,
                "account.unban",
                json!({ "player": "Tester", "account": 1, "lifted": 2 })
            ),
            ["Tester's account is unbanned (2 bans lifted)."]
        );
        assert_eq!(
            chat(
                &world,
                "account.bans",
                json!({ "player": "Tester", "account": 1, "bans": [
                { "starts": until, "ends": null, "permanent": "for good", "reason": "bot", "issued_by": "Gm",
                  "lifted_at": until, "lift_reason": "appeal (by Admin)" },
                { "starts": until, "ends": until, "permanent": null, "reason": "spam", "issued_by": "operator",
                  "lifted_at": null, "lift_reason": null },
            ] })
            ),
            [
                "Tester's bans:",
                "2026-12-08 14:00 UTC for good: bot (by Gm), lifted 2026-12-08 14:00 UTC: appeal (by Admin)",
                "2026-12-08 14:00 UTC to 2026-12-08 14:00 UTC: spam (by operator)",
            ]
        );
        assert_eq!(
            chat(
                &world,
                "account.bans",
                json!({ "player": "Tester", "account": 1, "bans": [] })
            ),
            ["Tester's bans:", "No bans."]
        );
        assert_eq!(
            chat(
                &world,
                "account.role",
                json!({ "player": "Tester", "account": 1, "role": "gm" })
            ),
            ["Tester's account is now gm (from the next login)."]
        );
        world.server.stop().await;
    });
}

/// `$help <topic> [page]` (PR #23 review: `$help character` hid what did not fit): for each role and topic, following
/// each page's last line `... <n> more: $help <topic> <next>` reaches every command of the topic the role may run, each
/// once, every page within the chat's 20 lines.
#[test]
fn help_pages_every_topic_so_every_command_is_reachable() {
    on_memory(|repos| async move {
        let world = world(repos, Mode::Production).await;
        let commands = world.control.commands();
        let mut paged = false;
        for role in [
            Role::Player,
            Role::Moderator,
            Role::TrialGameMaster,
            Role::GameMaster,
            Role::Administrator,
        ] {
            for topic in control::help::TOPICS {
                let mut wanted: Vec<&str> = commands
                    .iter()
                    .filter(|c| c.access.role <= role && control::help::topic(c.name) == topic)
                    .map(|c| c.aliases.first().copied().unwrap_or(c.name))
                    .collect();
                if wanted.is_empty() {
                    continue;
                }
                wanted.sort_unstable();
                let mut seen: Vec<String> = Vec::new();
                let mut next = format!("$help {}", topic.to_ascii_lowercase());
                loop {
                    let lines = help(&world, role, &next);
                    assert!(lines.len() <= control::chat::MAX_LINES, "{role:?} {next}: {lines:?}");
                    let foot = lines.last().filter(|l| l.starts_with("... ")).cloned();
                    let body = lines.len() - usize::from(foot.is_some());
                    for line in lines.iter().take(body).skip(1) {
                        let name = line.trim_start_matches('$').split([' ']).next().unwrap();
                        seen.push(name.to_owned());
                    }
                    let Some(foot) = foot else { break };
                    paged = true;
                    next = foot.split_once(": ").unwrap().1.to_owned();
                    assert!(next.starts_with("$help "), "{foot}");
                }
                assert_eq!(seen, wanted, "{role:?} {topic}");
            }
        }
        assert!(paged, "a topic of an administrator's runs over a page");
        // Past the last page: the last; over MCP the same pages with `page` and `pages`.
        let last = help(&world, Role::Administrator, "$help character 99");
        assert!(last.first().unwrap().contains(" of "), "{last:?}");
        assert!(!last.last().unwrap().starts_with("... "), "{last:?}");
        let page = world
            .call("help", json!({ "topic": "character", "page": 2 }))
            .await
            .unwrap();
        assert_eq!(page["page"], 2);
        assert!(page["pages"].as_u64().unwrap() >= 2);
        assert!(!page["commands"].as_array().unwrap().is_empty());
        world.server.stop().await;
    });
}

fn help(world: &World, role: Role, line: &str) -> Vec<String> {
    match tokio::task::block_in_place(|| {
        tokio::runtime::Handle::current().block_on(world.control.game_line(caller(role, "Gm"), line))
    }) {
        GameAnswer::Done(lines) => lines,
        other => panic!("{other:?}"),
    }
}

/// D172: each role sees its commands and only those, within the chat's 20 lines, and production has no development
/// command; every command that falls in the Server topic by default is listed here, so a new prefix is placed there
/// on purpose.
#[test]
fn help_lists_each_roles_commands_by_topic_within_the_chat() {
    on_memory(|repos| async move {
        let world = world(repos, Mode::Production).await;
        let commands = world.control.commands();
        assert_eq!(
            help(&world, Role::Player, "$help"),
            [
                "Your commands (5); $help <command> or <topic> for more:",
                "World: unstuck",
                "Social: bl, fl, pinv",
                "Server: help"
            ]
        );
        for role in [
            Role::Moderator,
            Role::TrialGameMaster,
            Role::GameMaster,
            Role::Administrator,
        ] {
            let listed = help(&world, role, "$help");
            assert!(listed.len() <= control::chat::MAX_LINES, "{role:?}: {listed:?}");
            let text = listed.join(", ");
            for command in commands.iter() {
                let shown = command.aliases.first().copied().unwrap_or(command.name);
                let words: Vec<&str> = text.split([',', ':', ' ']).collect();
                assert_eq!(
                    words.contains(&shown),
                    command.access.role <= role,
                    "{role:?} and {} ({shown})",
                    command.name
                );
            }
        }
        assert!(
            commands
                .iter()
                .all(|c| !matches!(c.name, "fixture.apply" | "packets.inject" | "time.freeze"))
        );
        let server: Vec<&str> = commands
            .iter()
            .filter(|c| control::help::topic(c.name) == "Server")
            .map(|c| c.name)
            .collect();
        assert_eq!(
            server,
            [
                "content.apply",
                "content.check",
                "content.plan",
                "content.rollback",
                "content.status",
                "help",
                "memory",
                "metrics",
                "metrics.reset",
                "packets.capture",
                "realm.record.start",
                "realm.record.stop",
                "realm.status",
                "record.start",
                "record.stop",
                "stats.get",
                "stats.schema",
                "stats.show",
                "wait.log",
                "wait.packet",
            ]
        );
        assert_eq!(
            help(&world, Role::GameMaster, "$help tp"),
            [
                "$tp [map] [x] [y] [player]",
                world.control.commands().get("tp").unwrap().summary,
                "Also: teleport, go, player.teleport. Role: gm.",
                "map: the map (a map change); without it, the player's own map",
                "x: the cell's column (with y)",
                "y: the cell's row (with x)",
                "player: the character's name (in game: yourself)",
            ]
            .map(str::to_owned)
            .into_iter()
            .flat_map(|line| control::chat::error(&line))
            .collect::<Vec<_>>()
        );
        world.server.stop().await;
    });
}

/// An account of `role` with a character `name` (a fixture), its account number.
async fn account(world: &World, login: &str, name: &str, role: &str) -> ids::AccountId {
    let fixture = json!({ "fixture": { "account": login, "password": "secret", "role": role,
        "characters": [{ "slot": 0, "name": name }] } });
    let applied = world.call("fixture.apply", fixture).await.unwrap();
    ids::AccountId::new(applied["account"].as_u64().unwrap())
}

async fn line(world: &World, role: Role, text: &str) -> GameAnswer {
    world.control.game_line(caller(role, "Staff"), text).await
}

fn refused(answer: &GameAnswer, why: &str) {
    match answer {
        GameAnswer::Failed(lines) => assert!(lines.iter().any(|l| l.contains(why)), "{lines:?}"),
        other => panic!("{other:?}"),
    }
}

/// Council R1-1: a ban ends every session of the account, not only the character named: one playing another of its
/// characters, one on the character screen, a key waiting for its handshake; and a ban written while the account sits
/// on the character screen keeps it out of the world at its selection.
#[test]
fn a_ban_ends_every_session_of_the_account() {
    on_memory(|repos: Repositories| async move {
        let world = world(repos, Mode::Development).await;
        let fixture = json!({ "fixture": { "account": "target", "password": "secret", "role": "player",
            "characters": [{ "slot": 0, "name": "Target" }, { "slot": 1, "name": "Alt" }] } });
        world.call("fixture.apply", fixture).await.unwrap();
        let lobby = &world.server.server;
        // In the world with the other character, on any shard: its connection closes.
        let (mut alt, _) = lobby.enter("target", "secret").await.unwrap();
        alt.enter_world(1).await.unwrap();
        alt.wait_for("at", WAIT).await.unwrap();
        let GameAnswer::Done(_) = line(&world, Role::GameMaster, "$ban Target 1h spam").await else {
            panic!()
        };
        assert!(
            alt.closed_within(WAIT).await,
            "the account's other character left the world"
        );
        lift(&world, "Target").await;

        // On the character screen: the connection closes.
        let screen_account = account(&world, "screen", "Screen", "player").await;
        let (mut screen, _) = lobby.enter("screen", "secret").await.unwrap();
        let banned = world
            .call(
                "account.ban",
                json!({ "player": "Screen", "duration": "1h", "reason": "test" }),
            )
            .await
            .unwrap();
        assert_eq!(banned["kicked"], true);
        assert!(screen.closed_within(WAIT).await, "the character screen closed");
        super::admin::signed_out(&world, screen_account).await;
        lift(&world, "Screen").await;

        // Signed in, before the channel: the key stops working.
        let granted = lobby.login("screen", "secret").await.unwrap().granted().unwrap();
        world
            .call(
                "account.ban",
                json!({ "player": "Screen", "duration": "1h", "reason": "test" }),
            )
            .await
            .unwrap();
        assert!(lobby.enter_with(&granted, "screen", "secret", 1).await.is_err());
        lift(&world, "Screen").await;

        // A ban written behind the lobby's back while on the character screen: the selection refuses the world.
        let (mut late, _) = lobby.enter("screen", "secret").await.unwrap();
        world
            .repos
            .accounts
            .add_ban(NewBan {
                account: screen_account,
                reason: "direct".into(),
                issued_by: "test".into(),
                starts_at: Timestamp::now(),
                ends_at: None,
            })
            .await
            .unwrap();
        assert!(late.enter_world(0).await.is_err(), "no OK for a banned account");
        assert!(late.closed_within(WAIT).await);
        world.server.stop().await;
    });
}

async fn lift(world: &World, player: &str) {
    world
        .call("account.unban", json!({ "player": player, "reason": "next case" }))
        .await
        .unwrap();
}

/// D176 and owner question 3: a game master bans for up to 7 days, an administrator for any length; nobody bans an
/// account of its role or higher; the ban is in the history, refuses the login, and is lifted by `unban`.
#[test]
fn bans_follow_the_roles_and_refuse_the_login_until_lifted() {
    on_memory(|repos: Repositories| async move {
        let world = world(repos, Mode::Development).await;
        let target = account(&world, "target", "Target", "player").await;
        account(&world, "peer", "Peer", "gm").await;
        refused(
            &line(&world, Role::GameMaster, "$ban Target 8d spam").await,
            "at most 7 days",
        );
        refused(
            &line(&world, Role::GameMaster, "$ban Target perm spam").await,
            "at most 7 days",
        );
        refused(
            &line(&world, Role::GameMaster, "$ban Peer 1h spam").await,
            "your role or higher",
        );
        refused(
            &line(&world, Role::GameMaster, "$ban Target 7x spam").await,
            "30m, 12h, 7d",
        );
        refused(
            &line(&world, Role::GameMaster, "$ban Nobody 1h spam").await,
            "player not found",
        );
        let GameAnswer::Done(done) = line(&world, Role::GameMaster, "$ban target 7d spam and abuse").await else {
            panic!()
        };
        assert!(
            done[0].starts_with("Target's account is banned for 7 days (until "),
            "{done:?}"
        );
        assert!(done[0].ends_with("): spam and abuse."), "{done:?}");
        let banned = world
            .repos
            .accounts
            .active_ban(target, Timestamp::now())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (banned.issued_by.as_str(), banned.reason.as_str()),
            ("Staff", "spam and abuse")
        );
        // The login is refused while it holds.
        assert!(
            world
                .server
                .server
                .login("target", "secret")
                .await
                .unwrap()
                .granted()
                .is_err()
        );
        // An administrator bans for good, the operator too.
        assert!(matches!(
            line(&world, Role::Administrator, "$ban Target perm bot").await,
            GameAnswer::Done(_)
        ));
        let answer = world
            .call(
                "account.ban",
                json!({ "player": "Peer", "duration": "30m", "reason": "test" }),
            )
            .await;
        assert_eq!(answer.unwrap()["length"], "for 30 minutes");
        let history = world.call("account.bans", json!({ "player": "target" })).await.unwrap();
        assert_eq!(history["bans"].as_array().unwrap().len(), 2);
        assert_eq!(history["bans"][0]["permanent"], "for good");
        // Lifted: every ban in force, then the login goes through.
        let lifted = world
            .call("account.unban", json!({ "player": "Target", "reason": "appeal" }))
            .await
            .unwrap();
        assert_eq!(lifted["lifted"], 2);
        assert!(
            world
                .server
                .server
                .login("target", "secret")
                .await
                .unwrap()
                .granted()
                .is_ok()
        );
        let history = world.call("account.bans", json!({ "player": "Target" })).await.unwrap();
        assert_eq!(history["bans"][0]["lift_reason"], "appeal (by operator)");
        world.server.stop().await;
    });
}

/// D176: a role is set below the caller's own, on an account below it, from the next login.
#[test]
fn a_role_is_set_below_the_callers_own() {
    on_memory(|repos: Repositories| async move {
        let world = world(repos, Mode::Development).await;
        let target = account(&world, "target", "Target", "player").await;
        account(&world, "peer", "Peer", "admin").await;
        refused(
            &line(&world, Role::Administrator, "$setrank Target admin").await,
            "below yours",
        );
        refused(
            &line(&world, Role::Administrator, "$setrank Peer gm").await,
            "below yours",
        );
        assert_eq!(
            line(&world, Role::Administrator, "$setrank Target gm").await,
            GameAnswer::Done(vec!["Target's account is now gm (from the next login).".into()])
        );
        assert_eq!(
            world.repos.accounts.find_by_id(target).await.unwrap().unwrap().role,
            StoredRole::GameMaster
        );
        // The operator sets any role.
        world
            .call("account.role", json!({ "player": "Peer", "role": "player" }))
            .await
            .unwrap();
        // Below the command's role: nothing.
        assert_eq!(
            line(&world, Role::GameMaster, "$setrank Target player").await,
            GameAnswer::Silent
        );
        assert!(matches!(
            world
                .call("account.role", json!({ "player": "Target", "role": "king" }))
                .await,
            Err(CallError::Args(..))
        ));
        let _ = CommandError::Unknown;
        world.server.stop().await;
    });
}

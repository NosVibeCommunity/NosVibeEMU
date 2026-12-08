//! Every command's chat form over an answer it really gives (decision D171, `docs/spec/toolkit/commands.md` §6, §7):
//! the answers were recorded from the scenarios (`scenarios/`) and, for the few commands no scenario runs, written
//! from their handlers. A form that does not fit its answer fails here (the strict [`lines`]), where the game would
//! fall back to the generic form.

use super::admin::{World, on_memory, world};
use control::Mode;
use control::chat::{MAX_LINES, WIDTH, lines};
use game_api::ChatForm;
use std::collections::BTreeSet;

/// The tools: the commands whose chat form is `Generic`, the plan's "Generic" rows (`docs/plan/commands.md`, command
/// table: dumps, metrics, content, packets, recordings, the clock, fixtures and test switches). `help` renders
/// itself (§6a) and is not in this list.
const TOOLS: &[&str] = &[
    "audit.realm",
    "combat.explain",
    "content.apply",
    "content.check",
    "content.overlay",
    "content.plan",
    "content.rollback",
    "content.status",
    "economy.attempt",
    "family.inspect",
    "fixture.apply",
    "map.inspect",
    "memory",
    "metrics",
    "metrics.reset",
    "monster.inspect",
    "npc.inspect",
    "packets.capture",
    "packets.inject",
    "packets.mark_joins",
    "player.inspect",
    "realm.probe",
    "realm.record.start",
    "realm.record.stop",
    "realm.status",
    "record.start",
    "record.stop",
    "saves.fail",
    "stats.get",
    "stats.schema",
    "time.advance",
    "time.freeze",
    "upgrade.force",
    "wait.log",
    "wait.packet",
];

/// A command, an answer it gives, and the chat lines it reads as (`None` for a tool: any readable generic text).
type Case = (&'static str, &'static str, Option<&'static [&'static str]>);

const CASES: &[Case] = &[
    // --- Accounts (server) ---
    (
        "account.ban",
        r#"{"player":"Tester","account":1,"length":"for 7 days","until":1796738400000000,"reason":"spam","kicked":true}"#,
        Some(&["Tester's account is banned for 7 days (until 2026-12-08 14:00 UTC): spam."]),
    ),
    (
        "account.bans",
        r#"{"player":"Tester","account":1,"bans":[{"starts":1796738400000000,"ends":null,"permanent":"for good","reason":"bot","issued_by":"Gm","lifted_at":null,"lift_reason":null}]}"#,
        Some(&["Tester's bans:", "2026-12-08 14:00 UTC for good: bot (by Gm)"]),
    ),
    (
        "account.role",
        r#"{"player":"Tester","account":1,"role":"gm"}"#,
        Some(&["Tester's account is now gm (from the next login)."]),
    ),
    (
        "account.unban",
        r#"{"player":"Tester","account":1,"lifted":1}"#,
        Some(&["Tester's account is unbanned (1 bans lifted)."]),
    ),
    (
        "audit.check",
        r#"{"character":1,"name":"Tester","clean":true,"gold":0,"items":1,"gold_events":0,"item_events":1,"mismatch":null}"#,
        Some(&["Audit of Tester: clean yes; 0 gold, 1 items, 0 gold events, 1 item events."]),
    ),
    ("audit.realm", r#"{"clean":true,"characters":3,"problems":[]}"#, None),
    // --- Social ---
    (
        "bazaar.medal",
        r#"{"player":"Ada","medal_until":2592000000000,"state":"gold"}"#,
        Some(&["Ada's NosMerchant Medal: gold until 1970-01-31 00:00 UTC."]),
    ),
    (
        "chat.mute",
        r#"{"player":"Ada","muted_until":720001000}"#,
        Some(&["Ada is muted until 1970-01-01 00:12 UTC."]),
    ),
    (
        "chat.shout",
        r#"[{"reached":2},{"reached":1}]"#,
        Some(&["Shout sent to 3 players."]),
    ),
    (
        "chat.unmute",
        r#"{"player":"Ada","muted_until":null}"#,
        Some(&["Ada may chat again."]),
    ),
    (
        "family.cooldown",
        r#"{"player":"Ada","had_cooldown":true}"#,
        Some(&["Ada may join a family now."]),
    ),
    (
        "family.inspect",
        r#"{"id":1,"name":"Hearth","level":1,"rank":0,"warehouse":2,"faction":2,"upgrades":[],"attack_defence":0,"potion":0,"capacity":5,"stash":0}"#,
        None,
    ),
    (
        "family.xp",
        r#"{"family":"Vault","amount":150}"#,
        Some(&["150 FXP for family Vault."]),
    ),
    // The friends' and groups' own packets answer: no chat line (`$fl`, `$bl`, `$pinv`).
    ("friend.add", r#"{"found":true,"text":""}"#, Some(&[])),
    ("friend.block", r#"{"found":true,"text":""}"#, Some(&[])),
    ("group.invite", r#"{"found":false,"text":""}"#, Some(&[])),
    (
        "group.list",
        r#"[{"id":1,"sharing":"by_order","members":["Ada","Bo"]}]"#,
        Some(&["1 groups:", "#1 by_order: Ada, Bo"]),
    ),
    (
        "group.sharing",
        r#"{"by_order":false,"mode":"everyone","player":"Ada"}"#,
        Some(&["Asked share mode everyone for Ada's group."]),
    ),
    (
        "mail.parcel",
        r#"{"requested":{"to":"Ada","vnum":12,"amount":1,"name":"Linen Tunic"}}"#,
        Some(&["Parcel of 1 × Linen Tunic (12) on its way to Ada."]),
    ),
    // --- Combat ---
    (
        "buff.apply",
        r#"{"card":5,"name":"Rooted","landing":"landed","text":"Rooted (5) on Brawler: landed."}"#,
        Some(&["Rooted (5) on Brawler: landed."]),
    ),
    (
        "buff.search",
        r#"{"text":"vigour","count":2,"page":1,"pages":1,"next_page":null,"more":0,"matches":[{"vnum":6,"name":"Vigour"},{"vnum":25,"name":"Vigour II"}]}"#,
        Some(&[
            "2 matches for \"vigour\" (page 1 of 1):",
            "[6] Vigour",
            "[25] Vigour II",
        ]),
    ),
    (
        "combat.explain",
        r#"{"schema":1,"hit":"mate #1(5) -> #31(6)","skill":0,"rolls":"expected","landing":"normal","damage":3,"hp_loss":3,"values":{"roll":7,"base":22,"defence":22},"modifiers":[]}"#,
        None,
    ),
    // A hit's breakdown is an array of lines (unchanged for MCP): one chat line each.
    (
        "combat.trace",
        r#"["Brawler -> #1(5): normal 3","  roll hit 7942..10000 -> 1","hit 1 (floor) chance=7942 magic=0"]"#,
        Some(&[
            "Brawler -> #1(5): normal 3",
            "roll hit 7942..10000 -> 1",
            "hit 1 (floor) chance=7942 magic=0",
        ]),
    ),
    (
        "effect.play",
        r#"{"player":"Ada","effect":196}"#,
        Some(&["Effect 196 on Ada."]),
    ),
    (
        "mate.kill",
        r#"{"player":"Ada","kind":"pet","dead":true}"#,
        Some(&["Ada's pet died."]),
    ),
    (
        "monster.inspect",
        r#"{"vnum":1,"name":"Mossback","level":3,"hp":120,"effects":[{"card":"1.1","value":5}]}"#,
        None,
    ),
    (
        "monster.kill",
        r#"{"player":"Spec","killed":[5]}"#,
        Some(&["Killed 1 monsters around Spec."]),
    ),
    (
        "monster.search",
        r#"{"text":"keeper","count":1,"page":1,"pages":1,"next_page":null,"more":0,"matches":[{"vnum":2,"name":"Signpost Keeper"}]}"#,
        Some(&["1 matches for \"keeper\" (page 1 of 1):", "[2] Signpost Keeper"]),
    ),
    (
        "monster.spawn",
        r#"{"monsters":[{"id":3,"x":10,"y":7}],"vnum":1,"name":"Mossback","player":"Ada","map":1}"#,
        Some(&["Spawned 1 × Mossback (1) around Ada."]),
    ),
    (
        "player.godmode",
        r#"{"player":"Brawler","god_mode":true}"#,
        Some(&["God mode on for Brawler."]),
    ),
    (
        "player.heal",
        r#"{"player":"Cy","hp":221,"mp":60}"#,
        Some(&["Cy is healed: HP 221, MP 60."]),
    ),
    (
        "player.hp",
        r#"{"player":"Brawler","hp":7,"hp_max":221}"#,
        Some(&["Brawler's HP: 7/221."]),
    ),
    ("player.kill", r#"{"player":"Ada","dead":true}"#, Some(&["Ada died."])),
    (
        "player.mp",
        r#"{"player":"Brawler","mp":3,"mp_max":60}"#,
        Some(&["Brawler's MP: 3/60."]),
    ),
    (
        "skill.learn",
        r#"{"player":"Brawler","text":"Brawler learned Plain Strike (203).","learned":[203]}"#,
        Some(&["Brawler learned Plain Strike (203)."]),
    ),
    (
        "skill.reset_cooldowns",
        r#"{"player":"Brawler","skills":1}"#,
        Some(&["Brawler's cooldowns reset (1 skills)."]),
    ),
    (
        "skill.search",
        r#"{"text":"plain strike","count":20,"page":1,"pages":2,"next_page":2,"more":2,"matches":[{"vnum":1,"name":"Plain Strike"},{"vnum":2,"name":"Plain Strike: Edge"}]}"#,
        Some(&[
            "20 matches for \"plain strike\" (page 1 of 2):",
            "[1] Plain Strike",
            "[2] Plain Strike: Edge",
            "... 2 more: add page=2",
        ]),
    ),
    // --- Items ---
    (
        "ground.clear",
        r#"{"player":"Keeper","removed":2}"#,
        Some(&["Removed 2 items from the ground around Keeper."]),
    ),
    (
        "item.cellon",
        r#"{"player":"Smith","character":1,"place":"worn ring","cellons":[{"option":0,"name":"hp","value":90}],"text":"Smith's worn ring: 1 cellon lines.\nhp 90"}"#,
        Some(&["Smith's worn ring: 1 cellon lines.", "hp 90"]),
    ),
    (
        "item.clear",
        r#"{"player":"Root","items":2}"#,
        Some(&["Cleared 2 items from Root."]),
    ),
    (
        "item.create",
        r#"{"player":"Ada","character":1,"instance":2,"vnum":1200,"amount":9,"pocket":"etc","slot":0,"stacked":false,"values":{"rarity":0,"upgrade":0,"bonus":{}},"added":9,"name":"River Pebble","upgrade":null,"rarity":null}"#,
        Some(&["Created 9 × River Pebble (1200) for Ada: etc slot 0."]),
    ),
    (
        "item.drop",
        r#"{"player":"Keeper","vnum":1,"amount":1,"x":10,"y":6,"name":"Practice Sword"}"#,
        Some(&["Dropped 1 × Practice Sword (1) at Keeper's feet."]),
    ),
    (
        "item.fairy",
        r#"{"player":"Keeper","character":1,"vnum":40,"rate":70,"extra":40,"name":"Ember Fairy"}"#,
        Some(&["Keeper's fairy Ember Fairy: 70%."]),
    ),
    (
        "item.remove",
        r#"{"player":"Root","character":1,"place":"etc 0","vnum":1002,"removed":3,"left":0,"name":"River Pebble"}"#,
        Some(&["Removed 3 × River Pebble (1002) from Root's etc 0."]),
    ),
    (
        "item.runes",
        r#"{"player":"Ada","character":1,"place":"equipment 0","runes":{"level":3,"lines":[{"rune":2,"bcard":"5.1","tier":2}]},"text":"Ada's equipment 0: runes level 3, 1 lines.\nrune 2 (5.1) tier 2"}"#,
        Some(&["Ada's equipment 0: runes level 3, 1 lines.", "rune 2 (5.1) tier 2"]),
    ),
    (
        "item.search",
        r#"{"text":"nothing like it","count":0,"page":1,"pages":1,"next_page":null,"more":0,"matches":[]}"#,
        Some(&["0 matches for \"nothing like it\" (page 1 of 1):", "No match."]),
    ),
    (
        "item.shell",
        r#"{"player":"Smith","character":1,"place":"worn main_weapon","shell":{"level":100,"lines":[{"grade":"c","option":9,"name":"vs_plant","value":4}]},"text":"Smith's worn main_weapon: shell level 100, 1 lines.\nc vs_plant 4"}"#,
        Some(&["Smith's worn main_weapon: shell level 100, 1 lines.", "c vs_plant 4"]),
    ),
    (
        "item.transfer",
        r#"{"amount":1,"item":1,"ref":2,"to":"Bo","to_slot":0,"vnum":1}"#,
        Some(&["Gave 1 × item 1 to Bo."]),
    ),
    (
        "player.items",
        r#"{"player":"Hib","character":1,"items":[],"tattoos":[null,null],"text":"Hib's items (2):\nequipment 0: 1 × Practice Sword (1)\netc 0: 3 × River Pebble (1002)"}"#,
        Some(&[
            "Hib's items (2):",
            "equipment 0: 1 × Practice Sword (1)",
            "etc 0: 3 × River Pebble (1002)",
        ]),
    ),
    (
        "player.tattoo",
        r#"{"player":"Brawler","character":1,"tattoos":[{"skill":700,"level":4},null],"text":"Brawler's tattoos: Fern Mark (700) lv 4, none."}"#,
        Some(&["Brawler's tattoos: Fern Mark (700) lv 4, none."]),
    ),
    // --- Companions ---
    (
        "mate.add",
        r#"{"player":"Ada","kind":"pet","slot":1,"vnum":1,"level":1,"xp":0,"loyalty":1000,"hp":56,"mp":5,"in_team":true,"mate":9}"#,
        Some(&["Ada got pet 1 lv 1 (slot 1)."]),
    ),
    (
        "mate.level",
        r#"{"player":"Ada","kind":"partner","slot":0,"vnum":2,"level":12,"xp":0,"loyalty":1000,"hp":56,"mp":5,"in_team":false,"mate":null}"#,
        Some(&["Ada's partner 0 is level 12."]),
    ),
    (
        "mate.list",
        r#"[{"player":"Ada","kind":"pet","slot":0,"vnum":1,"level":2,"xp":4,"loyalty":1000,"hp":1,"mp":1,"in_team":false,"mate":null}]"#,
        Some(&["pet 0: monster 1 lv 2, team no"]),
    ),
    (
        "mate.remove",
        r#"{"player":"Ada","kind":"pet","slot":1,"vnum":1,"level":1,"xp":0,"loyalty":1000,"hp":56,"mp":5,"in_team":true,"mate":9}"#,
        Some(&["Removed Ada's pet 1."]),
    ),
    (
        "sp.cooldown",
        r#"{"player":"Spec","was_cooling":true}"#,
        Some(&["Spec may transform again."]),
    ),
    (
        "sp.level",
        r#"{"player":"Spec","vnum":9050,"level":5}"#,
        Some(&["Spec's card 9050 is level 5."]),
    ),
    (
        "sp.perfection",
        r#"{"player":"Spec","vnum":9050,"count":12,"values":[1,2,3,4,5,6,7,8]}"#,
        Some(&["Spec's card 9050 perfection: 12 done, values 1, 2, 3, 4, 5, 6, 7, 8."]),
    ),
    (
        "sp.points",
        r#"{"player":"Spec","normal":10000,"additional":500,"refilled_day":0}"#,
        Some(&["Spec's SP points: 10,000 + 500."]),
    ),
    (
        "sp.set",
        r#"{"player":"Spec","level":5,"xp":40,"points":[0,0,0,0],"wings":0}"#,
        Some(&["Spec's card: level 5, XP 40, points 0, 0, 0, 0, wings 0."]),
    ),
    // --- Character ---
    (
        "player.class",
        r#"{"player":"Keeper","class":"mage","code":3,"from":"adventurer","job":1}"#,
        Some(&["Keeper's class: mage (was adventurer)."]),
    ),
    (
        "player.dignity",
        r#"{"player":"Ada","dignity":-400,"icon":4}"#,
        Some(&["Ada's dignity: -400 (icon 4)."]),
    ),
    (
        "player.gender",
        r#"{"player":"Keeper","gender":"female"}"#,
        Some(&["Keeper is now female."]),
    ),
    (
        "player.gold",
        r#"{"player":"Crammed","gold":999999500,"delta":999991000}"#,
        Some(&["Crammed's gold: 999,999,500 (+999,991,000)."]),
    ),
    (
        "player.hair_color",
        r#"{"player":"Ada","color":127}"#,
        Some(&["Ada's hair colour: 127."]),
    ),
    (
        "player.hair_style",
        r#"{"player":"Keeper","style":13}"#,
        Some(&["Keeper's hair style: 13."]),
    ),
    (
        "player.hero_level",
        r#"{"player":"Ada","hero":3}"#,
        Some(&["Ada is hero level 3."]),
    ),
    (
        "player.invisible",
        r#"{"player":"Keeper","invisible":false,"text":"Keeper is visible again."}"#,
        Some(&["Keeper is visible again."]),
    ),
    (
        "player.job_level",
        r#"{"player":"Keeper","job":5}"#,
        Some(&["Keeper is job level 5."]),
    ),
    (
        "player.level",
        r#"{"player":"Ada","level":1,"job":4}"#,
        Some(&["Ada is level 1, job 4."]),
    ),
    (
        "player.reputation",
        r#"{"player":"Ada","reputation":12000}"#,
        Some(&["Ada's reputation: 12,000."]),
    ),
    (
        "player.size",
        r#"{"player":"Keeper","size":30}"#,
        Some(&["Keeper's size: 30."]),
    ),
    (
        "player.speed",
        r#"{"player":"Keeper","speed":40,"own":14}"#,
        Some(&["Keeper's speed: 40 (own 14)."]),
    ),
    (
        "player.xp",
        r#"{"player":"Ada","amount":5,"kind":"hero","level":1,"level_xp":0,"job":1,"job_xp":0,"hero":0,"hero_xp":0}"#,
        Some(&["Ada got 5 hero XP: level 1, job 1, hero 0."]),
    ),
    (
        "player.zoom",
        r#"{"player":"Keeper","zoom":40}"#,
        Some(&["Keeper's zoom: 40."]),
    ),
    (
        "stats.show",
        r#"["attack.flat.weapon = 180","+180 main_weapon shell 0: Enhanced damage: 180"]"#,
        Some(&[
            "attack.flat.weapon = 180",
            "+180 main_weapon shell 0: Enhanced damage: 180",
        ]),
    ),
    // --- World ---
    (
        "channel.move",
        r#"{"player":"Ada","character":1,"channel":2}"#,
        Some(&["Moving Ada to channel 2."]),
    ),
    (
        "map.inspect",
        r#"{"map":1,"base":true,"portals":[{"id":1,"to":[1,2]}],"instances":[]}"#,
        None,
    ),
    (
        "maps.list",
        r#"[{"map":1,"channel":1,"instance":"instance 0#0","players":2,"state":"active","warm_since_ms":null}]"#,
        Some(&["map 1 ch 1, instance 0#0: 2 players, active"]),
    ),
    (
        "player.goto",
        r#"{"changed_map":true,"map":2,"player":"Cy","x":5,"y":5}"#,
        Some(&["Went to Cy on map 2 (5, 5)."]),
    ),
    (
        "player.inspect",
        r#"{"account":1,"channel":1,"character":1,"class":3,"class_name":"mage","direction":2,"gold":0,"last_walk":null,"map":1,"name":"Keeper","save":{"answered":1,"confirmed":1}}"#,
        None,
    ),
    (
        "player.position",
        r#"{"channel":1,"direction":2,"instance":"instance 0#0","map":1,"player":"Ada","x":12,"y":6}"#,
        Some(&["Ada: map 1 (12, 6), facing 2, channel 1."]),
    ),
    (
        "player.summon",
        r#"{"changed_map":false,"map":2,"player":"Cy","x":6,"y":5}"#,
        Some(&["Summoned Cy to map 2 (6, 5)."]),
    ),
    (
        "player.teleport",
        r#"{"changed_map":true,"map":2,"player":"Cy","x":9,"y":5}"#,
        Some(&["Teleported Cy to map 2 (9, 5)."]),
    ),
    (
        "player.unstuck",
        r#"{"changed_map":true,"map":1,"player":"Ada","x":12,"y":6}"#,
        Some(&["Map reloaded."]),
    ),
    (
        "players.list",
        r#"[{"character":1,"name":"Keeper","account":1,"session":3,"channel":1,"map":1,"x":10,"y":6,"level":1,"class":0,"class_name":"adventurer","role":"gm"}]"#,
        Some(&["1 online:", "Keeper lv 1 adventurer, ch 1, map 1 (10, 6)"]),
    ),
    (
        "session.kick",
        r#"{"channel":1,"character":1,"player":"Ada"}"#,
        Some(&["Kicked Ada (channel 1)."]),
    ),
    (
        "sessions.list",
        r#"[{"session":3,"shard":0,"account":1,"character":1,"name":"Ada","channel":1,"role":"gm","state":"in_world","save":{"version":2,"confirmed":2,"dirty":false},"queued":0,"captured":false}]"#,
        Some(&["#3 Ada (account 1) ch 1, in_world, save v2 (confirmed v2), dirty: no"]),
    ),
    // --- Tools ---
    (
        "content.apply",
        r#"{"caller":"operator","diff":{"parts":{"item_stats":{"added":[8080],"changed":[],"maps":"all","removed":[]}},"text":"item stats: added 8080; removed none; changed none"},"digest":"52b4772b79dd4593","origin":"apply","previous":1,"result":"applied","version":2}"#,
        None,
    ),
    ("content.check", r#"{"unchecked":[],"version":9,"violations":[]}"#, None),
    (
        "content.overlay",
        r#"{"overlay":[{"bytes":73,"path":"items/08.toml"}]}"#,
        None,
    ),
    (
        "content.plan",
        r#"{"caller":"operator","diff":{"parts":{"map_attributes":{"changed":[1],"maps":[1]}},"text":"map attributes: changed 1"},"digest":"9717654a9ac59e33","files":[{"bytes":385,"path":"maps/maps.toml"}],"plan":1,"result":"planned"}"#,
        None,
    ),
    (
        "content.rollback",
        r#"{"caller":"operator","origin":"rollback","problems":[],"reason":"version 1 is not retained: content.status lists those that are","result":"refused","rollback_to":1,"version":9}"#,
        None,
    ),
    (
        "content.status",
        r#"{"changes":[],"changes_kept":64,"commit":null,"digest":"9c4e4a216db1aa76","folder":null,"grid_bytes":1336,"maps":6,"portals":7,"reloading":false,"version":1}"#,
        None,
    ),
    ("economy.attempt", r#"{"gold":66,"held":true}"#, None),
    (
        "fixture.apply",
        r#"{"account":1,"characters":[{"slot":0,"character":4,"name":"Tester"}]}"#,
        None,
    ),
    (
        "memory",
        r#"{"resident":104857600,"allocator":{"shard":1024,"net":512},"grid_bytes":1336}"#,
        None,
    ),
    (
        "metrics",
        r#"[{"shard":0,"steps":{"count":10,"p99":1200},"players":1}]"#,
        None,
    ),
    ("metrics.reset", r#"{"reset":true}"#, None),
    (
        "npc.inspect",
        r#"{"npc":1,"map":1,"instance":"instance 0#0","id":1,"vnum":2,"cell":[20,2],"dialog":100,"known":true,"runs":[[12,0],[14,0]],"shop":{"name":"Synthetic Goods","items":5},"recipes":[1]}"#,
        None,
    ),
    (
        "packets.capture",
        r#"{"lines":[{"n":1,"dir":"out","text":"say 1 1 12 Done."}],"last":1}"#,
        None,
    ),
    ("packets.inject", r#"{"injected":true,"answered":true}"#, None),
    ("packets.mark_joins", r#"{"player":"Ada","state":"on"}"#, None),
    ("realm.probe", r#"{"requested":7}"#, None),
    ("realm.record.start", r#"{"recording":true}"#, None),
    ("realm.record.stop", r#"{"file":"target/realm.rec"}"#, None),
    ("realm.status", r#"{"shards":2,"pending":0}"#, None),
    ("record.start", r#"[{"shard":0,"recording":true}]"#, None),
    ("record.stop", r#"[{"shard":0,"file":"target/shard-0.rec"}]"#, None),
    ("saves.fail", r#"{"failing":2}"#, None),
    (
        "stats.get",
        r#"{"schema":1,"player":"Brawler","character":1,"class":"adventurer","level":1,"window":{"main":{"min":10,"max":10}},"buckets":[]}"#,
        None,
    ),
    (
        "stats.schema",
        r#"{"schema":1,"stats":[{"name":"hp","group":"vitals","unit":"points"}]}"#,
        None,
    ),
    ("time.advance", r#"{"now_ms":5000}"#, None),
    ("time.freeze", r#"{"frozen":true,"now_ms":0}"#, None),
    ("upgrade.force", r#"{"forced":[["destroy",2]]}"#, None),
    ("wait.log", r#"{"line":12,"text":"WARN runtime: done"}"#, None),
    ("wait.packet", r#"{"line":4,"text":"stat 221 221 60 60 0 0"}"#, None),
    (
        "help",
        r#"{"commands":[{"name":"help","aliases":[],"role":"player","usage":"[topic]","summary":"Lists your commands.","topic":"Server"}]}"#,
        None,
    ),
];

/// Readable chat text: within the chat's limits, and never raw JSON.
fn readable(name: &str, lines: &[String]) {
    assert!(lines.len() <= MAX_LINES, "{name}: {lines:?}");
    for line in lines {
        assert!(!line.is_empty() && line.chars().count() <= WIDTH, "{name}: {line:?}");
        let json = serde_json::from_str::<serde_json::Value>(line).is_ok_and(|v| v.is_object() || v.is_array());
        assert!(!json && !line.starts_with("{\""), "{name} reads as JSON: {line:?}");
    }
}

fn names(world: &World) -> BTreeSet<&'static str> {
    world.control.commands().iter().map(|c| c.name).collect()
}

/// D171: every command reads as text in the chat, each through its own form over an answer it gives.
#[test]
fn every_commands_answer_reads_as_text_in_the_chat() {
    on_memory(|repos| async move {
        let world = world(repos, Mode::Development).await;
        let cased: BTreeSet<&str> = CASES.iter().map(|(name, _, _)| *name).collect();
        assert_eq!(cased.len(), CASES.len(), "a command twice");
        assert_eq!(cased, names(&world), "every command, once");
        for &(name, answer, expected) in CASES {
            let command = world.control.commands().get(name).expect(name);
            let rendered = lines(command.chat, answer).unwrap_or_else(|error| panic!("{name}: {error}"));
            readable(name, &rendered);
            match expected {
                Some(expected) => assert_eq!(rendered, expected, "{name}"),
                None => assert!(!rendered.is_empty(), "{name}"),
            }
        }
        world.server.stop().await;
    });
}

/// D171 and the plan's "Done when": only the tools keep the generic form.
#[test]
fn only_the_tools_keep_the_generic_form() {
    on_memory(|repos| async move {
        let world = world(repos, Mode::Development).await;
        let generic: Vec<&str> = world
            .control
            .commands()
            .iter()
            .filter(|c| c.chat == ChatForm::Generic && c.name != "help")
            .map(|c| c.name)
            .collect();
        assert_eq!(generic, TOOLS);
        for &(name, _, expected) in CASES {
            let tool = TOOLS.contains(&name) || name == "help";
            assert_eq!(
                expected.is_none(),
                tool,
                "{name}: a tool has no fixed text, any other command has"
            );
        }
        world.server.stop().await;
    });
}

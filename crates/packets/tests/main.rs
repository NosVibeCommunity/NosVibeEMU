//! Tests of the packets: exact text against the reference server's layouts, decoding of what the client sends,
//! round trips of every packet, hostile input, and the derive's behaviour. Sign-in and the character screen are in
//! `client`, `server` and `round_trip`; the world's packets in `world`, `movement`, `chat`, `channel` and
//! `round_trip_world`; monsters and NPCs in `monsters`; the items' in `items`; skills, hits and death in `combat`; buffs in
//! `buffs`; experience, drops and pickup in `rewards`; parties in `groups`; shops and crafting in
//! `shops`; trades in `trade`.

#[path = "cases/bazaar.rs"]
mod bazaar;
#[path = "cases/buffs.rs"]
mod buffs;
#[path = "cases/channel.rs"]
mod channel;
#[path = "cases/chat.rs"]
mod chat;
#[path = "cases/client.rs"]
mod client;
#[path = "cases/combat.rs"]
mod combat;
#[path = "cases/companions.rs"]
mod companions;
#[path = "cases/derive.rs"]
mod derive;
#[path = "cases/families.rs"]
mod families;
#[path = "cases/friends.rs"]
mod friends;
#[path = "cases/groups.rs"]
mod groups;
#[path = "cases/hostile.rs"]
mod hostile;
#[path = "cases/items.rs"]
mod items;
#[path = "cases/mail.rs"]
mod mail;
#[path = "cases/monsters.rs"]
mod monsters;
#[path = "cases/movement.rs"]
mod movement;
#[path = "cases/rewards.rs"]
mod rewards;
#[path = "cases/round_trip.rs"]
mod round_trip;
#[path = "cases/round_trip_world.rs"]
mod round_trip_world;
#[path = "cases/server.rs"]
mod server;
#[path = "cases/server_lists.rs"]
mod server_lists;
#[path = "cases/shops.rs"]
mod shops;
#[path = "cases/support.rs"]
mod support;
#[path = "cases/trade.rs"]
mod trade;
#[path = "cases/upgrades.rs"]
mod upgrades;
#[path = "cases/world.rs"]
mod world;

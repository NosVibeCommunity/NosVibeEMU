//! A push or a pull of a player (`system_combat::moves::carry`) forgets its last walk and the walking time it owed, as
//! a teleport does (`docs/spec/world/movement.md` §2.7, council R1-10): neither the walk check's interpolation nor its
//! budget comes back when the player stands on that walk's target again.

use crate::support::{FIELD, content, enter, hero};
use effects::Movement;
use game_api::{Ctx, Entity, PacketError, PlayerKey, Registrar, RegistryBuilder, Walk};
use std::sync::Arc;
use testkit::sim::{SimConfig, Simulator};

/// Combat, with probe packets in its scope (they read through its declaration): `mark`: the player's last walk ends on
/// its cell and it owes 3 s; `shove <cells>` / `drag <cells>`: the other player pushes it back or pulls it, as a
/// skill's effect does.
fn probe(r: &mut Registrar<'_>) {
    system_combat::register(r);
    r.packet("mark", mark);
    r.packet("shove", |ctx, player, line| {
        carry(ctx, player, line, Movement::PushBack)
    });
    r.packet("drag", |ctx, player, line| carry(ctx, player, line, Movement::Pull));
}

fn mark(ctx: &mut Ctx<'_>, player: PlayerKey, _: &str) -> Result<(), PacketError> {
    let now = ctx.now();
    let p = ctx.player_mut(player).ok_or(PacketError::NotNow)?;
    let cell = p.location().ok_or(PacketError::NotNow)?.cell;
    p.last_walk = Some(Walk {
        from: cell,
        to: cell,
        at: now,
        until: now.plus_millis(1_000),
    });
    p.walk_owed_ms = 3_000;
    Ok(())
}

fn carry(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str, movement: Movement) -> Result<(), PacketError> {
    let cells = line
        .split(' ')
        .nth(1)
        .and_then(|w| w.parse().ok())
        .ok_or(PacketError::NotNow)?;
    let other = ctx
        .world()
        .players()
        .map(|(key, _)| key)
        .find(|&key| key != player)
        .ok_or(PacketError::NotNow)?;
    system_combat::moves::carry(ctx, Entity::Player(other), Entity::Player(player), movement, cells, 10);
    Ok(())
}

#[test]
fn a_push_or_a_pull_forgets_the_last_walk_and_what_it_owed() {
    let mut builder = RegistryBuilder::new();
    builder.add(system_combat::NAME, probe);
    let mut sim = Simulator::new(content(), Arc::new(builder.build().unwrap()), &SimConfig::default());
    let (pushed, _) = enter(&mut sim, hero(1, 10, 500, FIELD, (10, 8)));
    let (_pusher, _) = enter(&mut sim, hero(2, 10, 500, FIELD, (8, 8)));
    let walk_of = |sim: &Simulator| {
        let world = sim.shard(0).unwrap().world();
        let key = world.player_by_character(ids::CharacterId::new(1)).unwrap();
        let p = world.player(key).unwrap();
        (p.location().unwrap().cell, p.last_walk, p.walk_owed_ms)
    };
    sim.send(pushed, &["mark"]).unwrap();
    assert_eq!(walk_of(&sim).2, 3_000);
    sim.send(pushed, &["shove 3"]).unwrap();
    let (cell, last_walk, owed) = walk_of(&sim);
    assert_eq!(cell, content::CellPos::new(13, 8), "pushed back three cells");
    assert_eq!((last_walk, owed), (None, 0));
    // Pulled back next to its pusher: nothing of the old walk returns either.
    sim.send(pushed, &["mark", "drag 1"]).unwrap();
    let (cell, last_walk, owed) = walk_of(&sim);
    assert_eq!(cell, content::CellPos::new(9, 8));
    assert_eq!((last_walk, owed), (None, 0));
}

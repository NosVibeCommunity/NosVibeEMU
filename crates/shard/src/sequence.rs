//! The engine's sequences: entering the world, joining and leaving maps, changing maps, saving, leaving the world,
//! and the requests systems make (`docs/spec/world/runtime.md`, "Sequences").

use crate::dispatch::{Faulted, Scope};
use crate::message::{CharacterRecord, JointId, Outbound, SavePart, SaveSnapshot};
use crate::shard::{EngineTimer, Shard, State};
use content::{CellPos, Place, View};
use game_api::{Arrival, DisconnectReason, EngineReads, Event, Request};
use ids::{AccountId, ChannelId, ItemKind, MapId};
use packets::chat::{ChatColor, ChatText, Speech};
use packets::entity::EntityRef;
use packets::world::MapClear;
use proto::Codepage;
use realm::{Presence, Profile, RealmOpId, RealmRequest, RealmWrite};
use world::items::{Inventory, ItemEvent, ItemEventKind};
use world::{
    Appearance, Audience, Companions, LANDING_RADIUS, Levels, MapInstanceId, NewPlayer, Player, PlayerKey, Progress,
    Rng, Role, SessionId, first_open_cell, landing_cell, nearest_walkable_cell, random_open_cell,
};

/// The source of the change that settles a destroyed card stored by the earlier code (PR #19 B2).
const SETTLED_CARD: &str = "enter: destroyed card settled";

/// How long after a failed save of a held answer the engine sends it again, in game milliseconds, when the content
/// says nothing else: the content's is `world.toml` `[economy] durable_retry_ms` (D141), read at each failure.
///
/// Source: plan (`docs/plan/phase-7.md`, D141: every 10 s).
pub const DURABLE_RETRY_MS: u64 = 10_000;

/// The chat line a player gets once when the save of its held answer failed (D141): it plays on, busy for the
/// economy's actions, until the answer is stored and shown.
///
/// Source: plan (`docs/plan/phase-7.md`, D141); our text.
pub const SAVE_DELAYED: &str = "Saving is delayed; the result shows once it is stored.";

/// A character entering, as [`crate::Inbound::Enter`] gives it.
#[derive(Debug)]
pub(crate) struct Entering {
    pub(crate) session: SessionId,
    pub(crate) account: AccountId,
    pub(crate) role: Role,
    pub(crate) character: CharacterRecord,
    pub(crate) save_floor: u64,
    pub(crate) channel: ChannelId,
    pub(crate) codepage: Codepage,
}

impl Shard {
    /// Entering the world: the player is added, placed, sent the world entry slots, then joins its map.
    ///
    /// Source: reference server, character load (a stored cell that is blocked becomes a random walkable cell of the
    /// map; the world entry packets, then the join of the last base map).
    pub(crate) fn enter(&mut self, entering: Entering) {
        let Entering {
            session,
            account,
            role,
            character,
            save_floor,
            channel,
            codepage,
        } = entering;
        if !self.env.config.channels.contains(&channel) {
            self.state.outbound.push(Outbound::Refused {
                session,
                reason: DisconnectReason::WrongShard,
            });
            return;
        }
        // Stored items always restore (the schema keeps one item per place and number, amounts and slots in range); a
        // record whose items do not (an edited recording, a bug) is refused, never entered with fewer items, which
        // its saves would then store.
        // Events an older session left to store (a takeover handed them over) make the player's first save write.
        let handed_over = !character.items.events.is_empty();
        let gold_handed_over = !character.progress.gold_events.is_empty();
        let mut stored = *character.items;
        // A specialist card stored at rarity −2 by the earlier code is a destroyed card (PR #19 B2); settled here,
        // where the content tells a card from equipment of rarity −2, and saved so.
        let view = self.env.view();
        let mut settled = Vec::new();
        for (_, item) in &mut stored.items {
            if view.item(item.vnum).is_some_and(|stats| {
                stats.kind == ItemKind::Specialist && !stats.specialist.is_some_and(|card| card.partner)
            }) && item.settle_destroyed_card()
            {
                settled.push((item.id, item.vnum, item.amount));
            }
        }
        let Ok(mut items) = Inventory::restore(stored) else {
            self.state.outbound.push(Outbound::Refused {
                session,
                reason: DisconnectReason::Fault,
            });
            return;
        };
        // The settled rarity is logged as a change, so the item's history ends at the stored rarity (the audit).
        for (id, vnum, amount) in settled {
            items.log(ItemEvent {
                at: self.state.now,
                kind: ItemEventKind::Changed,
                item: Some(id),
                vnum,
                amount,
                source: SETTLED_CARD.into(),
                detail: Some(r#"{"rarity":[-2,0],"destroyed":1}"#.into()),
            });
        }
        if handed_over {
            items.mark_changed();
        }
        let new = NewPlayer {
            character: character.id,
            account,
            session,
            role,
            channel,
            codepage,
            name: character.name,
            appearance: Appearance {
                class: character.class,
                gender: character.gender,
                hair_style: character.hair_style,
                hair_color: character.hair_color,
            },
            levels: Levels {
                level: character.level,
                job: character.job_level,
                hero: character.hero_level,
            },
            hp: character.hp,
            mp: character.mp,
            speed: self.env.view().base_speed(character.class),
            items,
            progress: Progress::restore(&character.progress, self.state.now),
            companions: Companions::restore(character.progress.companions.iter().cloned()),
            save_version: character.save_version.max(save_floor),
        };
        let mut new = Player::new(new);
        if gold_handed_over {
            new.mark_progress_changed();
        }
        let Ok(player) = self.state.world.insert_player(new) else {
            self.state.outbound.push(Outbound::Refused {
                session,
                reason: DisconnectReason::Duplicate,
            });
            return;
        };
        if let Some(save) = self.state.world.save_state_mut(player) {
            save.saved_at = Some((character.map, character.cell));
        }
        let arrival = Arrival {
            map: character.map,
            cell: character.cell,
            never_saved: character.save_version == 0,
        };
        let place = self.place(player, arrival);

        for index in 0..self.env.registry.world_entry().len() {
            let Some(&(_, contributor)) = self.env.registry.world_entry().get(index) else {
                break;
            };
            let scope = Scope {
                system: contributor.system,
                during: "world entry",
                instance: None,
            };
            // A failed slot is reported and skipped: the player has no map yet, so there is nothing to drop.
            let _ = self.call(scope, |ctx| (contributor.function)(ctx, player));
        }
        self.state.entering = Some(player);
        let joined = self.join(player, place.map, place.cell, Cooldown::Restart).is_ok();
        self.state.entering = None;
        // Not dirty only when it stands where the database holds it: a saved character (a new one has nothing stored
        // by the world yet) on its stored cell, read with no later save of an older session in between (a takeover's
        // floor above the stored version means the row may be behind the database). Where it stands is read after
        // the join: a join handler may have moved it from the placement.
        let stands = self.state.world.player(player).and_then(world::Player::location);
        let as_stored = character.save_version > 0
            && save_floor <= character.save_version
            && stands.is_some_and(|at| at.map == character.map && at.cell == character.cell);
        if joined
            && as_stored
            && let Some(save) = self.state.world.save_state_mut(player)
        {
            save.dirty = false;
        }
        // A join that failed may still have landed it in safety (fault recovery): it is in the world all the same.
        if self.state.world.player(player).is_some_and(|p| p.location().is_some()) {
            self.report_presence(player, true);
            let _ = self.raise(Event::EnteredWorld { player });
        }
        if self.state.world.player(player).is_some() {
            self.schedule_periodic_save(player, true);
        }
    }

    /// Where an entering player stands: the placement system's choice, or the engine's rule, and the safe place when
    /// neither gives a walkable cell of an existing map.
    fn place(&mut self, player: PlayerKey, arrival: Arrival) -> Place {
        if let Some(placement) = self.env.registry.placement() {
            let scope = Scope {
                system: placement.system,
                during: "placement",
                instance: None,
            };
            if let Ok(place) = self.call(scope, |ctx| (placement.function)(ctx, player, arrival))
                && is_walkable(self.env.view(), place)
            {
                return place;
            }
        }
        default_place(self.env.view(), &mut self.state.rng, arrival)
    }

    /// Puts a player that stands nowhere on the base instance of a map of its channel ([`Shard::join_instance`]).
    pub(crate) fn join(
        &mut self,
        player: PlayerKey,
        map: MapId,
        cell: CellPos,
        cooldown: Cooldown,
    ) -> Result<(), Faulted> {
        let now = self.state.now;
        let Some(channel) = self.state.world.player(player).map(world::Player::channel) else {
            return Ok(());
        };
        let (instance, opened) = self.state.world.open_base_instance(channel, map, now);
        // A new instance is peopled before anyone joins it, so the first join draws its monsters and NPCs. A fault there
        // drops it (nobody stood on it): the player joins a bare instance of the map opened again, the map without its
        // monsters rather than no map; it winds down as any other once empty.
        let instance = if opened && self.raise(Event::InstanceOpened { instance }).is_err() {
            self.state.world.open_base_instance(channel, map, now).0
        } else {
            instance
        };
        self.join_instance(player, instance, cell, cooldown)
    }

    /// Puts a player that stands nowhere on a map instance: it stands there, the map join slots are sent to it, then
    /// `JoinedMap` is raised. A fault on the way moves it (and everyone of that instance) to the safe place.
    pub(crate) fn join_instance(
        &mut self,
        player: PlayerKey,
        instance: world::MapInstanceId,
        cell: CellPos,
        cooldown: Cooldown,
    ) -> Result<(), Faulted> {
        let now = self.state.now;
        if self.state.world.attach(player, instance, cell).is_err() {
            self.state.stats.stale_requests += 1;
            return Ok(());
        }
        if cooldown == Cooldown::Restart {
            self.state.world.entered_map(player, now);
        }
        // The instance is in use again: its wind-down, if it had one, is not needed.
        if let Some(timer) = self.state.wind_downs.remove(&instance) {
            self.state.timers.cancel(timer);
        }
        if let Some(joined) = self.state.world.player_mut(player) {
            joined.last_walk = None;
        }
        // The realm's directory hears of the map; an entry's join is not reported (the entry report that follows it
        // carries the map).
        if self.state.entering != Some(player)
            && let Some(p) = self.state.world.player(player)
            && let Some(at) = p.location()
        {
            let presence = Presence::MapChanged {
                character: p.character(),
                map: at.map,
            };
            self.state.outbound.push(Outbound::Realm {
                request: RealmRequest::Presence(presence),
            });
        }
        for index in 0..self.env.registry.map_join().len() {
            let Some(&(_, contributor)) = self.env.registry.map_join().get(index) else {
                break;
            };
            let scope = Scope::instance(contributor.system, "map join", instance);
            self.call(scope, |ctx| (contributor.function)(ctx, player))?;
        }
        self.raise(Event::JoinedMap { player })
    }

    /// Takes a player off its map: a warm instance gets its wind-down timer, then `LeftMap` is raised.
    pub(crate) fn leave(&mut self, player: PlayerKey) {
        let now = self.state.now;
        let Ok(left) = self.state.world.detach(player, now) else {
            return;
        };
        if let Some(epoch) = left.went_warm {
            let idle = self.env.view().world().map_idle_seconds();
            let instance = left.location.instance;
            let timer = self
                .state
                .timers
                .schedule(now.plus_seconds(idle), EngineTimer::WindDown { instance, epoch });
            if let Some(old) = self.state.wind_downs.insert(instance, timer) {
                self.state.timers.cancel(old);
            }
        }
        let _ = self.raise(Event::LeftMap {
            player,
            from: left.location,
        });
    }

    /// Moves a player to a map of its channel: off its map, onto the new one, then a save.
    fn change_map(&mut self, player: PlayerKey, map: MapId, cell: Option<CellPos>, cooldown: Cooldown) {
        let located = self.state.world.player(player).is_some_and(|p| p.location().is_some());
        let target = self.env.view().grid(map).and_then(|grid| match cell {
            Some(cell) => grid.is_walkable(cell).then_some(cell),
            None => random_open_cell(grid, &mut self.state.rng),
        });
        let (true, Some(cell)) = (located, target) else {
            self.state.stats.stale_requests += 1;
            return;
        };
        self.move_to(player, Destination::Base(map), cell, cooldown);
    }

    /// Moves a player to its own map again, on the instance it stands on ([`Request::RejoinMap`]): on its cell when it
    /// is still walkable, else the nearest walkable cell, else a random position ([`landing_cell`]); the safe place
    /// when its map is gone or has no walkable cell.
    ///
    /// Source: here (`docs/plan/phase-3.md`, D41): `at` is what tells the client which map to draw, so a map whose
    /// grid or client map changed is drawn anew only through a map change; the map change to one's own map exists
    /// (`player.teleport <map> <x> <y>`, reference server: a teleport with a map and a cell changes map, even to the
    /// same map). The same instance, not the base one: a player on a staging instance stays apart from the others.
    ///
    /// The portal cooldown does not start again, on its own map or at the safe place: a reload is not the player's
    /// action (brain, 2026-12-04; a teleport and a portal start it).
    fn rejoin_map(&mut self, player: PlayerKey) {
        let Some(at) = self.state.world.player(player).and_then(Player::location) else {
            self.state.stats.stale_requests += 1;
            return;
        };
        let view = self.env.view();
        let landing = view
            .grid(at.map)
            .and_then(|grid| landing_cell(grid, at.cell, &mut self.state.rng));
        if let Some(cell) = landing {
            self.move_to(player, Destination::Instance(at.instance), cell, Cooldown::Keep);
        } else {
            let safe = view.world().safe();
            self.change_map(player, safe.map, Some(safe.cell), Cooldown::Keep);
        }
    }

    /// The end of every map change: off its map, onto the destination on `cell` (checked by the caller), then a save.
    ///
    /// A fault of the leave (a `LeftMap` subscriber's) drops the instance left, which may be the destination of a
    /// rejoin: the player, off every map by then, joins the map's base instance instead, or the safe place, with the
    /// same cooldown. A connected player is never left without a map: if a join places nobody, it is disconnected.
    fn move_to(&mut self, player: PlayerKey, destination: Destination, cell: CellPos, cooldown: Cooldown) {
        let from = self
            .state
            .world
            .player(player)
            .and_then(Player::location)
            .map(|at| at.map);
        self.leave(player);
        let joined = match destination {
            Destination::Base(map) => self.join(player, map, cell, cooldown),
            Destination::Instance(instance) => {
                let joined = if self.state.world.instance(instance).is_some() {
                    self.join_instance(player, instance, cell, cooldown)
                } else {
                    Ok(())
                };
                // The instance is gone, or it did not take the player: its map's base instance, else safety.
                match joined {
                    Ok(()) if self.is_unplaced(player) => self.join_after_a_lost_instance(player, from, cell, cooldown),
                    joined => joined,
                }
            }
        };
        match joined {
            // A fault's recovery placed it or disconnected it.
            Err(Faulted) => {}
            Ok(()) if self.is_unplaced(player) => self.disconnect(player, DisconnectReason::Fault),
            Ok(()) => {
                self.save(player);
            }
        }
    }

    /// Whether `player` is in the world and stands on no map.
    fn is_unplaced(&self, player: PlayerKey) -> bool {
        self.state.world.player(player).is_some_and(|p| p.location().is_none())
    }

    /// Puts a rejoining player whose instance a fault dropped on its map again: the base instance of the map it left
    /// (`cell`, checked against the version), else the safe place.
    fn join_after_a_lost_instance(
        &mut self,
        player: PlayerKey,
        from: Option<MapId>,
        cell: CellPos,
        cooldown: Cooldown,
    ) -> Result<(), Faulted> {
        let view = self.env.view();
        let place = from
            .filter(|&map| view.grid(map).is_some_and(|grid| grid.is_walkable(cell)))
            .map_or_else(|| view.world().safe(), |map| Place { map, cell });
        self.join(player, place.map, place.cell, cooldown)
    }

    /// Draws a map instance's entities again ([`Request::RefreshEntities`]): `mapclear` to the instance, then, player
    /// by player in the instance's order, every map join slot that draws entities ([`game_api::MapJoinSlot::is_entity`])
    /// and differs by player (portals), then each shared one ([`game_api::MapJoinSlot::is_shared`]: monsters, ground
    /// items, NPCs) once for the whole instance, its packets written once (`Ctx::send_listing`): a map of 438 monsters
    /// and 100 players writes 438 `in 3`, not 43,800. Each player still gets its own slots first, in slot order. Each
    /// call is in the instance's fault scope. A fault ends it: the instance is gone, its players were moved to safety
    /// and joined the safe map with the whole join sequence.
    ///
    /// Source: reference server, its map clear extension (map clear broadcast to the instance, then every entity of
    /// the map again; no player is sent again), which its portal removal calls.
    fn refresh_entities(&mut self, instance: MapInstanceId) {
        if self.state.world.instance(instance).is_none() {
            self.state.stats.stale_requests += 1;
            return;
        }
        let State { world, text, .. } = &mut self.state;
        text.clear();
        proto::encode_into(&MapClear, text);
        world.broadcast(&self.env.content, Audience::Instance(instance), text);
        // Slot contributors cannot move players between instances (that is a request, run later), so the instance's
        // player list stays as it is while they run, unless a fault drops the instance.
        for index in 0.. {
            let Some(player) = self
                .state
                .world
                .instance(instance)
                .and_then(|map| map.players().get(index).copied())
            else {
                break;
            };
            for slot in 0..self.env.registry.map_join().len() {
                let Some(&(kind, contributor)) = self.env.registry.map_join().get(slot) else {
                    break;
                };
                if !kind.is_entity() || kind.is_shared() {
                    continue;
                }
                let scope = Scope::instance(contributor.system, "entity refresh", instance);
                if self.call(scope, |ctx| (contributor.function)(ctx, player)).is_err() {
                    return;
                }
            }
        }
        for slot in 0..self.env.registry.map_join().len() {
            let Some(&(kind, contributor)) = self.env.registry.map_join().get(slot) else {
                break;
            };
            if !kind.is_shared() {
                continue;
            }
            // Any player of the instance stands for all of them: the slot sends the same to each.
            let Some(player) = self
                .state
                .world
                .instance(instance)
                .and_then(|map| map.players().first().copied())
            else {
                return;
            };
            let scope = Scope::instance(contributor.system, "entity refresh", instance);
            // The call takes it: a fault's recovery (the safe map's join) lists to each joiner again.
            self.state.listing = Some(instance);
            if self.call(scope, |ctx| (contributor.function)(ctx, player)).is_err() {
                return;
            }
        }
    }

    /// Leaving the world: its periodic save is cancelled, a final save while it still stands on its map, off the map,
    /// `LeavingWorld`, then out of the players table.
    pub(crate) fn exit(&mut self, player: PlayerKey) {
        if let Some(timer) = self.state.save_timers.remove(&player) {
            self.state.timers.cancel(timer);
        }
        // A held answer is dropped with the player: its outcome is in the final save, and the next entry shows it.
        if let Some(timer) = self.state.durable_retries.remove(&player) {
            self.state.timers.cancel(timer);
        }
        let final_save = self.save(player).or_else(|| self.outstanding(player));
        self.leave(player);
        let _ = self.raise(Event::LeavingWorld { player });
        if let Ok((left, _)) = self.state.world.remove_player(player, self.state.now) {
            self.state.outbound.push(Outbound::Realm {
                request: RealmRequest::Presence(Presence::Left {
                    character: left.character(),
                }),
            });
            self.state.outbound.push(Outbound::Left {
                session: left.session(),
                character: left.character(),
                final_save,
            });
        }
    }

    /// Sends a snapshot of a player to be saved if its saved state changed (its position on a base map, its items,
    /// tattoos or item events) or its cell is blocked; the version sent. Only a base map's place is saved: off one
    /// (or on no map) the snapshot keeps the place of the last one, so the items, tattoos and events changed there
    /// are still saved by the periodic, channel-move and exit saves (council P4B, Y5). The dirty flag clears when the
    /// place is saved and is set again if the save fails ([`crate::Inbound::SaveDone`]).
    pub(crate) fn save(&mut self, player: PlayerKey) -> Option<u64> {
        self.save_with(player, false)
    }

    /// [`Shard::save`]; `force` sends a snapshot even when nothing changed since the last one (a held answer's save,
    /// D141: the answer waits for a version of its own).
    fn save_with(&mut self, player: PlayerKey, force: bool) -> Option<u64> {
        let part = self.save_part(player, force)?;
        let version = part.version;
        self.send_part(part);
        Some(version)
    }

    /// The snapshot [`Shard::save_with`] sends, numbered and noted as sent, without sending it: a single save's, or a
    /// part of a joint save or of a save with realm rows.
    fn save_part(&mut self, player: PlayerKey, force: bool) -> Option<SavePart> {
        let view = self.env.view();
        let saving = self.state.world.player(player)?;
        let character = saving.character();
        // Items, tattoos, skills, the quick bar, saved buffs, HP and MP are saved wherever the player stands.
        let vitals = (saving.hp, saving.mp);
        let levels = saving.levels;
        let looks = saving.appearance;
        // A running saved buff's time left shrinks: every save writes it (council P5B, W19).
        let saved_buffs = saving.progress().buffs.iter().any(|buff| buff.ends > self.state.now);
        let items_changed =
            saving.items().is_changed() || saving.progress_changed() || saved_buffs || saving.save().vitals != vitals;
        let on_base = saving
            .location()
            .filter(|location| view.map(location.map).is_some_and(|map| map.flags().is_base()));
        let place = if let Some(location) = on_base {
            // A cell a commit blocked before its grid reconcile moved the player (a save in between, the final save of
            // an exit) is never saved: the save takes the place the reconcile would land it on, so the next entry does
            // not draw a random place (PR #9 review). That is a change to save even when the player has not moved since
            // its last save (its state clean): its stored cell is the blocked one (PR #9 review). In the reconcile's
            // order (council P3B r2, W4): the nearest walkable cell within the landing radius, else the grid's first
            // open (or walkable) cell, else the safe place. Nothing is drawn: a save draws nothing from the shard's
            // generator.
            let landing = view
                .grid(location.map)
                .filter(|grid| !grid.is_walkable(location.cell))
                .map(|grid| {
                    nearest_walkable_cell(grid, location.cell, LANDING_RADIUS)
                        .or_else(|| first_open_cell(grid))
                        .map_or_else(
                            || view.world().safe(),
                            |cell| Place {
                                map: location.map,
                                cell,
                            },
                        )
                });
            if !force && !saving.save().dirty && !items_changed && landing.is_none() {
                return None;
            }
            landing.unwrap_or(Place {
                map: location.map,
                cell: location.cell,
            })
        } else {
            // Off a base map the position is not saved, and its changes stay dirty for the next save on one.
            let (map, cell) = saving.save().saved_at?;
            if !force && !items_changed {
                return None;
            }
            Place { map, cell }
        };
        let save = self.state.world.save_state_mut(player)?;
        save.version += 1;
        save.sent = save.version;
        if on_base.is_some() {
            save.dirty = false;
        }
        save.saved_at = Some((place.map, place.cell));
        save.vitals = vitals;
        let version = save.version;
        // Every item in every snapshot, not only when they changed: a snapshot may be replaced by a newer one before it
        // is written, or handed to a newer session on a takeover, and each must hold the whole state
        // (`docs/spec/world/saves.md` §4). The store writes only the rows that changed.
        let items = self.state.world.take_items_snapshot(player, version)?;
        let progress = self
            .state
            .world
            .take_progress_snapshot(player, version, self.state.now)?;
        let session = self.state.world.player(player)?.session();
        Some(SavePart {
            character,
            session,
            snapshot: SaveSnapshot {
                map: place.map,
                cell: place.cell,
                hp: vitals.0,
                mp: vitals.1,
                levels,
                items,
                progress,
                class: looks.class,
                gender: looks.gender,
                hair_style: looks.hair_style,
                hair_color: looks.hair_color,
            },
            version,
        })
    }

    /// Saves two players in one joint save (D156, [`Request::SaveJoint`]): a snapshot of each, forced, both held
    /// answers noted as saved by it. When either left (a stale request) neither is saved here: the action that asked
    /// is applied to both or to neither, and their own saves carry on.
    pub(crate) fn save_joint(&mut self, players: [PlayerKey; 2]) {
        let [a, b] = players;
        if a == b || self.state.world.player(a).is_none() || self.state.world.player(b).is_none() {
            self.state.stats.stale_requests += 1;
            return;
        }
        let Some(first) = self.save_part(a, true) else {
            self.state.stats.stale_requests += 1;
            return;
        };
        let Some(second) = self.save_part(b, true) else {
            // `a`'s snapshot is numbered already: sent alone, it is still the newest state of `a`.
            self.state.stats.stale_requests += 1;
            self.send_part(first);
            return;
        };
        self.state.world.held_saved_as(a, first.version);
        self.state.world.held_saved_as(b, second.version);
        self.state.next_joint += 1;
        self.state.outbound.push(Outbound::SaveJoint {
            saves: Box::new([first, second]),
            id: JointId(self.state.next_joint),
        });
    }

    /// Saves a player with the realm rows of an operation the realm reserved (D156, [`Request::SaveWith`]): a forced
    /// snapshot, its held answer noted as saved by it.
    pub(crate) fn save_with_realm(&mut self, player: PlayerKey, op: RealmOpId, write: RealmWrite) {
        let Some(part) = self.save_part(player, true) else {
            self.state.stats.stale_requests += 1;
            return;
        };
        self.state.world.held_saved_as(player, part.version);
        self.state.outbound.push(Outbound::SaveWith {
            save: Box::new(part),
            realm: write,
            op_id: op,
        });
    }

    /// Sends one part as a single save.
    fn send_part(&mut self, part: SavePart) {
        self.state.outbound.push(Outbound::Save {
            character: part.character,
            session: part.session,
            snapshot: part.snapshot,
            version: part.version,
        });
    }

    /// Sends the save of every answer held since the last call and not saved yet (D141, from [`Shard::settle`]), in
    /// the order first held.
    pub(crate) fn save_holds(&mut self) {
        let mut holding = core::mem::take(&mut self.state.holding);
        self.state.world.take_holding(&mut holding);
        for &player in &holding {
            self.save_held(player);
        }
        holding.clear();
        self.state.holding = holding;
    }

    /// Sends a save for `player`'s held answer if it has one waiting for its save or whose save failed: a snapshot of
    /// its own, wherever the player stands, numbered above every one before; the answer is released when that
    /// version (or a later one) is stored.
    pub(crate) fn save_held(&mut self, player: PlayerKey) {
        let waiting = self
            .state
            .world
            .player(player)
            .and_then(|p| p.interaction()?.held())
            .is_some_and(|held| held.version().is_none() || held.is_delayed());
        if !waiting {
            return;
        }
        if let Some(version) = self.save_with(player, true) {
            self.state.world.held_saved_as(player, version);
        }
    }

    /// A save of `player` up to `version` failed: if it held the player's held answer, the player is told once that
    /// saving is delayed, and the save is sent again every `[economy] durable_retry_ms` until it is stored (D141).
    pub(crate) fn held_save_failed(&mut self, player: PlayerKey, version: u64) {
        let covered = self
            .state
            .world
            .player(player)
            .and_then(|p| p.interaction()?.held()?.version())
            .is_some_and(|held| held <= version);
        if !covered {
            return;
        }
        if self.state.world.held_delayed(player)
            && let Some(character) = self.state.world.player(player).map(world::Player::character)
        {
            let line = Speech {
                speaker: EntityRef::player(character).into(),
                color: ChatColor::RED,
                message: ChatText::new(SAVE_DELAYED),
            };
            let State { world, text, .. } = &mut self.state;
            text.clear();
            proto::encode_into(&line, text);
            world.send_now(player, text);
        }
        if !self.state.durable_retries.contains_key(&player) {
            let retry = u64::from(self.env.view().world().economy().durable_retry_ms);
            let at = self.state.now.plus_millis(retry);
            let timer = self.state.timers.schedule(at, EngineTimer::DurableRetry { player });
            self.state.durable_retries.insert(player, timer);
        }
    }

    /// The newest save of a player sent and not answered yet: a leave or a channel move with nothing new to save
    /// still waits for it (D22: an earlier save may be the one that holds the last change).
    fn outstanding(&self, player: PlayerKey) -> Option<u64> {
        self.state.world.player(player).and_then(|p| p.save().outstanding())
    }

    /// Schedules a player's next periodic save: one interval from now, or for the first, a random point within the
    /// first interval, so the saves of players who entered together spread out (D28).
    pub(crate) fn schedule_periodic_save(&mut self, player: PlayerKey, first: bool) {
        let interval = u64::from(self.env.view().world().save_interval_seconds()) * 1000;
        let delay = if first {
            self.state.rng.between(1, interval.max(1))
        } else {
            interval
        };
        let at = self.state.now.plus_millis(delay);
        let key = self.state.timers.schedule(at, EngineTimer::Save { player });
        if let Some(earlier) = self.state.save_timers.insert(player, key) {
            self.state.timers.cancel(earlier);
        }
    }

    /// Ends a player's connection.
    pub(crate) fn disconnect(&mut self, player: PlayerKey, reason: DisconnectReason) {
        if let Some(session) = self.state.world.player(player).map(world::Player::session) {
            self.state.outbound.push(Outbound::Disconnect { session, reason });
        }
    }

    /// Runs a request a system made.
    pub(crate) fn perform(&mut self, request: Request) {
        match request {
            Request::ChangeMap { player, map, cell } => self.change_map(player, map, cell, Cooldown::Restart),
            Request::RejoinMap { player } => self.rejoin_map(player),
            Request::RefreshEntities { instance } => self.refresh_entities(instance),
            Request::Save { player } => {
                self.save(player);
            }
            Request::Disconnect { player, reason } => self.disconnect(player, reason),
            Request::MoveChannel { player, channel } => {
                let Some(session) = self.state.world.player(player).map(world::Player::session) else {
                    self.state.stats.stale_requests += 1;
                    return;
                };
                let after_save = self.save(player).or_else(|| self.outstanding(player));
                self.state.outbound.push(Outbound::ChannelMove {
                    session,
                    channel,
                    after_save,
                });
            }
            Request::Realm(request) => self.state.outbound.push(Outbound::Realm { request }),
            Request::SaveJoint { players } => self.save_joint(players),
            Request::SaveWith { player, op, write } => self.save_with_realm(player, op, write),
            Request::SyncPresence { player } => self.report_presence(player, false),
        }
    }

    /// What the realm's directory keeps of a player now ([`Profile`]); `None` when it is not in the world.
    fn profile(&self, player: PlayerKey) -> Option<Profile> {
        let p = self.state.world.player(player)?;
        let social = p.progress().social();
        let map = p
            .location()
            .map(|at| at.map)
            .or_else(|| p.save().saved_at.map(|(map, _)| map))?;
        Some(Profile {
            name: p.name.clone(),
            channel: p.channel(),
            map,
            level: p.levels.level,
            hero_level: p.levels.hero,
            class: p.appearance.class,
            gender: p.appearance.gender,
            options: social.options,
            muted_until: social.muted_until.map(|at| at.0),
            family: self
                .state
                .world
                .social()
                .cache(player)
                .and_then(|cache| cache.family.as_ref())
                .map(|family| family.id),
        })
    }

    /// Reports a player's presence to the realm (D154): its entry, or a change of what the directory keeps.
    pub(crate) fn report_presence(&mut self, player: PlayerKey, entered: bool) {
        let Some(profile) = self.profile(player) else {
            return;
        };
        let Some(character) = self.state.world.player(player).map(Player::character) else {
            return;
        };
        let profile = Box::new(profile);
        let presence = if entered {
            Presence::Entered { character, profile }
        } else {
            Presence::Updated { character, profile }
        };
        self.state.outbound.push(Outbound::Realm {
            request: RealmRequest::Presence(presence),
        });
    }
}

/// Whether a map join starts the player's portal cooldown again (`Player::map_changed_at`): the player's own map
/// changes (entering the world, a portal, a teleport) do; a reload's rejoin does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cooldown {
    /// It starts again.
    Restart,
    /// It runs on from the last map change.
    Keep,
}

/// Where a map change puts a player.
#[derive(Clone, Copy, Debug)]
enum Destination {
    /// The base instance of a map on the player's channel (opened if cold).
    Base(MapId),
    /// An instance that is open.
    Instance(MapInstanceId),
}

/// Whether `place` is a walkable cell of a map of the version.
fn is_walkable(view: View<'_, EngineReads>, place: Place) -> bool {
    view.grid(place.map).is_some_and(|grid| grid.is_walkable(place.cell))
}

/// The engine's placement: the stored cell when it is walkable; a random position of the stored map when it is not
/// ([`random_open_cell`]; reference server, character load); the safe place when the map is gone or has no walkable
/// cell.
fn default_place(view: View<'_, EngineReads>, rng: &mut Rng, arrival: Arrival) -> Place {
    let safe = view.world().safe();
    let Some(grid) = view.grid(arrival.map) else {
        return safe;
    };
    if grid.is_walkable(arrival.cell) {
        return Place {
            map: arrival.map,
            cell: arrival.cell,
        };
    }
    random_open_cell(grid, rng).map_or(safe, |cell| Place { map: arrival.map, cell })
}

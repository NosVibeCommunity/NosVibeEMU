//! Death and revival (`docs/spec/combat/death.md`).
//!
//! A monster's death: `die` to its instance, `Died` with its first damager, then its despawn. A player's: `die` to
//! its map, `Died`, its MP at 0; then the revival of its instance's kind ([`RevivePolicy`], chosen by [`policy`]): the
//! dialog after a delay, its two answers (`revival`), and a revival at the save point when it does not answer.

use crate::{Reads, entity_ref, hit, regen};
use content::{CellPos, Revive as ReviveRules, SavePoint};
use game_api::items::{ItemEvent, ItemEventKind, ItemPlace};
use game_api::{Audience, Ctx, Entity, Event, MapInstanceId, MonsterKey, PacketError, PlayerKey, Request};
use ids::{ItemVnum, Pocket};
use packets::chat::ChatText;
use packets::combat::{Died, Revival as Answer, Revive};
use packets::entity::EntityRef;
use packets::items::{PocketEntry, PocketSlot};
use packets::movement::Teleported;
use packets::ui::{Dialog, DialogAnswer};
use std::borrow::Cow;

/// `revival 0`: revive in place (paying above the free level).
pub const PAY: u8 = 0;

/// `revival 1`: revive at the save point.
pub const DONT_PAY: u8 = 1;

/// The dialog's text below and up to the free level (`REVIVE_DIALOG_FREE`; `{0}`: that level).
pub const DIALOG_FREE: &str = "Do you want to revive? It will be free until level {0}.";

/// The dialog's text above the free level (`REVIVE_DIALOG_SEEDS_OF_POWER`; `{0}`: the amount of the item).
pub const DIALOG_PAID: &str = "Do you want to revive? It will cost you {0} Seeds of Power";

/// How many cells are drawn around a save point before its own cell is taken.
const DRAWS: u32 = 16;

/// When a dead player's revival happens, in milliseconds after its death.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deadlines {
    /// When the dialog is offered; `None`: no dialog.
    pub dialog_ms: Option<u64>,
    /// When it revives at the save point without an answer.
    pub forced_ms: u64,
}

/// A revival.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Revival {
    /// Where it died, with this percent of its HP and MP maxima, paying `cost` (an item and its amount) first; at the
    /// save point instead when it cannot pay.
    InPlace {
        /// The percent of the maxima.
        percent: u8,
        /// What it costs.
        cost: Option<(ItemVnum, u32)>,
    },
    /// At the save point of the map, with this percent of its maxima (0: 1 HP and 1 MP).
    SavePoint {
        /// The percent of the maxima.
        percent: u8,
    },
}

/// What a death and its revival do on an instance of one kind (`death.md` §3): the seam later kinds (time-spaces,
/// arenas, raids, miniland) add their own behind. One implementation in this phase, [`OpenWorld`].
pub trait RevivePolicy {
    /// Its name.
    fn name(&self) -> &'static str;
    /// When the dialog comes and when the forced revival does.
    fn deadlines(&self, rules: &ReviveRules, save: &SavePoint) -> Deadlines;
    /// The revival an answer asks for (`pay`: `revival 0`), for a player of `level`.
    fn answer(&self, rules: &ReviveRules, save: &SavePoint, level: u8, pay: bool) -> Revival;
    /// The revival without an answer.
    fn forced(&self, rules: &ReviveRules, save: &SavePoint) -> Revival;
    /// The dialog's text for a player of `level`.
    fn dialog(&self, rules: &ReviveRules, level: u8) -> String;
}

/// The open world's revival (every map of this phase).
///
/// Source: reference server, the base map revival: the dialog 2 s after death, the forced revival at the save point
/// after 30 s; on a map whose dead revive without a dialog (its NosVille) the forced revival after 2 s with half the
/// HP and MP; an answer to pay revives in place, free with full HP and MP up to level 20, above it for 10 Seeds of
/// Power with half (at the save point without them); the other answer at the save point with 1 HP and 1 MP (the save point's share of the maxima here, as the forced
/// revival). The
/// numbers are the content's (`progression.toml` `[revive]`, `world.toml` `[[respawn]]`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenWorld;

impl RevivePolicy for OpenWorld {
    fn name(&self) -> &'static str {
        "open_world"
    }

    fn deadlines(&self, rules: &ReviveRules, save: &SavePoint) -> Deadlines {
        let dialog = u64::from(rules.dialog_delay_ms);
        if save.ask {
            Deadlines {
                dialog_ms: Some(dialog),
                forced_ms: u64::from(rules.forced_delay_ms).max(dialog),
            }
        } else {
            Deadlines {
                dialog_ms: None,
                forced_ms: dialog,
            }
        }
    }

    fn answer(&self, rules: &ReviveRules, save: &SavePoint, level: u8, pay: bool) -> Revival {
        if !pay {
            return Revival::SavePoint { percent: save.percent };
        }
        if level <= rules.free_up_to_level {
            return Revival::InPlace {
                percent: 100,
                cost: None,
            };
        }
        Revival::InPlace {
            percent: rules.paid_percent,
            cost: (rules.item_amount > 0).then(|| (ItemVnum::new(rules.item), rules.item_amount)),
        }
    }

    fn forced(&self, _rules: &ReviveRules, save: &SavePoint) -> Revival {
        Revival::SavePoint { percent: save.percent }
    }

    fn dialog(&self, rules: &ReviveRules, level: u8) -> String {
        if level <= rules.free_up_to_level {
            DIALOG_FREE.replace("{0}", &rules.free_up_to_level.to_string())
        } else {
            DIALOG_PAID.replace("{0}", &rules.item_amount.to_string())
        }
    }
}

/// The revival policy of an instance, by its kind. Every instance of this phase is a map of the open world.
#[must_use]
pub fn policy(_ctx: &Ctx<'_>, _instance: MapInstanceId) -> &'static dyn RevivePolicy {
    &OpenWorld
}

/// The rules a dead player's revival reads: `[revive]` and the save point of the map it stands on.
fn rules(ctx: &Ctx<'_>, player: PlayerKey) -> Option<(ReviveRules, SavePoint, MapInstanceId, u8)> {
    let view = ctx.view::<Reads>();
    let p = ctx.player(player)?;
    let at = p.location()?;
    let save = view.world().respawn(at.map);
    Some((*view.progression().revive(), save, at.instance, p.levels.level))
}

/// A monster's death: `die` to its instance, `Died` (with its first damager), then its despawn with its placement's
/// respawn (`DespawnMonster`, after `Died`'s subscribers, which find it standing with 0 HP and its attacker record).
///
/// Source: reference server, a monster's death (the death packet, the rewards of its damagers, its removal and
/// respawn); plan D90.
pub fn monster_died(ctx: &mut Ctx<'_>, key: MonsterKey, killer: Option<Entity>) {
    let Some(me) = entity_ref(ctx.world(), Entity::Monster(key)) else {
        return;
    };
    let killer_ref = killer.and_then(|k| entity_ref(ctx.world(), k)).unwrap_or(me);
    ctx.broadcast(
        Audience::Instance(key.instance()),
        &Died {
            entity: me,
            killer: killer_ref,
        },
    );
    let first_damager = ctx
        .attackers(key)
        .iter()
        .find(|attacker| attacker.damage > 0)
        .map(|attacker| attacker.entity);
    ctx.emit(Event::Died {
        entity: Entity::Monster(key),
        killer,
        first_damager,
    });
    ctx.emit(Event::DespawnMonster {
        monster: key,
        respawn: true,
    });
}

/// A player's death: dead from now (its cast dropped, no regeneration), MP 0, `die` to its map, `Died`. The revival
/// runs on the map tick ([`crate::tick`]).
///
/// Source: reference server, a character's death (the death packet to the map; MP set to 0 (a second later there:
/// at once here, `death.md` question 2); the revival procedure of the map's kind).
pub fn player_died(ctx: &mut Ctx<'_>, key: PlayerKey, killer: Option<Entity>) {
    let now = ctx.now();
    let Some(p) = ctx.player_mut(key) else {
        return;
    };
    let Some(instance) = p.instance() else {
        return;
    };
    p.fight.dead_since = Some(now);
    p.fight.revive_asked = false;
    p.fight.cast = None;
    p.fight.regen_at = None;
    p.flags.sitting = false;
    p.mp = 0;
    let me = EntityRef::player(p.character());
    let killer_ref = killer.and_then(|k| entity_ref(ctx.world(), k)).unwrap_or(me);
    // A monster is named by its client ID, which only its own instance knows: a linked map would read another.
    let audience = match killer {
        Some(Entity::Monster(_) | Entity::Npc(_)) => Audience::Instance(instance),
        _ => Audience::Map(instance),
    };
    ctx.broadcast(
        audience,
        &Died {
            entity: me,
            killer: killer_ref,
        },
    );
    ctx.emit(Event::Died {
        entity: Entity::Player(key),
        killer,
        first_damager: None,
    });
}

/// The revival deadlines of a dead player on the tick: the dialog once its time came, the forced revival once its
/// time came.
pub fn on_tick(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let now = ctx.now();
    let Some((dead_since, asked)) = ctx
        .player(player)
        .and_then(|p| p.fight.dead_since.map(|since| (since, p.fight.revive_asked)))
    else {
        return;
    };
    let Some((rules, save, instance, level)) = rules(ctx, player) else {
        return;
    };
    let policy = policy(ctx, instance);
    let deadlines = policy.deadlines(&rules, &save);
    let dead_for = now.millis_since(dead_since);
    if dead_for >= deadlines.forced_ms {
        revive(ctx, player, policy.forced(&rules, &save));
        return;
    }
    if !asked && deadlines.dialog_ms.is_some_and(|dialog| dead_for >= dialog) {
        let text = policy.dialog(&rules, level);
        let dialog = Dialog {
            yes: DialogAnswer {
                header: "revival",
                arguments: Cow::Borrowed(&[PAY as i64]),
            },
            no: DialogAnswer {
                header: "revival",
                arguments: Cow::Borrowed(&[DONT_PAY as i64]),
            },
            message: ChatText::new(&text),
        };
        ctx.send(player, &dialog);
        if let Some(p) = ctx.player_mut(player) {
            p.fight.revive_asked = true;
        }
    }
}

/// `revival <0|1>`: the answer to the revival dialog, from a dead player that was offered it.
///
/// Source: reference server, the revival handler (only for the dead; the revival of the map's kind).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `revival`; [`PacketError::NotNow`] from a living player, one not
/// offered the dialog, or an answer that is neither 0 nor 1.
pub fn revival(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: Answer = game_api::decode(line)?;
    let offered = ctx
        .player(player)
        .is_some_and(|p| p.fight.is_dead() && p.fight.revive_asked);
    if !offered || packet.kind > DONT_PAY {
        return Err(PacketError::NotNow);
    }
    let (rules, save, instance, level) = rules(ctx, player).ok_or(PacketError::NotNow)?;
    let revival = policy(ctx, instance).answer(&rules, &save, level, packet.kind == PAY);
    revive(ctx, player, revival);
    Ok(())
}

/// Brings a dead player back: it pays what an in-place revival costs (at the save point when it cannot), its HP and
/// MP are set, `revive` goes to its map and `stat` to it; at the save point it is moved there (`tp` on its own map, a
/// map change to another). `Revived` follows.
///
/// Source: reference server, the revival (the player restored, moved to its respawn when it did not pay, the revive
/// packet to the map, its stats refreshed).
pub fn revive(ctx: &mut Ctx<'_>, player: PlayerKey, revival: Revival) {
    let Some(at) = ctx
        .player(player)
        .filter(|p| p.fight.is_dead())
        .and_then(game_api::Player::location)
    else {
        return;
    };
    let revival = match revival {
        Revival::InPlace {
            cost: Some((item, amount)),
            ..
        } if !pay(ctx, player, item, amount) => {
            let percent = ctx.view::<Reads>().world().respawn(at.map).percent;
            Revival::SavePoint { percent }
        }
        other => other,
    };
    let percent = match revival {
        Revival::InPlace { percent, .. } | Revival::SavePoint { percent } => percent,
    };
    let (hp_max, mp_max) = hit::maxima_of_player(ctx, player);
    let share = |max: u32| {
        if percent == 0 {
            1.min(max)
        } else {
            u32::try_from(u64::from(max) * u64::from(percent) / 100)
                .unwrap_or(max)
                .max(1.min(max))
        }
    };
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    p.fight.dead_since = None;
    p.fight.revive_asked = false;
    p.hp = share(hp_max);
    p.mp = share(mp_max);
    let me = EntityRef::player(p.character());
    ctx.broadcast(Audience::Map(at.instance), &Revive { entity: me, lives: 0 });
    hit::send_vitals(ctx, player);
    if let Revival::SavePoint { .. } = revival {
        let save = ctx.view::<Reads>().world().respawn(at.map);
        let cell = draw_cell(ctx, save.place.map, save.place.cell, save.radius);
        if save.place.map == at.map {
            if ctx.move_player(player, cell).is_ok()
                && let Some(p) = ctx.player_mut(player)
            {
                p.last_walk = None;
                let tp = Teleported {
                    entity: me,
                    x: cell.x,
                    y: cell.y,
                    unknown_4: 0,
                };
                ctx.broadcast(Audience::Map(at.instance), &tp);
            }
        } else {
            ctx.request(Request::ChangeMap {
                player,
                map: save.place.map,
                cell: Some(cell),
            });
        }
    }
    regen::arm(ctx, player);
    ctx.emit(Event::Revived { player });
}

/// A walkable cell drawn within `radius` of `centre` on `map` ([`DRAWS`] tries), else `centre`.
fn draw_cell(ctx: &mut Ctx<'_>, map: ids::MapId, centre: CellPos, radius: u8) -> CellPos {
    let Some(grid) = ctx.view::<Reads>().grid(map) else {
        return centre;
    };
    if radius == 0 {
        return centre;
    }
    let span = u64::from(radius) * 2 + 1;
    for _ in 0..DRAWS {
        let dx = ctx.rng().below(span);
        let dy = ctx.rng().below(span);
        let shift = |value: u16, delta: u64| {
            let delta = u16::try_from(delta).unwrap_or(0);
            (value + delta).checked_sub(u16::from(radius))
        };
        if let (Some(x), Some(y)) = (shift(centre.x, dx), shift(centre.y, dy)) {
            let cell = CellPos::new(x, y);
            if grid.is_walkable(cell) {
                return cell;
            }
        }
    }
    centre
}

/// Takes `amount` of `item` out of the player's main and etc pockets, stack by stack in slot order; whether it held
/// that many (nothing is taken otherwise). Each stack changed is logged (`changed`, or `destroyed` when it is used up;
/// source `revival`) and its slot sent (`ivn`).
fn pay(ctx: &mut Ctx<'_>, player: PlayerKey, item: ItemVnum, amount: u32) -> bool {
    const POCKETS: [Pocket; 2] = [Pocket::Main, Pocket::Etc];
    let now = ctx.now();
    let Some(p) = ctx.player_mut(player) else {
        return false;
    };
    let held: u32 = POCKETS
        .iter()
        .flat_map(|&pocket| p.items().pocket(pocket))
        .filter(|(_, stack)| stack.vnum == item)
        .map(|(_, stack)| u32::from(stack.amount))
        .sum();
    if held < amount {
        return false;
    }
    let mut left = amount;
    for pocket in POCKETS {
        while left > 0 {
            let Some(p) = ctx.player_mut(player) else {
                return false;
            };
            let items = p.items_mut();
            let Some((slot, have)) = items
                .pocket(pocket)
                .find(|(_, stack)| stack.vnum == item)
                .map(|(slot, stack)| (slot, stack.amount))
            else {
                break;
            };
            let place = ItemPlace::Pocket(pocket, slot);
            let take = u16::try_from(left).unwrap_or(u16::MAX).min(have);
            left -= u32::from(take);
            let entry = if take == have {
                let Some(gone) = items.remove(place) else {
                    break;
                };
                items.log(ItemEvent {
                    at: now,
                    kind: ItemEventKind::Destroyed,
                    item: Some(gone.id),
                    vnum: gone.vnum,
                    amount: gone.amount,
                    source: "revival".into(),
                    detail: None,
                });
                PocketEntry::Empty { slot }
            } else {
                let Some(stack) = items.get_mut(place) else {
                    break;
                };
                stack.amount -= take;
                let (id, after) = (stack.id, stack.amount);
                items.log(ItemEvent {
                    at: now,
                    kind: ItemEventKind::Changed,
                    item: Some(id),
                    vnum: item,
                    amount: after,
                    source: "revival".into(),
                    detail: Some(format!("{{\"amount\":[{have},{after}]}}").into()),
                });
                PocketEntry::Stack {
                    slot,
                    item,
                    amount: after,
                }
            };
            ctx.send(player, &PocketSlot { pocket, entry });
        }
    }
    true
}

//! The client model (`docs/spec/content/reload.md` §7): what a probe client believes from what it was sent, the
//! way the game client keeps it: its cell, its speed, the client map it draws, the portals and the players drawn on it,
//! its character window (`sc`, the maxima of `stat`) and its worn items (`equip`).

use content::CellPos;
use ids::MapId;
use std::collections::{BTreeMap, BTreeSet};

/// What one probe client believes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClientModel {
    /// Its character's number (`at`, `tp`, `cond` name it).
    character: u64,
    /// The client map it draws (the second field of `at`).
    pub client_map: Option<MapId>,
    /// Its cell: from `at` and `tp`, and the target of each walk it sends (a refused walk is answered with `tp`).
    pub cell: Option<CellPos>,
    /// Its speed (`cond`).
    pub speed: Option<u8>,
    /// The `gp` lines drawn on its map, by portal ID: a map join (`at`) and `mapclear` clear them.
    pub portals: BTreeMap<u32, String>,
    /// The other players drawn (`in 1`, until `out 1`), by character number: a map join (`at`) clears them.
    pub players: BTreeSet<u64>,
    /// The character window's last `sc` line.
    pub statistics: Option<String>,
    /// The HP and MP maxima of its last `stat`.
    pub maxima: Option<(u32, u32)>,
    /// Its last `equip` line.
    pub equipment: Option<String>,
}

impl ClientModel {
    /// A client playing `character`, before anything was sent to it.
    #[must_use]
    pub fn new(character: u64) -> Self {
        Self {
            character,
            ..Self::default()
        }
    }

    /// Reads one line the client received.
    ///
    /// Sources: `at <character> <client map> <x> <y> …` (the map join: the client loads the map and forgets what it
    /// drew), `mapclear` (the client forgets the map's entities; whether it forgets the players too is open question 2
    /// of `reload.md`: the model keeps them), `gp <x> <y> <to> <type> <id> <disabled>` (a portal drawn, or drawn again
    /// in place), `in 1 <name> - <character> …` and `out 1 <character>` (a player drawn and gone), `tp 1 <character>
    /// <x> <y> 0` and `cond 1 <character> 0 0 <speed>` (`docs/spec/world/packets.md`); `sc` (kept whole), `stat <hp>
    /// <hp max> <mp> <mp max> …` and `equip` (kept whole) (`docs/spec/stats/api.md` §2, `docs/spec/items/packets.md`).
    pub fn read(&mut self, line: &str) {
        let mut fields = line.split(' ');
        let header = fields.next().unwrap_or_default();
        let numbers: Vec<i64> = fields.clone().map(|field| field.parse().unwrap_or(i64::MIN)).collect();
        let mine = |at: usize| numbers.get(at).copied() == i64::try_from(self.character).ok();
        let cell = |x: usize, y: usize| -> Option<CellPos> {
            Some(CellPos::new(
                u16::try_from(*numbers.get(x)?).ok()?,
                u16::try_from(*numbers.get(y)?).ok()?,
            ))
        };
        match header {
            "at" if mine(0) => {
                self.client_map = numbers.get(1).and_then(|&map| u16::try_from(map).ok()).map(MapId::new);
                self.cell = cell(2, 3);
                self.portals.clear();
                self.players.clear();
            }
            "in" if numbers.first() == Some(&1) => {
                if let Some(character) = numbers.get(3).and_then(|&n| u64::try_from(n).ok()) {
                    self.players.insert(character);
                }
            }
            "out" if numbers.first() == Some(&1) => {
                if let Some(character) = numbers.get(1).and_then(|&n| u64::try_from(n).ok()) {
                    self.players.remove(&character);
                }
            }
            "mapclear" => self.portals.clear(),
            "gp" => {
                if let Some(id) = numbers.get(4).and_then(|&id| u32::try_from(id).ok()) {
                    self.portals.insert(id, line.to_owned());
                }
            }
            // A player's (kind 1): a mate's `tp 2` or `cond 2` may carry the same number as its client ID.
            "tp" if numbers.first() == Some(&1) && mine(1) => self.cell = cell(2, 3),
            "cond" if numbers.first() == Some(&1) && mine(1) => {
                self.speed = numbers.get(4).and_then(|&speed| u8::try_from(speed).ok())
            }
            "sc" => self.statistics = Some(line.to_owned()),
            "stat" => {
                let number = |at: usize| numbers.get(at).and_then(|&n| u32::try_from(n).ok());
                self.maxima = number(1).zip(number(3));
            }
            "equip" => self.equipment = Some(line.to_owned()),
            _ => {}
        }
    }

    /// The client walks to `cell`: it moves there at once, and the server answers a refusal with `tp`.
    pub const fn walked(&mut self, cell: CellPos) {
        self.cell = Some(cell);
    }
}

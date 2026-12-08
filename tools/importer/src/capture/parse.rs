//! Reading the capture: one pass over its lines, keeping what the content is made from (`docs/spec/content/capture.md`
//! §1–§2). Nothing here checks against the content: that is the other modules' work.

use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

/// A placement's kind: `in 3` a monster, `in 2` an NPC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// `in 3`.
    Monster,
    /// `in 2`.
    Npc,
}

impl Kind {
    /// Its name in reports and override files.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Monster => "monster",
            Self::Npc => "npc",
        }
    }
}

/// A placement's key: its kind, map and in-game ID.
pub type PlacementKey = (Kind, u16, u32);

/// A portal's key: its map, cell and the map it leads to.
pub type PortalKey = (u16, u16, u16, u16);

/// The first sighting of a placement (`in`), and what later ones added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sighting {
    /// The monster or NPC.
    pub vnum: u32,
    /// Its cell when first seen.
    pub x: u16,
    /// Its cell when first seen.
    pub y: u16,
    /// The direction it faced when first seen.
    pub dir: u8,
    /// An NPC's dialog (0: none).
    pub dialog: u32,
    /// The line of the first sighting.
    pub line: usize,
    /// Whether a later sighting showed it on another cell.
    pub moved: bool,
    /// A vnum a later sighting gave the same ID (the first is kept).
    pub other_vnum: Option<u32>,
}

/// A portal as `gp` shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gp {
    /// The client's portal type.
    pub kind: i8,
    /// Shown as disabled.
    pub disabled: bool,
    /// The line of its first sighting.
    pub line: usize,
}

/// The player crossing from one map to another: where it last stood and where it arrived.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crossing {
    /// The map it left.
    pub from: u16,
    /// Its last cell there.
    pub near: (u16, u16),
    /// The map it entered.
    pub to: u16,
    /// The cell it arrived on (`at`).
    pub arrival: (u16, u16),
    /// Whether the client asked to take a portal (`preq`) on the map it left, since it arrived there.
    pub requested: bool,
}

/// A shop sign (`shop 2 <npc> 1 <menu> <sign> <name>`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sign {
    /// The map it was seen on.
    pub map: u16,
    /// The menu the client opens.
    pub menu: u8,
    /// The sign's look.
    pub sign: u8,
    /// The names as captured (French, maybe with lost characters), each once, in order of sighting.
    pub names: Vec<String>,
    /// The line.
    pub line: usize,
}

/// A shop's tab as `n_inv 2 <npc> 0 <field> <rows>` lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    /// The map it was seen on.
    pub map: Option<u16>,
    /// The NPC.
    pub npc: u32,
    /// The tab the client asked for (`shopping <tab> 0 2 <npc>` before it), when the capture holds that packet.
    pub asked: Option<u8>,
    /// The fourth field: a skill shop's class tab, an item shop's price percent.
    pub field: u32,
    /// The rows.
    pub rows: Vec<String>,
    /// The line.
    pub line: usize,
}

/// A production list (`m_list 2 <items> -100`) and the NPC whose `n_run 14` asked for it, when known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct List {
    /// The map it was seen on.
    pub map: Option<u16>,
    /// The producer NPC.
    pub npc: Option<u32>,
    /// The items it makes, in the list's order.
    pub items: Vec<u32>,
    /// The line.
    pub line: usize,
}

/// A recipe as `pdtse 1 <item>` and the next `m_list 3 <amount> (<material> <count>)… -1` show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    /// The list open when it was asked for (an index into [`Capture::lists`]).
    pub list: Option<usize>,
    /// The item made.
    pub item: u32,
    /// How many.
    pub amount: u32,
    /// The materials and their counts.
    pub materials: Vec<(u32, u32)>,
    /// The line of the `m_list 3`.
    pub line: usize,
}

/// What the capture holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Capture {
    /// Its non-empty lines.
    pub lines: usize,
    /// Map entries (`c_map 0 <map> 1`).
    pub entries: usize,
    /// The portals per map, first sighting.
    pub portals: BTreeMap<PortalKey, Gp>,
    /// The player's crossings.
    pub crossings: Vec<Crossing>,
    /// The music `at` gave each map: per map, each track and how often.
    pub music: BTreeMap<u16, BTreeMap<u32, usize>>,
    /// The placements, first sighting.
    pub sightings: BTreeMap<PlacementKey, Sighting>,
    /// The placements seen walking (`mv`).
    pub walked: BTreeSet<PlacementKey>,
    /// The effects `eff 2` showed on each NPC: per (map, ID) the effect and how often.
    pub effects: BTreeMap<(u16, u32), BTreeMap<u32, u32>>,
    /// The shop signs, first sighting per map and NPC.
    pub signs: BTreeMap<(u16, u32), Sign>,
    /// Every shop tab listing, in order.
    pub tabs: Vec<Tab>,
    /// Every production list, in order.
    pub lists: Vec<List>,
    /// Every recipe shown, in order.
    pub made: Vec<Made>,
    /// The raid packets (`raidmbf`, `rboss`, `dg`) received on each map.
    pub signals: BTreeMap<u16, BTreeSet<&'static str>>,
    /// `c_map` entries naming another map than the `at` before them: (line, `at`'s map, `c_map`'s map).
    pub conflicts: Vec<(usize, u16, u16)>,
    /// Placements seen while no map was known.
    pub orphans: usize,
    /// `in` rows of a player's pet or partner (an owner other than −1): not placements.
    pub companions: usize,
    /// `m_list 3` without a `pdtse` before it.
    pub unasked: usize,
    /// Lines of a known header whose fields do not parse, per header.
    pub malformed: BTreeMap<&'static str, usize>,
}

/// The raid packets that mark a raid or dungeon map.
const SIGNALS: [&str; 3] = ["raidmbf", "rboss", "dg"];

/// The context the pass carries from line to line.
#[derive(Default)]
struct State {
    /// The current map.
    map: Option<u16>,
    /// The player's last cell on it, when it walked there (a cell only `at` gave is not one it chose).
    cell: Option<(u16, u16)>,
    /// The last `at` not yet followed by its `c_map`: its map and cell.
    at: Option<(u16, (u16, u16))>,
    /// A crossing waiting for its `c_map`.
    crossing: Option<Crossing>,
    /// Whether the client asked to take a portal (`preq`) since the last `at`.
    requested: bool,
    /// Per NPC, the tab the client last asked for.
    asked: BTreeMap<u32, u8>,
    /// The NPC of the last `n_run 14` not yet answered by an `m_list 2`.
    producer: Option<u32>,
    /// The production list open.
    list: Option<usize>,
    /// The item of the last `pdtse 1` not yet answered.
    item: Option<u32>,
}

impl State {
    /// A note line (`//`): the excerpts of the capture are joined there, so nothing carries over it.
    fn forget(&mut self) {
        *self = Self::default();
    }
}

fn num<T: FromStr>(fields: &[&str], index: usize) -> Option<T> {
    fields.get(index)?.parse().ok()
}

/// Reads a capture (UTF-8; a byte-order mark is skipped). Never fails: a line it cannot use is counted.
#[must_use]
pub fn read(text: &str) -> Capture {
    let mut capture = Capture::default();
    let mut state = State::default();
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut fields: Vec<&str> = Vec::with_capacity(32);
    for (index, raw) in text.split('\n').enumerate() {
        let line = index + 1;
        let raw = raw.trim_end_matches(['\r', ' ']);
        if raw.is_empty() {
            continue;
        }
        capture.lines += 1;
        if raw.starts_with("//") {
            state.forget();
            continue;
        }
        fields.clear();
        fields.extend(raw.split_ascii_whitespace());
        let Some(&header) = fields.first() else {
            continue;
        };
        let ok = match header {
            "at" => at(&fields, &mut capture, &mut state),
            "c_map" => c_map(&fields, line, &mut state, &mut capture),
            "walk" => walk(&fields, &mut state),
            "in" => placement(&fields, line, &state, &mut capture),
            "mv" => walked(&fields, &state, &mut capture),
            "eff" => effect(&fields, &state, &mut capture),
            "gp" => portal(&fields, line, &state, &mut capture),
            "shop" => sign(raw, &fields, line, &state, &mut capture),
            "shopping" => asked(&fields, &mut state),
            "n_inv" => tab(&fields, line, &mut state, &mut capture),
            "n_run" => run(&fields, &mut state),
            "m_list" => list(&fields, line, &mut state, &mut capture),
            "pdtse" => pdtse(&fields, &mut state),
            "preq" => {
                state.requested = state.map.is_some();
                true
            }
            _ => {
                if let (Some(signal), Some(map)) = (SIGNALS.iter().find(|signal| **signal == header), state.map) {
                    capture.signals.entry(map).or_default().insert(signal);
                }
                true
            }
        };
        if !ok && let Some(known) = HEADERS.iter().find(|known| **known == header) {
            *capture.malformed.entry(known).or_default() += 1;
        }
    }
    capture
}

/// The headers read, for the malformed count.
const HEADERS: [&str; 13] = [
    "at", "c_map", "walk", "in", "mv", "eff", "gp", "shop", "shopping", "n_inv", "n_run", "m_list", "pdtse",
];

/// `at <character> <map> <x> <y> <dir> <_> <music> …`: the player is on a map, at a cell; the map's music.
fn at(fields: &[&str], capture: &mut Capture, state: &mut State) -> bool {
    let (Some(map), Some(x), Some(y)) = (num::<u16>(fields, 2), num::<u16>(fields, 3), num::<u16>(fields, 4)) else {
        return false;
    };
    if let Some(music) = num::<u32>(fields, 7) {
        *capture.music.entry(map).or_default().entry(music).or_default() += 1;
    }
    let requested = std::mem::take(&mut state.requested);
    state.crossing = match (state.map, state.cell.take()) {
        (Some(from), Some(near)) if from != map => Some(Crossing {
            from,
            near,
            to: map,
            arrival: (x, y),
            requested,
        }),
        _ => None,
    };
    state.map = Some(map);
    state.at = Some((map, (x, y)));
    true
}

/// `c_map 0 <map> 1`: the client enters a map (`0` at the end: leaves it). The map it names wins over the `at` before
/// it; a disagreement is counted and no crossing is inferred, nor when the map left is not the one the player was on.
fn c_map(fields: &[&str], line: usize, state: &mut State, capture: &mut Capture) -> bool {
    let (Some(map), Some(entering)) = (num::<u16>(fields, 2), num::<u8>(fields, 3)) else {
        return false;
    };
    if entering != 1 {
        // Leaving a map the player is not on: packets are missing before it, so no crossing is inferred.
        if state.map != Some(map) {
            state.cell = None;
            state.requested = false;
        }
        return true;
    }
    capture.entries += 1;
    let crossing = state.crossing.take();
    match state.at.take() {
        Some((at, _)) if at != map => {
            capture.conflicts.push((line, at, map));
            state.cell = None;
        }
        _ => {
            if let Some(crossing) = crossing.filter(|crossing| crossing.to == map) {
                capture.crossings.push(crossing);
            }
        }
    }
    state.map = Some(map);
    state.requested = false;
    state.list = None;
    state.producer = None;
    state.item = None;
    true
}

/// `walk <x> <y> …` (the client): the player's cell.
fn walk(fields: &[&str], state: &mut State) -> bool {
    let (Some(x), Some(y)) = (num::<u16>(fields, 1), num::<u16>(fields, 2)) else {
        return false;
    };
    if state.map.is_some() {
        state.cell = Some((x, y));
    }
    true
}

/// `in <2|3> <vnum> <id> <x> <y> <dir> <hp> <mp> <dialog> <_> <_> <owner> …`.
fn placement(fields: &[&str], line: usize, state: &State, capture: &mut Capture) -> bool {
    let kind = match fields.get(1).copied() {
        Some("3") => Kind::Monster,
        Some("2") => Kind::Npc,
        _ => return true,
    };
    let (Some(vnum), Some(id), Some(x), Some(y), Some(dir), Some(dialog), Some(owner)) = (
        num::<u32>(fields, 2),
        num::<u32>(fields, 3),
        num::<u16>(fields, 4),
        num::<u16>(fields, 5),
        num::<u8>(fields, 6),
        num::<u32>(fields, 9),
        num::<i64>(fields, 12),
    ) else {
        return false;
    };
    if owner != -1 {
        capture.companions += 1;
        return true;
    }
    let Some(map) = state.map else {
        capture.orphans += 1;
        return true;
    };
    capture
        .sightings
        .entry((kind, map, id))
        .and_modify(|first| {
            if (first.x, first.y) != (x, y) {
                first.moved = true;
            }
            if first.vnum != vnum && first.other_vnum.is_none() {
                first.other_vnum = Some(vnum);
            }
        })
        .or_insert(Sighting {
            vnum,
            x,
            y,
            dir,
            dialog: if kind == Kind::Npc { dialog } else { 0 },
            line,
            moved: false,
            other_vnum: None,
        });
    true
}

/// `mv <2|3> <id> <x> <y> <speed>`: a placement walks.
fn walked(fields: &[&str], state: &State, capture: &mut Capture) -> bool {
    let kind = match fields.get(1).copied() {
        Some("3") => Kind::Monster,
        Some("2") => Kind::Npc,
        _ => return true,
    };
    let Some(id) = num::<u32>(fields, 2) else {
        return false;
    };
    if let Some(map) = state.map {
        capture.walked.insert((kind, map, id));
    }
    true
}

/// `eff 2 <id> <effect>`: an effect shown on an NPC.
fn effect(fields: &[&str], state: &State, capture: &mut Capture) -> bool {
    if fields.get(1).copied() != Some("2") {
        return true;
    }
    let (Some(id), Some(effect)) = (num::<u32>(fields, 2), num::<u32>(fields, 3)) else {
        return false;
    };
    if let Some(map) = state.map {
        *capture.effects.entry((map, id)).or_default().entry(effect).or_default() += 1;
    }
    true
}

/// `gp <x> <y> <to map> <type> <portal> <disabled>`.
fn portal(fields: &[&str], line: usize, state: &State, capture: &mut Capture) -> bool {
    let (Some(x), Some(y), Some(to), Some(kind), Some(disabled)) = (
        num::<u16>(fields, 1),
        num::<u16>(fields, 2),
        num::<u16>(fields, 3),
        num::<i8>(fields, 4),
        num::<u8>(fields, 6),
    ) else {
        return false;
    };
    if let Some(map) = state.map {
        capture.portals.entry((map, x, y, to)).or_insert(Gp {
            kind,
            disabled: disabled != 0,
            line,
        });
    }
    true
}

/// `shop 2 <npc> 1 <menu> <sign> <name…>` (`shop 2 <npc> 0` takes a sign down).
fn sign(raw: &str, fields: &[&str], line: usize, state: &State, capture: &mut Capture) -> bool {
    if fields.get(1).copied() != Some("2") || fields.get(3).copied() != Some("1") {
        return true;
    }
    let (Some(npc), Some(menu), Some(sign)) = (num::<u32>(fields, 2), num::<u8>(fields, 4), num::<u8>(fields, 5))
    else {
        return false;
    };
    let Some(map) = state.map else {
        return true;
    };
    let name = raw.splitn(7, ' ').nth(6).unwrap_or_default().trim().to_owned();
    let known = capture.signs.entry((map, npc)).or_insert(Sign {
        map,
        menu,
        sign,
        names: Vec::new(),
        line,
    });
    if !name.is_empty() && !known.names.contains(&name) {
        known.names.push(name);
    }
    true
}

/// `shopping <tab> 0 2 <npc>` (the client): the tab asked for.
fn asked(fields: &[&str], state: &mut State) -> bool {
    if fields.len() != 5 || fields[3] != "2" {
        return true;
    }
    let (Some(tab), Some(npc)) = (num::<u8>(fields, 1), num::<u32>(fields, 4)) else {
        return false;
    };
    state.asked.insert(npc, tab);
    true
}

/// `n_inv 2 <npc> 0 <field> <rows…>`: a shop tab, paired with the client's last `shopping` for that NPC.
fn tab(fields: &[&str], line: usize, state: &mut State, capture: &mut Capture) -> bool {
    if fields.get(1).copied() != Some("2") {
        return true;
    }
    let (Some(npc), Some(field)) = (num::<u32>(fields, 2), num::<u32>(fields, 4)) else {
        return false;
    };
    capture.tabs.push(Tab {
        map: state.map,
        npc,
        asked: state.asked.remove(&npc),
        field,
        rows: fields
            .get(5..)
            .unwrap_or_default()
            .iter()
            .map(|row| (*row).to_owned())
            .collect(),
        line,
    });
    true
}

/// `n_run <kind> <arg> 2 <npc>` (the client): `14` asks an NPC for its production list; any other run ends that.
fn run(fields: &[&str], state: &mut State) -> bool {
    if fields.len() != 5 || fields[3] != "2" {
        return true;
    }
    let (Some(kind), Some(npc)) = (num::<u32>(fields, 1), num::<u32>(fields, 4)) else {
        return false;
    };
    state.producer = (kind == 14).then_some(npc);
    true
}

/// `m_list 2 <items…> -100` (a production list) and `m_list 3 <amount> (<material> <count>)… -1` (a recipe); any
/// other `m_list` ends the wait for a production list.
fn list(fields: &[&str], line: usize, state: &mut State, capture: &mut Capture) -> bool {
    let sub = fields.get(1).copied();
    if sub != Some("2") && sub != Some("3") {
        // Another list (`m_list 4`, `5`): the window the NPC's run opened is not a production list.
        state.producer = None;
        return true;
    }
    let values: Option<Vec<i64>> = fields
        .get(2..)
        .unwrap_or_default()
        .iter()
        .map(|field| field.parse().ok())
        .collect();
    let Some(mut values) = values else {
        return false;
    };
    match sub {
        Some("2") => {
            if values.pop() != Some(-100) {
                return false;
            }
            let Ok(items) = values.into_iter().map(u32::try_from).collect::<Result<Vec<_>, _>>() else {
                return false;
            };
            capture.lists.push(List {
                map: state.map,
                npc: state.producer.take(),
                items,
                line,
            });
            state.list = Some(capture.lists.len() - 1);
            state.item = None;
            true
        }
        Some("3") => {
            if values.pop() != Some(-1) || values.len() % 2 != 1 {
                return false;
            }
            let Ok(values) = values.into_iter().map(u32::try_from).collect::<Result<Vec<_>, _>>() else {
                return false;
            };
            let Some(item) = state.item.take() else {
                capture.unasked += 1;
                return true;
            };
            capture.made.push(Made {
                list: state.list,
                item,
                amount: values[0],
                materials: values[1..].chunks(2).map(|pair| (pair[0], pair[1])).collect(),
                line,
            });
            true
        }
        _ => true,
    }
}

/// `pdtse 1 <item>` (the client): asks for a recipe of the open list.
fn pdtse(fields: &[&str], state: &mut State) -> bool {
    if fields.get(1).copied() != Some("1") {
        return true;
    }
    let Some(item) = num::<u32>(fields, 2) else {
        return false;
    };
    state.item = Some(item);
    true
}

//! Packet shapes: the names a script reads a received packet's words by (`pkt.x`, `pkt.character`), per header.
//!
//! A shape names every word of its packet after the header, in order, as the packet's type in `packets` names its
//! fields; an entity (`<kind> <id>`) is two words, `kind` and `id`. Before a line is read by its shape it is decoded
//! with that type ([`PacketShape::check`]), so a line that is not the packet fails, and a word count that differs
//! from the shape fails too: a shape cannot drift from its packet unnoticed. The shapes also give the packets' types
//! in `api.d.luau` and the API document.
//!
//! A header without a shape is still read: its words are there (`pkt.words`), unnamed.

use proto::{DecodeError, decode_line};

/// What a word holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    /// A whole number.
    Integer,
    /// `0` or `1`, read as `false` or `true`.
    Bool,
    /// A word, as written.
    Word,
    /// The rest of the line, spaces included (the last field only).
    Rest,
}

impl FieldKind {
    /// The field's Luau type.
    #[must_use]
    pub const fn luau(self) -> &'static str {
        match self {
            Self::Integer => "number",
            Self::Bool => "boolean",
            Self::Word | Self::Rest => "string",
        }
    }
}

/// One named word of a packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    /// Its name, as the packet's type in `packets` names it.
    pub name: &'static str,
    /// What it holds.
    pub kind: FieldKind,
}

const fn int(name: &'static str) -> Field {
    Field {
        name,
        kind: FieldKind::Integer,
    }
}

const fn flag(name: &'static str) -> Field {
    Field {
        name,
        kind: FieldKind::Bool,
    }
}

const fn word(name: &'static str) -> Field {
    Field {
        name,
        kind: FieldKind::Word,
    }
}

const fn rest(name: &'static str) -> Field {
    Field {
        name,
        kind: FieldKind::Rest,
    }
}

/// The shape of a packet the server sends.
#[derive(Clone, Copy, Debug)]
pub struct PacketShape {
    /// Its header.
    pub header: &'static str,
    /// The first word after the header that picks this layout, when the header has several (`in 1` is a player).
    pub layout: Option<&'static str>,
    /// Its Luau type's name in `api.d.luau`.
    pub type_name: &'static str,
    /// One line on what it says.
    pub summary: &'static str,
    /// Its words after the header, in order.
    pub fields: &'static [Field],
    /// Decodes the line as the packet's type in `packets`.
    pub check: fn(&str) -> Result<(), DecodeError>,
}

/// A value read from a packet's word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldValue<'a> {
    /// A number.
    Integer(i64),
    /// A flag.
    Bool(bool),
    /// A word or the rest of the line.
    Text(&'a str),
}

/// Why a line does not fit its shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeError {
    /// The packet's type in `packets` does not decode it.
    Decode(DecodeError),
    /// It has more or fewer words than the shape names.
    WordCount,
    /// A word that should be a number or a flag is not.
    Word(&'static str),
}

impl ShapeError {
    /// What does not fit, for a message.
    #[must_use]
    pub const fn describe(self) -> &'static str {
        match self {
            Self::Decode(_) => "its packet type does not decode it",
            Self::WordCount => "its word count is not the shape's",
            Self::Word(name) => name,
        }
    }
}

/// Every shape, by header.
pub const SHAPES: &[PacketShape] = &[
    PacketShape {
        header: "at",
        layout: None,
        type_name: "AtPacket",
        summary: "The player stands on this map, on this cell (map join).",
        fields: &[
            int("character"),
            int("map"),
            int("x"),
            int("y"),
            int("direction"),
            int("gm_flag"),
            int("music"),
            int("unknown_7"),
        ],
        check: |line| decode_line::<packets::world::map::MapArrival>(line).map(drop),
    },
    PacketShape {
        header: "c_map",
        layout: None,
        type_name: "CMapPacket",
        summary: "The name of the map the player enters (`entering`) or leaves.",
        fields: &[int("unknown_0"), int("name_id"), flag("entering")],
        check: |line| decode_line::<packets::world::map::ClientMap>(line).map(drop),
    },
    PacketShape {
        header: "c_info",
        layout: None,
        type_name: "CInfoPacket",
        summary: "The player's own character, first of the map join.",
        fields: &[
            word("name"),
            word("unknown_1"),
            int("group"),
            word("family"),
            word("family_name"),
            int("character"),
            int("authority"),
            int("gender"),
            int("hair_style"),
            int("hair_color"),
            int("class"),
            int("reputation_icon"),
            int("compliment"),
            int("morph"),
            flag("invisible"),
            int("family_level"),
            int("specialist_upgrade"),
            int("morph_upgrade"),
            int("arena_winner"),
        ],
        check: |line| decode_line::<packets::world::character::CharacterInfo<'_>>(line).map(drop),
    },
    PacketShape {
        header: "eq",
        layout: None,
        type_name: "EqPacket",
        summary: "How a character looks; `gm_mode` 2 for a game master, 6 for an invisible one.",
        fields: &[
            int("character"),
            int("gm_mode"),
            int("gender"),
            int("hair_style"),
            int("hair_color"),
            int("class"),
            word("worn"),
            word("main_weapon"),
            word("armor"),
        ],
        check: |line| decode_line::<packets::world::appearance::Appearance>(line).map(drop),
    },
    PacketShape {
        header: "in",
        layout: Some("1"),
        type_name: "InPlayerPacket",
        summary: "A player is on the map (`in 1`): its name, character, cell and look.",
        fields: &[
            int("kind"),
            word("name"),
            word("unknown_2"),
            int("character"),
            int("x"),
            int("y"),
            int("direction"),
            int("gm_flag"),
            int("gender"),
            int("hair_style"),
            int("hair_color"),
            int("class"),
            word("worn"),
            int("hp_percent"),
            int("mp_percent"),
            flag("sitting"),
            int("group"),
            int("fairy_flag"),
            int("fairy_element"),
            flag("fairy_boosted"),
            int("fairy_morph"),
            flag("no_entry_effect"),
            int("morph"),
            word("main_weapon"),
            word("armor"),
            word("family"),
            word("family_name"),
            int("reputation_icon"),
            flag("invisible"),
            int("morph_upgrade"),
            int("faction"),
            int("morph_upgrade_2"),
            int("level"),
            int("family_level"),
            word("unknown_33"),
            int("arena_winner"),
            int("compliment"),
            int("size"),
            int("hero_level"),
            int("title"),
        ],
        check: |line| decode_line::<packets::world::map::PlayerIn<'_>>(line).map(drop),
    },
    PacketShape {
        header: "in",
        layout: Some("3"),
        type_name: "InMonsterPacket",
        summary: "A monster is on the map (`in 3`): its definition, client ID, cell and HP and MP in percent.",
        fields: &[
            int("kind"),
            int("vnum"),
            int("id"),
            int("x"),
            int("y"),
            int("direction"),
            int("hp_percent"),
            int("mp_percent"),
            int("unknown_8"),
            int("unknown_9"),
            int("unknown_10"),
            int("unknown_11"),
            flag("no_entry_effect"),
            int("unknown_13"),
            int("morph"),
            word("unknown_15"),
            int("unknown_16"),
            int("unknown_17"),
            int("unknown_18"),
            int("unknown_19"),
            int("unknown_20"),
            int("unknown_21"),
            int("unknown_22"),
            int("unknown_23"),
            int("unknown_24"),
            flag("invisible"),
        ],
        check: |line| decode_line::<packets::monsters::MonsterIn<'_>>(line).map(drop),
    },
    PacketShape {
        header: "in",
        layout: Some("2"),
        type_name: "InNpcPacket",
        summary: "An NPC is on the map (`in 2`): its definition, client ID, cell, HP and MP in percent and dialog; a mate \
                  too, a transformed partner in its card's form (its look, the card's name, then its skills in `tail`).",
        fields: &[
            int("kind"),
            int("vnum"),
            int("id"),
            int("x"),
            int("y"),
            int("direction"),
            int("hp_percent"),
            int("mp_percent"),
            int("dialog"),
            int("faction"),
            int("owner_kind"),
            int("owner"),
            flag("no_entry_effect"),
            flag("sitting"),
            int("morph"),
            word("name"),
            int("unknown_16"),
            int("unknown_17"),
            int("unknown_18"),
            rest("tail"),
        ],
        check: |line| {
            decode_line::<packets::monsters::NpcIn<'_>>(line)
                .map(drop)
                .or_else(|_| decode_line::<packets::companions::PartnerCardIn<'_>>(line).map(drop))
        },
    },
    PacketShape {
        header: "out",
        layout: None,
        type_name: "OutPacket",
        summary: "An entity left the map or is no longer seen.",
        fields: &[int("kind"), int("id")],
        check: |line| decode_line::<packets::world::map::EntityOut>(line).map(drop),
    },
    PacketShape {
        header: "mapout",
        layout: None,
        type_name: "MapoutPacket",
        summary: "The player left its map.",
        fields: &[],
        check: |line| decode_line::<packets::world::map::MapLeft>(line).map(drop),
    },
    PacketShape {
        header: "mapclear",
        layout: None,
        type_name: "MapclearPacket",
        summary: "The client clears what it drew of its map's entities; the map's portals follow (a reload that \
                  removed or moved one of them).",
        fields: &[],
        check: |line| decode_line::<packets::world::map::MapClear>(line).map(drop),
    },
    PacketShape {
        header: "tp",
        layout: None,
        type_name: "TpPacket",
        summary: "An entity stands on a cell at once.",
        fields: &[int("kind"), int("id"), int("x"), int("y"), int("unknown_4")],
        check: |line| decode_line::<packets::movement::Teleported>(line).map(drop),
    },
    PacketShape {
        header: "mv",
        layout: None,
        type_name: "MvPacket",
        summary: "An entity walks to a cell.",
        fields: &[int("kind"), int("id"), int("x"), int("y"), int("speed")],
        check: |line| decode_line::<packets::movement::Moved>(line).map(drop),
    },
    PacketShape {
        header: "eff",
        layout: None,
        type_name: "EffPacket",
        summary: "An entity plays an effect (5000 over a monster: it noticed the player).",
        fields: &[int("kind"), int("id"), int("effect")],
        check: |line| decode_line::<packets::monsters::EntityEffect>(line).map(drop),
    },
    PacketShape {
        header: "cond",
        layout: None,
        type_name: "CondPacket",
        summary: "What an entity may do, and its speed.",
        fields: &[
            int("kind"),
            int("id"),
            flag("cannot_attack"),
            flag("cannot_move"),
            int("speed"),
        ],
        check: |line| decode_line::<packets::movement::Condition>(line).map(drop),
    },
    PacketShape {
        header: "rest",
        layout: None,
        type_name: "RestPacket",
        summary: "An entity sits down (`sitting`) or stands up.",
        fields: &[int("kind"), int("id"), flag("sitting")],
        check: |line| decode_line::<packets::movement::RestState>(line).map(drop),
    },
    PacketShape {
        header: "dir",
        layout: None,
        type_name: "DirPacket",
        summary: "An entity faces a direction (0 to 7).",
        fields: &[int("kind"), int("id"), int("direction")],
        check: |line| decode_line::<packets::movement::Turned>(line).map(drop),
    },
    PacketShape {
        header: "gp",
        layout: None,
        type_name: "GpPacket",
        summary: "A portal of the map the player joins: its cell, the map it leads to, its type, number, and \
                  whether it is drawn disabled.",
        fields: &[
            int("x"),
            int("y"),
            int("destination"),
            int("portal_type"),
            int("portal"),
            flag("disabled"),
        ],
        check: |line| decode_line::<packets::world::map::PortalOnMap>(line).map(drop),
    },
    PacketShape {
        header: "cl",
        layout: None,
        type_name: "ClPacket",
        summary: "How a player is drawn: invisible (a player of the linked map), and invisible as a game master.",
        fields: &[int("character"), flag("invisible"), flag("gm_invisible")],
        check: |line| decode_line::<packets::world::map::Invisibility>(line).map(drop),
    },
    PacketShape {
        header: "mz",
        layout: None,
        type_name: "MzPacket",
        summary: "A channel move: the address and port of the channel to reconnect to, and the character's slot.",
        fields: &[word("address"), int("port"), int("slot")],
        check: |line| decode_line::<packets::channel::ChannelMove<'_>>(line).map(drop),
    },
    PacketShape {
        header: "it",
        layout: None,
        type_name: "ItPacket",
        summary: "How the client shows the channel move that follows (`3`: to Port Alveus).",
        fields: &[int("mode")],
        check: |line| decode_line::<packets::channel::ChannelTravel>(line).map(drop),
    },
    PacketShape {
        header: "say",
        layout: None,
        type_name: "SayPacket",
        summary: "A chat line: who speaks, its colour (12 a command's answer, 11 its error), the text.",
        fields: &[int("kind"), int("id"), int("color"), rest("message")],
        check: |line| decode_line::<packets::chat::Speech<'_>>(line).map(drop),
    },
    PacketShape {
        header: "spk",
        layout: None,
        type_name: "SpkPacket",
        summary: "A whisper, group or family line: its sender, its type (5 whisper, 15 a game master's), the sender's \
                  name, the text.",
        fields: &[int("kind"), int("id"), int("speak_type"), word("name"), rest("message")],
        check: |line| decode_line::<packets::chat::Speak<'_>>(line).map(drop),
    },
    PacketShape {
        header: "sayitemt",
        layout: None,
        type_name: "SayitemtPacket",
        summary: "An item speaker's line: its sender, colour 17, the item, the sender's name, the text (`|` for spaces, \
                  `%s` for the item's name), the item's information packet.",
        fields: &[
            int("kind"),
            int("id"),
            int("color"),
            int("unknown_4"),
            int("vnum"),
            word("name"),
            word("message"),
            rest("info"),
        ],
        check: |line| decode_line::<packets::chat::SayItem<'_>>(line).map(drop),
    },
    PacketShape {
        header: "msg",
        layout: None,
        type_name: "MsgPacket",
        summary: "A message on the screen: where (0 middle, 2 middle yellow, 5 bottom red), the text.",
        fields: &[int("kind"), rest("message")],
        check: |line| decode_line::<packets::chat::ScreenMessage<'_>>(line).map(drop),
    },
    PacketShape {
        header: "talk",
        layout: None,
        type_name: "TalkPacket",
        summary: "A friend's line of friend chat: the friend, the text.",
        fields: &[int("character"), rest("message")],
        check: |line| decode_line::<packets::friends::FriendTalk<'_>>(line).map(drop),
    },
    PacketShape {
        header: "finfo",
        layout: None,
        type_name: "FinfoPacket",
        summary: "A friend came online or went offline: `<id>.<1|0>.<name>`.",
        fields: &[word("status")],
        check: |line| decode_line::<packets::friends::FriendStatus<'_>>(line).map(drop),
    },
    PacketShape {
        header: "stat",
        layout: None,
        type_name: "StatPacket",
        summary: "HP and MP, their maxima, and the character's options as bits (`gop`).",
        fields: &[
            int("hp"),
            int("hp_max"),
            int("mp"),
            int("mp_max"),
            flag("transformed"),
            int("options"),
        ],
        check: |line| decode_line::<packets::world::Vitals>(line).map(drop),
    },
];

/// The header of a line: its first word.
#[must_use]
pub fn header_of(line: &str) -> &str {
    line.split(' ').next().unwrap_or("")
}

/// The shape of a line, by its header (and layout word), if one is registered.
#[must_use]
pub fn shape_of(line: &str) -> Option<&'static PacketShape> {
    let mut words = line.split(' ');
    let header = words.next().unwrap_or("");
    let first = words.next();
    SHAPES
        .iter()
        .find(|shape| shape.header == header && shape.layout.is_none_or(|layout| first == Some(layout)))
}

impl PacketShape {
    /// The line's named values, in the shape's order.
    ///
    /// # Errors
    /// [`ShapeError`] when the line is not the packet or does not fit the shape.
    pub fn read<'a>(&self, line: &'a str) -> Result<Vec<(&'static str, FieldValue<'a>)>, ShapeError> {
        (self.check)(line).map_err(ShapeError::Decode)?;
        let body = line.get(self.header.len()..).unwrap_or("");
        let mut body = body.strip_prefix(' ').unwrap_or(body);
        let mut values = Vec::with_capacity(self.fields.len());
        for field in self.fields {
            let text = if field.kind == FieldKind::Rest {
                core::mem::take(&mut body)
            } else {
                let (text, left) = body.split_once(' ').unwrap_or((body, ""));
                if text.is_empty() {
                    return Err(ShapeError::WordCount);
                }
                body = left;
                text
            };
            let value = match field.kind {
                FieldKind::Integer => FieldValue::Integer(text.parse().map_err(|_| ShapeError::Word(field.name))?),
                FieldKind::Bool => match text {
                    "0" => FieldValue::Bool(false),
                    "1" => FieldValue::Bool(true),
                    _ => return Err(ShapeError::Word(field.name)),
                },
                FieldKind::Word | FieldKind::Rest => FieldValue::Text(text),
            };
            values.push((field.name, value));
        }
        if body.is_empty() {
            Ok(values)
        } else {
            Err(ShapeError::WordCount)
        }
    }
}

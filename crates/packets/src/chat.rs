//! Talking: the map chat (`say`), the speak line of whispers and group or family chat (`spk`), the item speaker
//! (`sayitemt`), hero chat (`hero`), messages on the screen (`msg`), and the game master's `$` command line.
//!
//! Sources: reference servers (the two whose chat is official behaviour, D160), say packet and handler, normal chat
//! event, admin shout event, speak packet and speak type enum, item speaker generator, hero packet, message packet and
//! its type enum, chat colour enum, and the channel session's command routing.

use core::hash::{Hash, Hasher};

use proto::{DecodeError, DecodeErrorKind, Field, Fields, Reader, Writer};
use proto_derive::Packet;

use crate::entity::EntityRef;

/// The rest of a line (the `guri`'s value, the item speaker's information), for the systems that name it.
pub use proto::Rest;

/// Text typed by a player: the rest of the line, spaces included.
///
/// On the channel the client writes `^` for a space inside a field, and the reference server turns every `^` of a
/// client line into a space before reading it. So the text keeps the line's bytes as they are (nothing is copied),
/// [`ChatText::chars`] reads every `^` as a space, and writing it puts a space for every `^`: a line relayed from one
/// client to the others reads as the reference server sends it.
///
/// Two texts are equal when they read the same: `a^b` equals `a b`.
#[derive(Clone, Copy, Debug)]
pub struct ChatText<'a>(&'a str);

impl<'a> ChatText<'a> {
    /// The text `raw`, as a client line holds it (`^` included).
    #[must_use]
    pub const fn new(raw: &'a str) -> Self {
        Self(raw)
    }

    /// The text as the line holds it, `^` included.
    #[must_use]
    pub const fn raw(self) -> &'a str {
        self.0
    }

    /// The characters as the player typed them: every `^` is a space.
    pub fn chars(self) -> impl Iterator<Item = char> + 'a {
        self.0.chars().map(|c| if c == '^' { ' ' } else { c })
    }

    /// The number of characters (Unicode scalar values).
    #[must_use]
    pub fn char_count(self) -> usize {
        self.0.chars().count()
    }

    /// Whether the text holds only spaces (and `^`), or nothing.
    #[must_use]
    pub fn is_blank(self) -> bool {
        self.chars().all(char::is_whitespace)
    }
}

impl PartialEq for ChatText<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.chars().eq(other.chars())
    }
}

impl Eq for ChatText<'_> {}

impl Hash for ChatText<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        for c in self.chars() {
            c.hash(state);
        }
    }
}

/// Reads the rest of the line ([`proto::Rest`]); writes it with every `^` as a space.
impl<'a> Field<'a> for ChatText<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        for (index, part) in self.0.split('^').enumerate() {
            if index > 0 {
                w.separator(b' ');
            }
            w.push_str(part);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        Rest::decode(r).map(|rest| Self(rest.0))
    }
}

/// `say`, client to server: the player says something to the map.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "say")]
pub struct Say<'a> {
    /// What the player typed.
    pub message: ChatText<'a>,
}

/// `say`, server to client: a chat line in the speaker's bubble and the chat window.
///
/// A game master's shout reaches every player as this line with the receiver itself as the speaker (reference
/// server: admin shout event); a family line has no speaker at all (`say 1 -1 6 ...`, [`SpeechSpeaker::Nobody`]).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "say")]
pub struct Speech<'a> {
    /// Who speaks (an [`EntityRef`] converts with `.into()`).
    pub speaker: SpeechSpeaker,
    /// The colour of the line in the chat window.
    #[packet(as = u8)]
    pub color: ChatColor,
    /// The line.
    pub message: ChatText<'a>,
}

/// Who speaks a [`Speech`] line: an entity of the map, or nobody (`1 -1`: a line in the chat window with no bubble,
/// as the family chat's; `docs/spec/world/packets.md` question 9, settled).
///
/// Source: reference servers, the say generator without a speaker (`say 1 -1 <colour> <text>`: the family chat line).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpeechSpeaker {
    /// An entity: its bubble shows the line.
    Entity(EntityRef),
    /// Nobody: written `1 -1`.
    Nobody,
}

impl SpeechSpeaker {
    /// The entity, if one speaks.
    #[must_use]
    pub const fn entity(self) -> Option<EntityRef> {
        match self {
            Self::Entity(entity) => Some(entity),
            Self::Nobody => None,
        }
    }
}

impl From<EntityRef> for SpeechSpeaker {
    fn from(entity: EntityRef) -> Self {
        Self::Entity(entity)
    }
}

/// `<kind> <id>`, or `1 -1` for nobody (read: any kind with the ID `-1`).
impl Field<'_> for SpeechSpeaker {
    fn encode(&self, w: &mut Writer<'_>) {
        match self {
            Self::Entity(entity) => entity.encode(w),
            Self::Nobody => w.push_str("1 -1"),
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let mut ahead = r.clone();
        let _ = ahead.next_token();
        if ahead.next_token() == Some("-1") {
            let kind = r.token()?;
            if kind != "1" {
                return Err(DecodeError::new(DecodeErrorKind::InvalidValue));
            }
            r.token()?;
            return Ok(Self::Nobody);
        }
        EntityRef::decode(r).map(Self::Entity)
    }
}

/// The colour of a [`Speech`] line, by the client's code.
///
/// Any code is kept; the named ones are the reference servers' chat colour enum's that the game sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChatColor(u8);

impl ChatColor {
    /// `0`: a player's line on the map.
    pub const WHITE: Self = Self(0);
    /// `1`: a player's line as said (the mute line; Act 4's enemy gibberish).
    pub const PLAYER_SAY: Self = Self(1);
    /// `2`: a mate's line.
    pub const MATE: Self = Self(2);
    /// `3`: light green.
    pub const LIGHT_GREEN: Self = Self(3);
    /// `4`: dark grey.
    pub const DARK_GREY: Self = Self(4);
    /// `5`: an orange whisper.
    pub const ORANGE_WHISPER: Self = Self(5);
    /// `6`: blue: the family chat line (`say 1 -1 6`).
    pub const BLUE: Self = Self(6);
    /// `7`: light yellow: a time-space party's own line.
    pub const LIGHT_YELLOW: Self = Self(7);
    /// `8`: red-white.
    pub const RED_WHITE: Self = Self(8);
    /// `10`: a game master's shout, an information line.
    pub const YELLOW: Self = Self(10);
    /// `11`: an error; a command that failed.
    pub const RED: Self = Self(11);
    /// `12`: a success; a command that succeeded.
    pub const GREEN: Self = Self(12);
    /// `13`: light purple: a speaker's line.
    pub const LIGHT_PURPLE: Self = Self(13);
    /// `17`: black purple: an item speaker's line (`sayitemt`).
    pub const BLACK_PURPLE: Self = Self(17);
    /// `20`: a buff's line.
    pub const BUFF: Self = Self(20);
    /// `30`: map chat from NosVille heard in Cylloan (a linked map, `world.toml` `[[chat_links]]`).
    pub const NOSVILLE_TO_CYLLOAN: Self = Self(30);
    /// `31`: map chat from Cylloan heard in NosVille.
    pub const CYLLOAN_TO_NOSVILLE: Self = Self(31);
    /// `54`: intense green.
    pub const INTENSE_GREEN: Self = Self(54);
    /// `55`: intense blue.
    pub const INTENSE_BLUE: Self = Self(55);
    /// `56`: intense red.
    pub const INTENSE_RED: Self = Self(56);
    /// `57`: intense yellow.
    pub const INTENSE_YELLOW: Self = Self(57);
    /// `59`: intense cyan.
    pub const INTENSE_CYAN: Self = Self(59);

    /// The colour of a client code.
    #[must_use]
    pub const fn new(code: u8) -> Self {
        Self(code)
    }

    /// The client's code.
    #[must_use]
    pub const fn code(self) -> u8 {
        self.0
    }
}

impl From<u8> for ChatColor {
    fn from(code: u8) -> Self {
        Self(code)
    }
}

impl From<ChatColor> for u8 {
    fn from(color: ChatColor) -> Self {
        color.0
    }
}

/// `hero <text>`, client to server: a line of hero chat (a game master or a hero reputation's).
///
/// Source: reference servers, hero packet (the rest of the line).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "hero")]
pub struct HeroChat<'a> {
    /// What the player typed.
    pub message: ChatText<'a>,
}

/// What a [`Speak`] line is: the window tab and colour the client shows it in.
///
/// Source: reference servers, speak type enum.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum SpeakType {
    /// `0`: map chat heard from another part of a time-space.
    Normal = 0,
    /// `1`: family chat.
    Family = 1,
    /// `3`: group chat.
    Group = 3,
    /// `5`: a whisper, and its echo to the sender.
    Player = 5,
    /// `7`: a time-space party's chat.
    TimeSpace = 7,
    /// `15`: a whisper from a game master.
    GameMaster = 15,
}

/// `spk 1 <sender id> <type> <sender name> <text>`, server to client: a whisper, a group or family line, shown in the
/// chat window under its sender's name.
///
/// Source: reference servers, the speak generator.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "spk")]
pub struct Speak<'a> {
    /// The sender (a player).
    pub sender: EntityRef,
    /// What the line is.
    pub speak_type: SpeakType,
    /// The sender's name.
    pub name: &'a str,
    /// The line.
    pub message: ChatText<'a>,
}

/// `sayitemt 1 <sender id> 17 1 <vnum> <sender name> <text> <item info>`, server to client: an item speaker's line, the
/// item shown with it (its name in place of the text's `%s`).
///
/// Source: reference servers, the item speaker generator (`sayitemt 1 <id> 17 1 <vnum> <name> <message> <item info>`;
/// the message's spaces written `|`; the item info is the item's `e_info`, `slinfo`, or `IconInfo <vnum>`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "sayitemt")]
pub struct SayItem<'a> {
    /// The sender (a player).
    pub sender: EntityRef,
    /// The line's colour: [`ChatColor::BLACK_PURPLE`].
    #[packet(as = u8)]
    pub color: ChatColor,
    /// Always `1`; meaning unknown.
    pub unknown_4: u8,
    /// The item shown.
    pub vnum: u32,
    /// The sender's name.
    pub name: &'a str,
    /// The text, one word: its spaces written `|`, `%s` where the item's name goes.
    pub message: &'a str,
    /// The item's information packet, the rest of the line (`e_info ...`, `slinfo ...`, `IconInfo <vnum>`).
    pub info: Rest<'a>,
}

/// `msg`, server to client: a message shown on the screen, outside the chat window.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "msg")]
pub struct ScreenMessage<'a> {
    /// Where and how it is shown.
    pub kind: MessageKind,
    /// The text.
    pub message: ChatText<'a>,
}

/// Where a [`ScreenMessage`] is shown.
///
/// Source: reference server, message type enum.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MessageKind {
    /// `0`: in the middle of the screen.
    Middle = 0,
    /// `1`: in a card at the bottom.
    BottomCard = 1,
    /// `2`: in the middle, in yellow (a game master's shout).
    MiddleYellow = 2,
    /// `3`: small, in the middle.
    SmallMiddle = 3,
    /// `5`: at the bottom, in red.
    BottomRed = 5,
    /// `6`: in the middle and in a card at the bottom.
    MiddleAndBottomCard = 6,
}

/// A command line, client to server: `$<name> <arguments>`, which a game master types in the chat.
///
/// A line whose first word starts with [`COMMAND_PREFIX`] is a command, whatever follows (reference server: channel
/// session, which routes such a line to the command handler instead of a packet handler). Not a [`proto::Packet`]:
/// the first word is the command, not a fixed header. [`CommandLine::is_command`] tells a dispatcher which lines are
/// commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandLine<'a> {
    /// The command's name: the first word without its `$`; never empty.
    pub name: &'a str,
    /// The rest of the line, unparsed (`^` included); read it with [`CommandLine::arguments`].
    pub arguments: Option<Rest<'a>>,
}

/// The first character of a command line.
pub const COMMAND_PREFIX: char = '$';

impl<'a> CommandLine<'a> {
    /// Whether a line whose first word is `header` is a command line.
    #[must_use]
    pub fn is_command(header: &str) -> bool {
        header.len() > COMMAND_PREFIX.len_utf8() && header.starts_with(COMMAND_PREFIX)
    }

    /// A reader of the arguments, field by field (`^` separates them like a space), for the command's own fields.
    #[must_use]
    pub fn arguments(&self) -> Reader<'a> {
        Reader::channel_line(self.arguments.map_or("", |rest| rest.0))
    }
}

/// The whole line from its first word: a first word that is not a command is [`DecodeErrorKind::WrongHeader`].
impl<'a> Fields<'a> for CommandLine<'a> {
    fn encode_fields(&self, w: &mut Writer<'_>) {
        let mut prefix = [0; 4];
        w.push_str(COMMAND_PREFIX.encode_utf8(&mut prefix));
        w.push_str(self.name);
        if let Some(arguments) = &self.arguments {
            w.separator(b' ');
            arguments.encode(w);
        }
    }

    fn decode_fields(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let first = r.token()?;
        if !Self::is_command(first) {
            return Err(DecodeError::new(DecodeErrorKind::WrongHeader));
        }
        let name = first.get(COMMAND_PREFIX.len_utf8()..).unwrap_or("");
        let arguments = Option::<Rest<'a>>::decode(r)?;
        Ok(Self { name, arguments })
    }
}

/// `guri <kind> [<argument> [<user> [<data> [<value>…]]]]`, client to server: one of the client's "guri" actions,
/// told apart by `kind`. An emote is kind [`Guri::EMOTE`]: `guri 10 1 <user> <emote>`, `user` the player itself or one
/// of its mates, `emote` the emote's number.
///
/// Source: reference server, the client's guri packet (type, argument, user, data, then the rest of the line) and
/// its emote handler (type 10); the owner's play test 6 (2026-12-06: `guri 10 1 3 984`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "guri")]
pub struct Guri<'a> {
    /// Which action.
    pub kind: u16,
    /// Its argument (an emote's: `1`).
    pub argument: Option<i32>,
    /// Who does it: a character or a mate, by its client ID.
    pub user: Option<u64>,
    /// Its data (an emote's number).
    pub data: Option<i64>,
    /// The rest of the line, kept as text.
    #[packet(rest)]
    pub value: Option<Rest<'a>>,
}

impl Guri<'_> {
    /// An emote.
    pub const EMOTE: u16 = 10;
}

//! The login server: the two ways to sign in, the server list, and the refusals.
//!
//! Sources: reference server, login packets, login handlers (typed and pipe login) and the channel list builder.

use std::borrow::Cow;

use ids::{ChannelId, ServerId};
use proto::channel::SessionKey;
use proto::{Blank, DecodeError, DecodeErrorKind, Field, Reader, Region, Rest, Writer};
use proto_derive::Packet;

/// `NoS0575`, client to login server: sign in with an account name and password.
///
/// The client sends more fields than these (a random number, its version, a hash of its files, ...); the reference
/// server ignores them and so does this packet, keeping them unparsed in `client_data`.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "NoS0575")]
pub struct PasswordLogin<'a> {
    /// A number the client draws for the login.
    pub session_number: i32,
    /// The account name.
    pub name: &'a str,
    /// The password, hashed by the client (the reference server compares it with the stored hash, ignoring case).
    pub password_hash: &'a str,
    /// The client's installation ID, or `NONE`.
    pub installation_id: &'a str,
    /// The rest of the line, unparsed.
    pub client_data: Option<Rest<'a>>,
}

/// `NoS0577`, client to login server: sign in with the code the launcher handed to the client over its sign-in
/// pipe (the client was started as `<client> gf <region>`).
///
/// Every field after the token may be missing; the reference server then uses defaults.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "NoS0577")]
pub struct LauncherLogin<'a> {
    /// The launcher's code, in hexadecimal: each pair of digits is one byte of an ASCII text.
    pub token_hex: &'a str,
    /// The client's installation ID.
    pub installation_id: Option<&'a str>,
    /// A random number in hexadecimal.
    pub random_hex: Option<&'a str>,
    /// `<region>\v<version>` (a vertical tab between the two), or the version alone from older clients.
    pub client_version: Option<&'a str>,
    /// The region number, from older clients that send the version alone; `0` otherwise.
    pub client_language: Option<&'a str>,
    /// A hash of the client's files.
    pub client_hash: Option<&'a str>,
}

impl LauncherLogin<'_> {
    /// The client's region (`None` when the number is missing or not a region; the reference server then uses
    /// English) and its version text.
    #[must_use]
    pub fn region_and_version(&self) -> (Option<Region>, &str) {
        let version_field = self.client_version.unwrap_or("");
        let (region, version) = match version_field.split_once('\u{b}') {
            Some((region, version)) => (Some(region), version),
            None => (self.client_language, version_field),
        };
        let region = region.and_then(|r| r.parse::<u8>().ok()).and_then(Region::from_number);
        (region, version)
    }
}

/// `NsTeST`, login server to client: the sign-in succeeded; the session key and the channels to connect to.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "NsTeST")]
pub struct ServerList<'a> {
    /// An empty field (the header is followed by two spaces).
    pub blank: Blank,
    /// The client's region: English for a password login, the client's own for a launcher login.
    pub region: Region,
    /// The account name.
    pub account: &'a str,
    /// Always `2`; meaning unknown.
    pub unknown: u8,
    /// A fixed block whose length depends on how the client signed in.
    pub character_counts: CharacterCounts,
    /// The key of the client's channel session.
    pub session_key: SessionKey,
    /// The channels, then the end mark.
    pub channels: ChannelList<'a>,
}

/// The value of [`ServerList::unknown`].
pub const SERVER_LIST_UNKNOWN: u8 = 2;

/// The block of `NsTeST` between [`ServerList::unknown`] and the session key: 60 pairs `-99 0` (meaning unknown,
/// presumably a character count per server), of which a password login drops the last `0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharacterCounts {
    /// After `NoS0575`: 60 × `-99`, 59 × `0`.
    PasswordLogin,
    /// After `NoS0577`: 60 × (`-99 0`).
    LauncherLogin,
}

/// The number of `-99 0` pairs.
const COUNT_PAIRS: usize = 60;

impl Field<'_> for CharacterCounts {
    fn encode(&self, w: &mut Writer<'_>) {
        for pair in 0..COUNT_PAIRS {
            if pair > 0 {
                w.separator(b' ');
            }
            w.push_str("-99");
            if pair + 1 < COUNT_PAIRS || *self == Self::LauncherLogin {
                w.push_str(" 0");
            }
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let invalid = DecodeError::new(DecodeErrorKind::InvalidValue);
        for pair in 0..COUNT_PAIRS {
            if r.token()? != "-99" {
                return Err(invalid);
            }
            if pair + 1 < COUNT_PAIRS && r.token()? != "0" {
                return Err(invalid);
            }
        }
        // The session key is never 0, so a last `0` belongs to the block.
        if r.peek() == Some("0") {
            r.token()?;
            Ok(Self::LauncherLogin)
        } else {
            Ok(Self::PasswordLogin)
        }
    }
}

/// The channels of the server list, each followed by a space, then [`CHANNEL_LIST_END`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelList<'a>(pub Cow<'a, [ChannelEntry<'a>]>);

/// The entry that ends the channel list.
pub const CHANNEL_LIST_END: &str = "-1:-1:-1:10000.10000.1";

impl<'a> Field<'a> for ChannelList<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        for entry in self.0.iter() {
            entry.encode(w);
            w.separator(b' ');
        }
        w.push_str(CHANNEL_LIST_END);
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let mut entries = Vec::new();
        loop {
            match r.peek() {
                Some(CHANNEL_LIST_END) => {
                    r.token()?;
                    return Ok(Self(Cow::Owned(entries)));
                }
                Some(_) => entries.push(ChannelEntry::decode(r)?),
                None => return Err(DecodeError::new(DecodeErrorKind::UnexpectedEnd)),
            }
        }
    }
}

/// One channel of the server list: `<address>:<port>:<load>:<server>.<channel>.<server name>`.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = ':')]
pub struct ChannelEntry<'a> {
    /// The channel's IPv4 address.
    pub address: &'a str,
    /// The channel's port.
    pub port: u16,
    /// How full the channel is, `0..=20`: `sessions * 20 / limit`, rounded down.
    pub load: u8,
    /// Which server and channel this is.
    pub location: ChannelLocation<'a>,
}

/// The `<server>.<channel>.<server name>` part of a [`ChannelEntry`].
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = '.')]
pub struct ChannelLocation<'a> {
    /// The server, counted from 1 in list order.
    #[packet(as = u8)]
    pub server: ServerId,
    /// The channel of that server.
    #[packet(as = u8)]
    pub channel: ChannelId,
    /// The server's name, with `^` for every space.
    pub server_name: Rest<'a>,
}

/// `failc`, login server to client: the sign-in was refused; the client shows the reason and the connection is
/// closed.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "failc")]
pub struct LoginRefused {
    /// Why.
    pub reason: LoginRefusal,
}

/// Why a sign-in was refused: the client shows a message per number.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum LoginRefusal {
    /// `1`: the client is too old.
    OldClient = 1,
    /// `2`: an error on the server.
    UnhandledError = 2,
    /// `3`: the server is in maintenance (also sent when no channel runs).
    Maintenance = 3,
    /// `4`: the account is already connected.
    AlreadyConnected = 4,
    /// `5`: wrong account name or password.
    WrongCredentials = 5,
    /// `6`: the account cannot connect (not confirmed, closed, or the login failed on the server).
    CantConnect = 6,
    /// `7`: the account is banned.
    Banned = 7,
    /// `8`: the client's country is not allowed.
    WrongCountry = 8,
    /// `9`: wrong letter case in the credentials.
    WrongCaps = 9,
}

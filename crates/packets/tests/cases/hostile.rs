//! Whatever a client sends, decoding returns an error or a packet: it never panics.

use packets::channel::{ChannelMove, ChannelTravel};
use packets::character_screen::{CreateCharacter, CreateMartialArtist, DeleteCharacter, GameStart, SelectCharacter};
use packets::chat::{CommandLine, Say, ScreenMessage, Speech};
use packets::handshake::{AccountLine, CrossChannelLogin, PasswordLine, SessionLine};
use packets::login::{LauncherLogin, PasswordLogin, ServerList};
use packets::movement::{Condition, Moved, Rest, RestState, TakePortal, Teleported, Turn, Turned, Walk};
use packets::trade::{ExchangeList, ExchangeRequest, ExchangeWindow};
use packets::world::{
    Appearance, CharacterInfo, CharacterMode, ClientMap, EntityOut, EquippedItems, Levels, MapArrival, PlayerIn,
    PortalOnMap, Statistics, Vitals,
};
use proto::{Fields, Packet, Reader};

use crate::support::Rng;

/// Pieces that look like packet text, to reach deep into the decoders.
const PIECES: &[&str] = &[
    " ",
    "  ",
    "^",
    ".",
    ":",
    "-",
    "-1",
    "0",
    "1",
    "255",
    "256",
    "-129",
    "99999999999999999999",
    "abc",
    "\u{b}",
    "é",
    "-99",
    "-1:-1:-1:10000.10000.1",
    "1.2.x",
    "127.0.0.1:1:2:3.4.n",
    "$",
    "$x",
    "5-2",
    "0|0|0",
    "-1.-1.-1",
    "12.-1",
    "0.11.7.5.0.0",
];

fn hostile_line(rng: &mut Rng, header: &str) -> String {
    let mut line = String::from(header);
    for _ in 0..rng.below(200) {
        line.push_str(PIECES[rng.below(PIECES.len())]);
    }
    line
}

fn decode<'a, P: Packet<'a>>(line: &'a str) {
    let mut r = Reader::channel_line(line);
    let _ = r.token();
    let _ = P::decode_body(&mut r);
}

#[test]
fn random_lines_never_panic_a_decoder() {
    let mut rng = Rng::new(0x5EED_2001);
    for _ in 0..2000 {
        let line = hostile_line(&mut rng, "x ");
        decode::<PasswordLogin<'_>>(&line);
        decode::<LauncherLogin<'_>>(&line);
        decode::<ServerList<'_>>(&line);
        decode::<CreateCharacter<'_>>(&line);
        decode::<CreateMartialArtist<'_>>(&line);
        decode::<DeleteCharacter<'_>>(&line);
        decode::<SelectCharacter>(&line);
        decode::<GameStart>(&line);
        let _ = SessionLine::decode_fields(&mut Reader::channel_line(&line));
        let _ = AccountLine::decode_fields(&mut Reader::channel_line(&line));
        let _ = PasswordLine::decode_fields(&mut Reader::channel_line(&line));
        if let Ok(login) = proto::decode_line::<LauncherLogin<'_>>(&line) {
            let _ = login.region_and_version();
        }
        // What a client sends in the world.
        decode::<Walk>(&line);
        decode::<Rest>(&line);
        decode::<Turn>(&line);
        decode::<TakePortal>(&line);
        decode::<Say<'_>>(&line);
        decode::<CrossChannelLogin<'_>>(&line);
        decode::<ExchangeRequest>(&line);
        decode::<ExchangeList<'_>>(&line);
        decode::<ExchangeWindow<'_>>(&line);
        let _ = CommandLine::decode_fields(&mut Reader::channel_line(&line));
        let _ = CommandLine::decode_fields(&mut Reader::channel_line(&line[2..]));
        // What the headless client reads.
        decode::<CharacterInfo<'_>>(&line);
        decode::<CharacterMode>(&line);
        decode::<Appearance>(&line);
        decode::<EquippedItems<'_>>(&line);
        decode::<Levels>(&line);
        decode::<Vitals>(&line);
        decode::<Statistics>(&line);
        decode::<MapArrival>(&line);
        decode::<ClientMap>(&line);
        decode::<PortalOnMap>(&line);
        decode::<PlayerIn<'_>>(&line);
        decode::<EntityOut>(&line);
        decode::<Moved>(&line);
        decode::<Condition>(&line);
        decode::<Teleported>(&line);
        decode::<RestState>(&line);
        decode::<Turned>(&line);
        decode::<Speech<'_>>(&line);
        decode::<ScreenMessage<'_>>(&line);
        decode::<ChannelMove<'_>>(&line);
        decode::<ChannelTravel>(&line);
    }
}

#[test]
fn a_server_list_cut_anywhere_never_panics() {
    let line = crate::server_lists::LAUNCHER_LOGIN;
    for end in 0..=line.len() {
        if let Some(cut) = line.get(..end) {
            let _ = proto::decode_line::<ServerList<'_>>(cut);
        }
    }
}

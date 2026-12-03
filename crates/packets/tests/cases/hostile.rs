//! Whatever a client sends, decoding returns an error or a packet: it never panics.

use packets::character_screen::{CreateCharacter, CreateMartialArtist, DeleteCharacter, GameStart, SelectCharacter};
use packets::handshake::{AccountLine, PasswordLine, SessionLine};
use packets::login::{LauncherLogin, PasswordLogin, ServerList};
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

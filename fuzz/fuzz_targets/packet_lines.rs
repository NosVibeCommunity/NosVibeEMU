//! Packet decoding on arbitrary text: no panic, and a packet that decodes is written back to a line that decodes to
//! the same packet. The first byte picks the packet; the header is written for it, so the fuzzer explores bodies.
//! Every packet a client sends is here, and the server's packets with a layout of their own.

#![no_main]

use libfuzzer_sys::fuzz_target;
use packets::character_screen::{CharacterListEntry, CreateCharacter, DeleteCharacter, SelectCharacter};
use packets::chat::{CommandLine, Say, Speech};
use packets::handshake::CrossChannelLogin;
use packets::login::{LauncherLogin, PasswordLogin, ServerList};
use packets::movement::{Rest, TakePortal, Turn, Walk};
use packets::ui::Info;
use packets::world::{Appearance, CharacterInfo, EquippedItems, PlayerIn};
use proto::{Fields, Packet, Reader, Writer};

/// Decodes `<header> <body>` as `$ty`; if it decodes, encodes it and checks the new line decodes to the same packet.
macro_rules! stable {
    ($ty:ty, $body:expr) => {{
        let line = format!("{} {}", <$ty as Packet<'_>>::HEADER, $body);
        if let Ok(packet) = proto::decode_line::<$ty>(&line) {
            let mut again = String::new();
            proto::encode_into(&packet, &mut again);
            let back = proto::decode_line::<$ty>(&again).expect("an encoded packet decodes");
            assert_eq!(back, packet, "{line:?} -> {again:?}");
        }
    }};
}

/// The same for a packet of the channel, read as the server reads a client line: `^` separates fields too.
macro_rules! stable_channel {
    ($ty:ty, $body:expr) => {{
        let line = format!("{} {}", <$ty as Packet<'_>>::HEADER, $body);
        if let Some(packet) = channel_line::<$ty>(&line) {
            let mut again = String::new();
            proto::encode_into(&packet, &mut again);
            let back = channel_line::<$ty>(&again).expect("an encoded packet decodes");
            assert_eq!(back, packet, "{line:?} -> {again:?}");
        }
    }};
}

/// Reads a channel line whose header is `P`'s.
fn channel_line<'a, P: Packet<'a>>(line: &'a str) -> Option<P> {
    let mut r = Reader::channel_line(line);
    if r.token().ok()? != P::HEADER {
        return None;
    }
    P::decode_body(&mut r).ok()
}

/// The same for a command line, which has no fixed header: the body follows `$`.
fn command_line(body: &str) {
    let line = format!("${body}");
    if let Ok(command) = CommandLine::decode_fields(&mut Reader::channel_line(&line)) {
        let mut again = String::new();
        command.encode_fields(&mut Writer::new(&mut again));
        let back = CommandLine::decode_fields(&mut Reader::channel_line(&again)).expect("an encoded command decodes");
        assert_eq!(back, command, "{line:?} -> {again:?}");
    }
}

fuzz_target!(|data: &[u8]| {
    let Some((&which, body)) = data.split_first() else {
        return;
    };
    let Ok(body) = core::str::from_utf8(body) else {
        return;
    };
    match which % 20 {
        0 => stable!(PasswordLogin<'_>, body),
        1 => stable!(LauncherLogin<'_>, body),
        2 => stable!(ServerList<'_>, body),
        3 => stable!(CharacterListEntry<'_>, body),
        4 => stable!(CreateCharacter<'_>, body),
        5 => stable!(DeleteCharacter<'_>, body),
        6 => stable!(SelectCharacter, body),
        7 => stable!(Info<'_>, body),
        8 => stable_channel!(Walk, body),
        9 => stable_channel!(Rest, body),
        10 => stable_channel!(Turn, body),
        11 => stable_channel!(TakePortal, body),
        12 => stable_channel!(Say<'_>, body),
        13 => stable_channel!(CrossChannelLogin<'_>, body),
        14 => command_line(body),
        15 => stable_channel!(CharacterInfo<'_>, body),
        16 => stable_channel!(Appearance, body),
        17 => stable_channel!(EquippedItems<'_>, body),
        18 => stable_channel!(PlayerIn<'_>, body),
        _ => stable_channel!(Speech<'_>, body),
    }
});

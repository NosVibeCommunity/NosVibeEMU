//! Packet decoding on arbitrary text: no panic, and a packet that decodes is written back to a line that decodes to
//! the same packet. The first byte picks the packet; the header is written for it, so the fuzzer explores bodies.

#![no_main]

use libfuzzer_sys::fuzz_target;
use packets::character_screen::{CharacterListEntry, CreateCharacter, DeleteCharacter, SelectCharacter};
use packets::login::{LauncherLogin, PasswordLogin, ServerList};
use packets::ui::Info;
use proto::Packet;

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

fuzz_target!(|data: &[u8]| {
    let Some((&which, body)) = data.split_first() else {
        return;
    };
    let Ok(body) = core::str::from_utf8(body) else {
        return;
    };
    match which % 8 {
        0 => stable!(PasswordLogin<'_>, body),
        1 => stable!(LauncherLogin<'_>, body),
        2 => stable!(ServerList<'_>, body),
        3 => stable!(CharacterListEntry<'_>, body),
        4 => stable!(CreateCharacter<'_>, body),
        5 => stable!(DeleteCharacter<'_>, body),
        6 => stable!(SelectCharacter, body),
        _ => stable!(Info<'_>, body),
    }
});

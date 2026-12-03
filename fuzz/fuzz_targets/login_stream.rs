//! The login server's decoder on arbitrary bytes, cut into arbitrary reads: no panic, and every packet it yields is
//! decoded as both sign-in packets.

#![no_main]

use libfuzzer_sys::fuzz_target;
use packets::login::{LauncherLogin, PasswordLogin};
use proto::Codepage;
use proto::login::LoginDecoder;

fuzz_target!(|data: &[u8]| {
    let Some((&read_size, stream)) = data.split_first() else {
        return;
    };
    let mut decoder = LoginDecoder::from_client(1024);
    let mut scratch = String::new();
    for chunk in stream.chunks(usize::from(read_size).max(1)) {
        if decoder.feed(chunk).is_err() {
            return;
        }
        while let Ok(Some(packet)) = decoder.next_packet() {
            let text = Codepage::Windows1252.decode(packet, &mut scratch);
            let _ = proto::decode_line::<PasswordLogin<'_>>(text);
            let _ = proto::decode_line::<LauncherLogin<'_>>(text);
        }
    }
});

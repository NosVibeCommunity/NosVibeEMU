//! The channel server's decoder on arbitrary bytes: the first four bytes pick the session key (zero: the handshake
//! rule) and the read size; no panic, and every packet is read as the server reads a client line.

#![no_main]

use libfuzzer_sys::fuzz_target;
use packets::character_screen::{CreateCharacter, CreateMartialArtist, DeleteCharacter, SelectCharacter};
use packets::chat::{CommandLine, Say};
use packets::handshake::{AccountLine, CrossChannelLogin, SessionLine};
use packets::movement::{Rest, TakePortal, Turn, Walk};
use proto::channel::{ChannelDecoder, SessionKey};
use proto::{Codepage, Field, Fields, Packet, Reader};

fn body<'a, P: Packet<'a>>(r: &Reader<'a>) {
    let _ = P::decode_body(&mut r.clone());
}

fuzz_target!(|data: &[u8]| {
    let Some((head, stream)) = data.split_first_chunk::<4>() else {
        return;
    };
    let read_size = usize::from(head[0]).max(1);
    let mut decoder = ChannelDecoder::from_client(2048);
    if let Some(key) = SessionKey::new(u32::from_le_bytes(*head) & SessionKey::MAX) {
        decoder.set_session_key(key);
    }
    let mut scratch = String::new();
    for chunk in stream.chunks(read_size) {
        if decoder.feed(chunk).is_err() {
            return;
        }
        while let Ok(Some(packet)) = decoder.next_packet() {
            let text = Codepage::Windows1250.decode(packet, &mut scratch);
            let mut r = Reader::channel_line(text);
            if u16::decode(&mut r).is_err() {
                continue;
            }
            let _ = SessionLine::decode_fields(&mut r.clone());
            let _ = AccountLine::decode_fields(&mut r.clone());
            let _ = CommandLine::decode_fields(&mut r.clone());
            let _ = r.token();
            body::<CreateCharacter<'_>>(&r);
            body::<CreateMartialArtist<'_>>(&r);
            body::<DeleteCharacter<'_>>(&r);
            body::<SelectCharacter>(&r);
            body::<CrossChannelLogin<'_>>(&r);
            body::<Walk>(&r);
            body::<Rest>(&r);
            body::<Turn>(&r);
            body::<TakePortal>(&r);
            body::<Say<'_>>(&r);
        }
    }
});

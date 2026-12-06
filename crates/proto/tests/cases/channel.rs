//! The channel cipher, packing and framing, against the reference server's channel encrypter and decrypter, and the
//! client's packing as its reverse engineering notes describe it.

use proto::channel::{self, ChannelDecoder, ClientEncoder, SessionKey, pack};
use proto::{Codepage, DecodeErrorKind, Field, FrameError, Reader};

use crate::support::{Rng, unhex};
use crate::vectors;

fn codepage(number: u16) -> Codepage {
    match number {
        1250 => Codepage::Windows1250,
        1251 => Codepage::Windows1251,
        1252 => Codepage::Windows1252,
        1254 => Codepage::Windows1254,
        other => panic!("no code page {other}"),
    }
}

/// Every packet `decoder` can cut from `bytes`, as text.
fn decode_all(decoder: &mut ChannelDecoder, bytes: &[u8], codepage: Codepage) -> Vec<String> {
    decoder.feed(bytes).unwrap();
    let mut packets = Vec::new();
    while let Some(packet) = decoder.next_packet().unwrap() {
        let mut text = String::new();
        codepage.decode_into(packet, &mut text);
        packets.push(text);
    }
    packets
}

#[test]
fn server_packets_match_the_reference_encrypter() {
    for &(number, text, bytes) in vectors::CHANNEL_SERVER {
        let codepage = codepage(number);
        let mut plain = Vec::new();
        codepage.encode_into(text, &mut plain);
        let mut out = Vec::new();
        channel::encode_server_packet(&plain, &mut out);
        assert_eq!(out, unhex(bytes), "{text:?}");

        let mut decoder = ChannelDecoder::from_server(channel::DEFAULT_LIMIT);
        let expected = text.replace('中', "?");
        assert_eq!(decode_all(&mut decoder, &out, codepage), [expected]);
    }
}

#[test]
fn client_packets_decode_as_the_reference_decrypter_reads_them() {
    for &(key, packets, bytes) in vectors::CHANNEL_CLIENT {
        let bytes = unhex(bytes);
        let expected: Vec<&str> = packets.split('\u{ff}').collect();
        let key = SessionKey::new(key);

        let mut decoder = ChannelDecoder::from_client(channel::DEFAULT_LIMIT);
        if let Some(key) = key {
            decoder.set_session_key(key);
        }
        assert_eq!(
            decode_all(&mut decoder, &bytes, Codepage::Windows1250),
            expected,
            "key {key:?}"
        );

        // Our client side wrote these bytes: the same packets give the same bytes again.
        let first: u16 = expected[0].split(' ').next().unwrap().parse().unwrap();
        let mut encoder = ClientEncoder::new(Codepage::Windows1250, first);
        if let Some(key) = key {
            encoder.set_session_key(key);
        }
        let mut out = Vec::new();
        for packet in &expected {
            let (number, text) = packet.split_once(' ').unwrap();
            assert_eq!(encoder.encode(text, &mut out).to_string(), number);
        }
        assert_eq!(out, bytes, "key {key:?}");
    }
}

#[test]
fn the_key_applies_from_the_packet_after_the_handshake_in_the_same_read() {
    let key = SessionKey::new(0x0001_02C3).unwrap();
    let mut encoder = ClientEncoder::new(Codepage::Windows1252, 7);
    let mut stream = Vec::new();
    encoder.encode("123456", &mut stream);
    encoder.set_session_key(key);
    encoder.encode("account", &mut stream);
    encoder.encode("password", &mut stream);

    let mut decoder = ChannelDecoder::from_client(channel::DEFAULT_LIMIT);
    decoder.feed(&stream).unwrap();
    assert_eq!(decoder.next_packet(), Ok(Some(&b"7 123456"[..])));
    decoder.set_session_key(key);
    assert_eq!(decoder.next_packet(), Ok(Some(&b"8 account"[..])));
    assert_eq!(decoder.next_packet(), Ok(Some(&b"9 password"[..])));
    assert_eq!(decoder.next_packet(), Ok(None));
}

/// A connection asks whether the session line is ready, reads it, sets the key, then reads the next packet of the
/// same read: `has_packet` must not decrypt past the packet it found.
#[test]
fn has_packet_leaves_the_next_packet_for_the_new_key() {
    let key = SessionKey::new(0x0001_02C3).unwrap();
    let mut encoder = ClientEncoder::new(Codepage::Windows1252, 7);
    let mut stream = Vec::new();
    encoder.encode("123456", &mut stream);
    encoder.set_session_key(key);
    encoder.encode("account", &mut stream);

    let mut decoder = ChannelDecoder::from_client(channel::DEFAULT_LIMIT);
    assert_eq!(decoder.has_packet(), Ok(false));
    decoder.feed(&stream).unwrap();
    assert_eq!(decoder.has_packet(), Ok(true));
    assert_eq!(decoder.has_packet(), Ok(true));
    assert_eq!(decoder.next_packet(), Ok(Some(&b"7 123456"[..])));
    decoder.set_session_key(key);
    assert_eq!(decoder.has_packet(), Ok(true));
    // A read before taking it compacts the buffer; the packet found stays the same.
    let _ = decoder.read_buf();
    assert_eq!(decoder.next_packet(), Ok(Some(&b"8 account"[..])));
    assert_eq!(decoder.has_packet(), Ok(false));
}

#[test]
fn packets_are_found_whatever_the_reads() {
    let key = SessionKey::new(194).unwrap();
    let mut encoder = ClientEncoder::new(Codepage::Windows1252, 100);
    encoder.set_session_key(key);
    let texts = ["walk 10 20 1 11", "say hello there", &"x".repeat(300), "0"];
    let mut stream = Vec::new();
    for text in texts {
        encoder.encode(text, &mut stream);
    }
    for chunk_size in [1, 2, 7, stream.len()] {
        let mut decoder = ChannelDecoder::from_client(channel::DEFAULT_LIMIT);
        decoder.set_session_key(key);
        let mut packets = Vec::new();
        for chunk in stream.chunks(chunk_size) {
            let room = decoder.read_buf();
            room[..chunk.len()].copy_from_slice(chunk);
            decoder.filled(chunk.len());
            while let Some(packet) = decoder.next_packet().unwrap() {
                packets.push(String::from_utf8(packet.to_vec()).unwrap());
            }
        }
        let expected: Vec<String> = texts
            .iter()
            .zip(100..)
            .map(|(text, number)| format!("{number} {text}"))
            .collect();
        assert_eq!(packets, expected, "reads of {chunk_size}");
    }
}

#[test]
fn a_packet_longer_than_the_limit_is_an_error() {
    let mut decoder = ChannelDecoder::from_server(16);
    decoder.feed(&[0x7E; 16]).unwrap();
    assert_eq!(decoder.next_packet(), Err(FrameError::TooLong { limit: 16 }));
}

/// Packets past the receive buffer's first 512 bytes, up to the largest that fits the limit, whatever the reads: the
/// buffer grows on demand and gives the room back between them.
#[test]
fn packets_above_the_initial_buffer_up_to_the_limit_decode() {
    const LIMIT: usize = 4096;
    let encode = |len: usize| {
        let text: Vec<u8> = (0..len).map(|i| b'a' + u8::try_from(i % 26).unwrap()).collect();
        let mut out = Vec::new();
        channel::encode_server_packet(&text, &mut out);
        (text, out)
    };
    // The longest text whose packet is exactly the limit.
    let largest = (1..LIMIT).rev().find(|&len| encode(len).1.len() <= LIMIT).unwrap();
    assert_eq!(encode(largest).1.len(), LIMIT);
    let lengths = [500, 511, 512, 513, 1000, 1024, 2047, 2048, 2049, 3000, largest, 10];
    let mut stream = Vec::new();
    let mut texts = Vec::new();
    for len in lengths {
        let (text, bytes) = encode(len);
        texts.push(text);
        stream.extend_from_slice(&bytes);
    }
    for chunk_size in [1, 7, 511, 512, 513, 4096] {
        let mut decoder = ChannelDecoder::from_server(LIMIT);
        let mut got = Vec::new();
        let mut rest = &stream[..];
        while !rest.is_empty() {
            let room = decoder.read_buf();
            assert!(!room.is_empty(), "reads of {chunk_size}: no room");
            let n = room.len().min(chunk_size).min(rest.len());
            room[..n].copy_from_slice(&rest[..n]);
            decoder.filled(n);
            rest = &rest[n..];
            while let Some(packet) = decoder.next_packet().unwrap() {
                got.push(packet.to_vec());
            }
        }
        assert_eq!(got, texts, "reads of {chunk_size}");
    }
    // The same through `feed`, one packet at a time.
    let mut decoder = ChannelDecoder::from_server(LIMIT);
    for (len, text) in lengths.iter().zip(&texts) {
        decoder.feed(&encode(*len).1).unwrap();
        assert_eq!(decoder.next_packet().unwrap(), Some(&text[..]));
        assert_eq!(decoder.next_packet().unwrap(), None);
    }
}

/// An unfinished packet that fills the limit is too long, read or fed; a feed past the limit is refused whole.
#[test]
fn an_unfinished_packet_at_the_limit_is_too_long() {
    const LIMIT: usize = 4096;
    let mut decoder = ChannelDecoder::from_server(LIMIT);
    let mut read = 0;
    loop {
        let room = decoder.read_buf();
        if room.is_empty() {
            break;
        }
        room.fill(0x05);
        let n = room.len();
        decoder.filled(n);
        read += n;
        if read < LIMIT {
            assert_eq!(decoder.next_packet(), Ok(None));
        }
    }
    assert_eq!(read, LIMIT);
    assert_eq!(decoder.next_packet(), Err(FrameError::TooLong { limit: LIMIT }));
    let mut fed = ChannelDecoder::from_server(LIMIT);
    fed.feed(&[0x05; LIMIT - 1]).unwrap();
    assert_eq!(fed.next_packet(), Ok(None));
    assert_eq!(fed.feed(&[0x05; 2]), Err(FrameError::TooLong { limit: LIMIT }));
    fed.feed(&[0x05]).unwrap();
    assert_eq!(fed.next_packet(), Err(FrameError::TooLong { limit: LIMIT }));
}

#[test]
fn client_packing_has_the_sizes_of_the_clients_packer() {
    // Sizes from the client's own send path (reverse engineering notes): runs of digits, spaces, `-` and `.` take
    // half a byte per character, other runs a byte, plus a header per chunk of up to 126 and the end byte.
    let size = |text: &[u8]| {
        let mut out = Vec::new();
        pack::pack_client(text, &mut out);
        out.len()
    };
    assert_eq!(size(b""), 1);
    assert_eq!(size(b"100 say hi"), 13);
    assert_eq!(size(b"0 a"), 5);
    assert_eq!(size(&[b'a'; 127]), 130);
    assert_eq!(size(&[b'5'; 127]), 67);
}

#[test]
fn long_literal_runs_unpack_by_the_header_bit() {
    // A literal chunk of 123 to 126 bytes has a header of 0x7B to 0x7E. The reference server reads headers above
    // 0x7A as nibble chunks and garbles such packets; the header's bit 7 decides here (protocol spec).
    for run in [122, 123, 126, 127, 252] {
        let text = format!("say {}", "a".repeat(run));
        let mut packed = Vec::new();
        pack::pack_client(text.as_bytes(), &mut packed);
        assert_eq!(packed.pop(), Some(pack::END));
        let mut out = Vec::new();
        pack::unpack(&packed, &mut out);
        assert_eq!(out, text.as_bytes(), "run of {run}");
    }
}

#[test]
fn nibbles_zero_and_fifteen_stand_for_nothing() {
    let mut out = Vec::new();
    // Four nibble slots: `1`, `0`, `F`, `4` → " ", nothing, nothing, "0".
    pack::unpack(&[0x84, 0x10, 0xF4], &mut out);
    assert_eq!(out, b" 0");
}

#[test]
fn random_text_round_trips_through_both_sides() {
    let mut rng = Rng::new(0x5EED_0002);
    let alphabet: Vec<u8> = b" -.0123456789abcXYZ_^#\xE9\x80".to_vec();
    for _ in 0..300 {
        let len = rng.below(400);
        let text = rng.bytes(len, &alphabet);

        let mut packed = Vec::new();
        pack::pack_server(&text, &mut packed);
        let mut decoder = ChannelDecoder::from_server(channel::DEFAULT_LIMIT);
        decoder.feed(&packed).unwrap();
        assert_eq!(decoder.next_packet(), Ok(Some(text.as_slice())));

        let key = SessionKey::new((rng.next() as u32 & SessionKey::MAX) | 1).unwrap();
        let first = rng.next() as u16;
        let mut encoder = ClientEncoder::new(Codepage::Windows1252, first);
        encoder.set_session_key(key);
        let mut text_utf8 = String::new();
        Codepage::Windows1252.decode_into(&text, &mut text_utf8);
        let mut stream = Vec::new();
        let number = encoder.encode(&text_utf8, &mut stream);
        let mut decoder = ChannelDecoder::from_client(channel::DEFAULT_LIMIT);
        decoder.set_session_key(key);
        decoder.feed(&stream).unwrap();
        let mut expected = format!("{number} ").into_bytes();
        expected.extend_from_slice(&text);
        assert_eq!(decoder.next_packet(), Ok(Some(expected.as_slice())));
    }
}

#[test]
fn random_bytes_never_panic() {
    let mut rng = Rng::new(0x5EED_0003);
    for _ in 0..300 {
        let mut decoder = ChannelDecoder::from_client(512);
        decoder.set_session_key(SessionKey::new((rng.next() as u32 & SessionKey::MAX) | 1).unwrap());
        for _ in 0..8 {
            let len = rng.below(160);
            let bytes = rng.bytes(len, &[]);
            let mut out = Vec::new();
            pack::unpack(&bytes, &mut out);
            if decoder.feed(&bytes).is_err() {
                break;
            }
            while let Ok(Some(_)) = decoder.next_packet() {}
        }
    }
}

#[test]
fn packet_numbers_wrap_from_65535_to_0() {
    let mut encoder = ClientEncoder::new(Codepage::Windows1252, u16::MAX);
    assert_eq!(encoder.next_number(), 0);
    assert_eq!(encoder.encode("0", &mut Vec::new()), 0);
    assert_eq!(encoder.encode("0", &mut Vec::new()), 1);
    let mut encoder = ClientEncoder::new(Codepage::Windows1252, u16::MAX - 1);
    assert_eq!(encoder.encode("0", &mut Vec::new()), u16::MAX - 1);
    assert_eq!(encoder.encode("0", &mut Vec::new()), 0);
}

#[test]
fn a_session_key_is_never_zero() {
    assert_eq!(SessionKey::new(0), None);
    assert_eq!(
        SessionKey::decode(&mut Reader::line("0")).map_err(|e| e.kind()),
        Err(DecodeErrorKind::InvalidValue)
    );
    assert_eq!(SessionKey::decode(&mut Reader::line("42")).map(SessionKey::get), Ok(42));
}

#[test]
fn a_session_key_fits_a_signed_32_bit_number() {
    // The client and the reference server read the key of `NsTeST` and of the session line as a signed 32-bit number.
    assert_eq!(SessionKey::MAX, 2_147_483_647);
    assert_eq!(SessionKey::new(2_147_483_647).map(SessionKey::get), Some(2_147_483_647));
    assert_eq!(SessionKey::new(2_147_483_648), None);
    assert_eq!(SessionKey::new(u32::MAX), None);
    assert_eq!(
        SessionKey::decode(&mut Reader::line("2147483648")).map_err(|e| e.kind()),
        Err(DecodeErrorKind::InvalidValue)
    );
    assert_eq!(
        SessionKey::decode(&mut Reader::line("2147483647")).map(SessionKey::get),
        Ok(2_147_483_647)
    );
}

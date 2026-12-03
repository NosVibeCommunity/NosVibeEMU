//! The login cipher and framing, against the reference server's login encrypter and decrypter.

use proto::login::{self, LoginDecoder};
use proto::{Codepage, FrameError};

use crate::support::{Rng, unhex};
use crate::vectors;

#[test]
fn server_packets_match_the_reference_encrypter() {
    for (text, bytes) in vectors::LOGIN_SERVER {
        let mut plain = Vec::new();
        Codepage::Windows1252.encode_into(text, &mut plain);
        let mut out = Vec::new();
        login::encrypt_server_packet(&plain, &mut out);
        assert_eq!(out, unhex(bytes), "{text}");

        let mut decoder = LoginDecoder::from_server(login::DEFAULT_LIMIT);
        decoder.feed(&out).unwrap();
        assert_eq!(decoder.next_packet(), Ok(Some(text.as_bytes())));
        assert_eq!(decoder.next_packet(), Ok(None));
    }
}

#[test]
fn client_packets_decode_as_the_reference_decrypter_reads_them() {
    let (text, bytes) = vectors::LOGIN_CLIENT;
    let mut out = Vec::new();
    login::encrypt_client_packet(text.as_bytes(), &mut out);
    assert_eq!(out, unhex(bytes));

    let mut decoder = LoginDecoder::from_client(login::DEFAULT_LIMIT);
    decoder.feed(&out).unwrap();
    assert_eq!(decoder.next_packet(), Ok(Some(text.as_bytes())));
}

#[test]
fn every_byte_value_survives_the_client_cipher() {
    let every: Vec<u8> = (0..=u8::MAX).filter(|&b| b != b'\n').collect();
    let bytes = unhex(vectors::LOGIN_CLIENT_ALL_BYTES);
    let mut out = Vec::new();
    login::encrypt_client_packet(&every, &mut out);
    assert_eq!(out, bytes);
    assert_eq!(bytes.last(), Some(&0xD8), "the client's packet end");

    let mut decoder = LoginDecoder::from_client(login::DEFAULT_LIMIT);
    decoder.feed(&bytes).unwrap();
    assert_eq!(decoder.next_packet(), Ok(Some(every.as_slice())));
}

#[test]
fn packets_are_cut_at_line_ends_whatever_the_reads() {
    let mut stream = Vec::new();
    for packet in [&b"first"[..], b"", b"third packet"] {
        login::encrypt_client_packet(packet, &mut stream);
    }
    // All at once, then one byte at a time.
    for chunk_size in [stream.len(), 1, 3] {
        let mut decoder = LoginDecoder::from_client(64);
        let mut packets = Vec::new();
        for chunk in stream.chunks(chunk_size) {
            let room = decoder.read_buf();
            room[..chunk.len()].copy_from_slice(chunk);
            decoder.filled(chunk.len());
            while let Some(packet) = decoder.next_packet().unwrap() {
                packets.push(packet.to_vec());
            }
        }
        assert_eq!(packets, [&b"first"[..], b"", b"third packet"], "reads of {chunk_size}");
    }
}

/// The read loop of a connection: ask, read when nothing is ready, then take. Asking twice changes nothing.
#[test]
fn has_packet_finds_what_next_packet_then_takes() {
    let mut stream = Vec::new();
    for packet in [&b"first"[..], b"", b"third packet"] {
        login::encrypt_client_packet(packet, &mut stream);
    }
    for chunk_size in [stream.len(), 1, 4] {
        let mut decoder = LoginDecoder::from_client(64);
        let mut packets = Vec::new();
        let mut chunks = stream.chunks(chunk_size);
        loop {
            if decoder.has_packet().unwrap() {
                assert!(decoder.has_packet().unwrap());
                packets.push(decoder.next_packet().unwrap().unwrap().to_vec());
                continue;
            }
            let Some(chunk) = chunks.next() else { break };
            decoder.read_buf()[..chunk.len()].copy_from_slice(chunk);
            decoder.filled(chunk.len());
        }
        assert_eq!(packets, [&b"first"[..], b"", b"third packet"], "reads of {chunk_size}");
        assert_eq!(decoder.next_packet(), Ok(None));
    }
}

#[test]
fn a_packet_longer_than_the_limit_is_an_error() {
    let mut decoder = LoginDecoder::from_client(8);
    decoder.feed(&[0x41; 8]).unwrap();
    assert_eq!(decoder.has_packet(), Err(FrameError::TooLong { limit: 8 }));
    assert_eq!(decoder.next_packet(), Err(FrameError::TooLong { limit: 8 }));
    assert!(decoder.read_buf().is_empty());
    assert_eq!(decoder.feed(&[1]), Err(FrameError::TooLong { limit: 8 }));
}

#[test]
fn random_bytes_never_panic() {
    let mut rng = Rng::new(0x5EED_0001);
    for _ in 0..200 {
        let mut decoder = LoginDecoder::from_client(256);
        for _ in 0..8 {
            let len = rng.below(96);
            let bytes = rng.bytes(len, &[]);
            if decoder.feed(&bytes).is_err() {
                break;
            }
            while let Ok(Some(_)) = decoder.next_packet() {}
        }
    }
}

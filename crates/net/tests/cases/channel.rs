//! Channel connections over TCP: packet numbers, the key set between two packets of one write, keep-alives, and
//! what the server sends.

use crate::cases::support::{runtime, serve_channel};
use net::{ConnectionSettings, RecvError};
use packets::ui::Info;
use proto::channel::{self, ChannelDecoder, ClientEncoder, SessionKey, pack};
use proto::{Codepage, Rest};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::Instant;

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(30)
}

#[test]
fn numbered_packets_are_read_with_the_key_set_between_two_of_one_write() {
    runtime().block_on(async {
        let key = SessionKey::new(0x0001_02C3).unwrap();
        let (seen, mut seen_rx) = mpsc::unbounded_channel();
        let served = serve_channel(ConnectionSettings::default(), move |mut connection| {
            let seen = seen.clone();
            async move {
                let first = connection.recv(soon()).await.unwrap();
                seen.send((first.number, first.text.to_owned(), first.is_keepalive()))
                    .unwrap();
                connection.set_session_key(key);
                for _ in 0..3 {
                    let packet = connection.recv(soon()).await.unwrap();
                    seen.send((packet.number, packet.text.to_owned(), packet.is_keepalive()))
                        .unwrap();
                }
                connection
                    .send(&Info {
                        message: Rest("hello there"),
                    })
                    .unwrap();
                connection.finish().await;
            }
        })
        .await;

        let mut encoder = ClientEncoder::new(Codepage::Windows1252, 65_534);
        let mut bytes = Vec::new();
        encoder.encode("66051", &mut bytes);
        encoder.set_session_key(key);
        encoder.encode("account", &mut bytes);
        encoder.encode("0", &mut bytes);
        encoder.encode("select 1", &mut bytes);
        let mut client = TcpStream::connect(served.addr).await.unwrap();
        client.write_all(&bytes).await.unwrap();

        let mut got = Vec::new();
        for _ in 0..4 {
            got.push(seen_rx.recv().await.unwrap());
        }
        assert_eq!(
            got,
            [
                (65_534, "66051".to_owned(), false),
                (0, "account".to_owned(), false),
                (1, "0".to_owned(), true),
                (2, "select 1".to_owned(), false),
            ]
        );

        let mut answer = Vec::new();
        client.read_to_end(&mut answer).await.unwrap();
        let mut decoder = ChannelDecoder::from_server(channel::DEFAULT_LIMIT);
        decoder.feed(&answer).unwrap();
        assert_eq!(decoder.next_packet().unwrap(), Some(&b"info hello there"[..]));
    });
}

#[test]
fn a_packet_without_a_number_ends_the_connection() {
    runtime().block_on(async {
        let (seen, mut seen_rx) = mpsc::unbounded_channel();
        let served = serve_channel(ConnectionSettings::default(), move |mut connection| {
            let seen = seen.clone();
            async move {
                seen.send(connection.recv(soon()).await.err()).unwrap();
            }
        })
        .await;
        // Packed and encrypted with the handshake rule, as the client would, but without a number.
        let mut bytes = Vec::new();
        pack::pack_client(b"hello", &mut bytes);
        bytes.iter_mut().for_each(|b| *b = b.wrapping_add(0x0F));
        let mut client = TcpStream::connect(served.addr).await.unwrap();
        client.write_all(&bytes).await.unwrap();
        assert_eq!(seen_rx.recv().await.unwrap(), Some(RecvError::NoPacketNumber));
    });
}

#[test]
fn a_closed_peer_is_reported() {
    runtime().block_on(async {
        let (seen, mut seen_rx) = mpsc::unbounded_channel();
        let served = serve_channel(ConnectionSettings::default(), move |mut connection| {
            let seen = seen.clone();
            async move {
                seen.send(connection.recv(soon()).await.err()).unwrap();
            }
        })
        .await;
        drop(TcpStream::connect(served.addr).await.unwrap());
        assert_eq!(seen_rx.recv().await.unwrap(), Some(RecvError::Closed));
    });
}

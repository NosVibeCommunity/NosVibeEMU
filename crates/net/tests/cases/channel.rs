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

/// The packets `texts` as the client sends them, each encoded on its own, numbered from 1 (no session key).
fn client_packets(texts: &[&str]) -> Vec<Vec<u8>> {
    let mut encoder = ClientEncoder::new(Codepage::Windows1252, 1);
    texts
        .iter()
        .map(|text| {
            let mut bytes = Vec::new();
            encoder.encode(text, &mut bytes);
            bytes
        })
        .collect()
}

/// Settings whose output overflows with one push of [`OVERFLOW`] bytes.
fn small_output() -> ConnectionSettings {
    ConnectionSettings {
        output_limit: 64,
        ..ConnectionSettings::default()
    }
}

const OVERFLOW: [u8; 65] = [b'x'; 65];

#[test]
fn an_overflowed_output_ends_the_connection_before_a_buffered_packet() {
    runtime().block_on(async {
        let (seen, mut seen_rx) = mpsc::unbounded_channel();
        let served = serve_channel(small_output(), move |mut connection| {
            let seen = seen.clone();
            async move {
                assert_eq!(connection.recv(soon()).await.unwrap().text, "first");
                // The world overflows the queue while the second packet waits in the decoder.
                assert!(connection.outbox().push(&OVERFLOW).is_err());
                seen.send(connection.recv(soon()).await.map(|p| p.text.to_owned()))
                    .unwrap();
            }
        })
        .await;
        let mut client = TcpStream::connect(served.addr).await.unwrap();
        client
            .write_all(&client_packets(&["first", "second"]).concat())
            .await
            .unwrap();
        assert_eq!(
            seen_rx.recv().await.unwrap(),
            Err(RecvError::OutputEnded(net::OutputEnd::Overflow))
        );
    });
}

#[test]
fn an_overflowed_output_wins_over_a_ready_read() {
    runtime().block_on(async {
        let (seen, mut seen_rx) = mpsc::unbounded_channel();
        let (sent, sent_rx) = tokio::sync::oneshot::channel::<()>();
        let sent_rx = std::sync::Mutex::new(Some(sent_rx));
        let served = serve_channel(small_output(), move |mut connection| {
            let seen = seen.clone();
            let sent_rx = sent_rx.lock().unwrap().take().unwrap();
            async move {
                assert_eq!(connection.recv(soon()).await.unwrap().text, "first");
                assert!(connection.outbox().push(&OVERFLOW).is_err());
                // The next packet is on the socket, ready to read, before the connection reads again.
                sent_rx.await.unwrap();
                tokio::time::sleep(Duration::from_millis(50)).await;
                seen.send(connection.recv(soon()).await.map(|p| p.text.to_owned()))
                    .unwrap();
            }
        })
        .await;
        let packets = client_packets(&["first", "second"]);
        let mut client = TcpStream::connect(served.addr).await.unwrap();
        // The first packet alone, then the second once the server has read it.
        client.write_all(&packets[0]).await.unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        client.write_all(&packets[1]).await.unwrap();
        sent.send(()).unwrap();
        assert_eq!(
            seen_rx.recv().await.unwrap(),
            Err(RecvError::OutputEnded(net::OutputEnd::Overflow))
        );
    });
}

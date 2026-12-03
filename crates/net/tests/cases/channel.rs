//! Channel connections over TCP: packet numbers, the key set between two packets of one write, keep-alives, and
//! what the server sends.

use crate::cases::support::{runtime, serve_channel};
use net::{ConnectionSettings, RecvError, WhenFull};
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

/// Work waited on with `wait_for` runs while the connection is still read: packets that arrive meanwhile are kept, in
/// order, for `recv`, and the work's result comes back (council round 3: the character screen must keep hearing the
/// client while it waits on storage).
#[test]
fn packets_that_arrive_during_a_wait_are_kept_for_recv() {
    runtime().block_on(async {
        let (seen, mut seen_rx) = mpsc::unbounded_channel();
        let (done, done_rx) = tokio::sync::oneshot::channel::<u32>();
        let done_rx = std::sync::Mutex::new(Some(done_rx));
        let served = serve_channel(ConnectionSettings::default(), move |mut connection| {
            let seen = seen.clone();
            let done_rx = done_rx.lock().unwrap().take();
            async move {
                let first = connection.recv(soon()).await.unwrap();
                seen.send(first.text.to_owned()).unwrap();
                let answer = connection
                    .wait_for(soon(), WhenFull::Pause, done_rx.unwrap())
                    .await
                    .unwrap()
                    .unwrap();
                seen.send(format!("work {answer}")).unwrap();
                for _ in 0..2 {
                    let packet = connection.recv(soon()).await.unwrap();
                    seen.send(packet.text.to_owned()).unwrap();
                }
            }
        })
        .await;

        let mut encoder = ClientEncoder::new(Codepage::Windows1252, 1);
        let mut bytes = Vec::new();
        encoder.encode("66051", &mut bytes);
        let mut client = TcpStream::connect(served.addr).await.unwrap();
        client.write_all(&bytes).await.unwrap();
        assert_eq!(seen_rx.recv().await.unwrap(), "66051");
        // Two packets while the work runs, then the work answers.
        bytes.clear();
        encoder.encode("select 1", &mut bytes);
        encoder.encode("game_start", &mut bytes);
        client.write_all(&bytes).await.unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        done.send(7).unwrap();
        assert_eq!(seen_rx.recv().await.unwrap(), "work 7");
        assert_eq!(seen_rx.recv().await.unwrap(), "select 1");
        assert_eq!(seen_rx.recv().await.unwrap(), "game_start");
    });
}

/// A peer that leaves ends the wait at once, although the work never answers; so does the deadline.
#[test]
fn a_wait_ends_when_the_peer_leaves_or_at_its_deadline() {
    runtime().block_on(async {
        let (seen, mut seen_rx) = mpsc::unbounded_channel();
        let served = serve_channel(ConnectionSettings::default(), move |mut connection| {
            let seen = seen.clone();
            async move {
                let first = connection.recv(soon()).await.unwrap();
                let deadline = if first.text == "short" {
                    Instant::now() + Duration::from_millis(100)
                } else {
                    soon()
                };
                let started = Instant::now();
                let ended = connection
                    .wait_for(deadline, WhenFull::Pause, std::future::pending::<()>())
                    .await;
                seen.send((ended, started.elapsed() < Duration::from_secs(10))).unwrap();
            }
        })
        .await;

        for (first, expected) in [("leave", RecvError::Closed), ("short", RecvError::TimedOut)] {
            let mut encoder = ClientEncoder::new(Codepage::Windows1252, 1);
            let mut bytes = Vec::new();
            encoder.encode(first, &mut bytes);
            let mut client = TcpStream::connect(served.addr).await.unwrap();
            client.write_all(&bytes).await.unwrap();
            if first == "leave" {
                tokio::time::sleep(Duration::from_millis(50)).await;
                client.shutdown().await.unwrap();
            }
            assert_eq!(seen_rx.recv().await.unwrap(), (Err(expected), true), "{first}");
        }
    });
}

/// Council round 3 of Phase 2: once what the peer sent filled the frame limit, the wait stopped reading, so a peer that
/// then left was not noticed until the work answered. With `WhenFull::End` a full buffer ends the wait at once; with
/// `WhenFull::Pause` reading pauses and the work still answers, with the packets kept.
#[test]
fn a_full_buffer_ends_or_pauses_a_wait() {
    runtime().block_on(async {
        let settings = ConnectionSettings {
            frame_limit: 256,
            ..ConnectionSettings::default()
        };
        let (seen, mut seen_rx) = mpsc::unbounded_channel();
        let (release, release_rx) = tokio::sync::watch::channel(false);
        let served = serve_channel(settings, move |mut connection| {
            let seen = seen.clone();
            let mut release_rx = release_rx.clone();
            async move {
                let first = connection.recv(soon()).await.unwrap();
                let when_full = if first.text == "end" {
                    WhenFull::End
                } else {
                    WhenFull::Pause
                };
                let work = async move {
                    let _ = release_rx.wait_for(|released| *released).await;
                    7
                };
                let ended = connection.wait_for(soon(), when_full, work).await;
                let next = connection.recv(soon()).await.map(|packet| packet.text.to_owned());
                seen.send((ended, next)).unwrap();
            }
        })
        .await;

        for first in ["end", "pause"] {
            let mut encoder = ClientEncoder::new(Codepage::Windows1252, 1);
            let mut bytes = Vec::new();
            encoder.encode(first, &mut bytes);
            let mut client = TcpStream::connect(served.addr).await.unwrap();
            client.write_all(&bytes).await.unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
            // More than the frame limit of whole packets while the work runs; the peer stays.
            bytes.clear();
            for _ in 0..64 {
                encoder.encode("walk 1 2 3", &mut bytes);
            }
            client.write_all(&bytes).await.unwrap();
            if first == "end" {
                let (ended, _) = tokio::time::timeout(Duration::from_secs(5), seen_rx.recv())
                    .await
                    .expect("a full buffer ends the wait at once")
                    .unwrap();
                assert_eq!(ended, Err(RecvError::Flooded));
            } else {
                tokio::time::sleep(Duration::from_millis(100)).await;
                assert!(seen_rx.try_recv().is_err(), "the paused wait still runs");
                release.send(true).unwrap();
                let (ended, next) = seen_rx.recv().await.unwrap();
                assert_eq!(ended, Ok(7));
                assert_eq!(next.as_deref(), Ok("walk 1 2 3"));
            }
        }
    });
}

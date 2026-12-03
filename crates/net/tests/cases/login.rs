//! Login connections over TCP: reading, answering, deadlines, slow readers, oversized packets and the shutdown.

use crate::cases::support::{runtime, serve_login};
use net::{ConnectionSettings, OutputEnd, RecvError};
use packets::login::{LoginRefusal, LoginRefused};
use proto::login::{self, LoginDecoder};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::Instant;

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(30)
}

/// Everything the server sends until it closes, decrypted.
async fn answers(stream: &mut TcpStream) -> Vec<String> {
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).await.unwrap();
    let mut decoder = LoginDecoder::from_server(login::DEFAULT_LIMIT);
    decoder.feed(&bytes).unwrap();
    let mut lines = Vec::new();
    while let Some(line) = decoder.next_packet().unwrap() {
        lines.push(String::from_utf8(line.to_vec()).unwrap());
    }
    lines
}

#[test]
fn a_packet_is_read_and_the_answer_arrives_before_the_close() {
    runtime().block_on(async {
        let (seen, mut seen_rx) = mpsc::unbounded_channel();
        let served = serve_login(ConnectionSettings::default(), move |mut connection| {
            let seen = seen.clone();
            async move {
                let text = connection.recv(soon()).await.unwrap().to_owned();
                seen.send(text).unwrap();
                connection
                    .send(&LoginRefused {
                        reason: LoginRefusal::Banned,
                    })
                    .unwrap();
                connection.finish().await;
            }
        })
        .await;

        let mut client = TcpStream::connect(served.addr).await.unwrap();
        let mut packet = Vec::new();
        login::encrypt_client_packet(b"NoS0575 1 name hash NONE", &mut packet);
        client.write_all(&packet).await.unwrap();
        assert_eq!(answers(&mut client).await, ["failc 7"]);
        assert_eq!(seen_rx.recv().await.unwrap(), "NoS0575 1 name hash NONE");
    });
}

#[test]
fn a_silent_client_times_out() {
    runtime().block_on(async {
        let (seen, mut seen_rx) = mpsc::unbounded_channel();
        let served = serve_login(ConnectionSettings::default(), move |mut connection| {
            let seen = seen.clone();
            async move {
                let deadline = Instant::now() + Duration::from_millis(50);
                seen.send(connection.recv(deadline).await.err()).unwrap();
                connection.finish().await;
            }
        })
        .await;
        let mut client = TcpStream::connect(served.addr).await.unwrap();
        assert_eq!(seen_rx.recv().await.unwrap(), Some(RecvError::TimedOut));
        assert_eq!(answers(&mut client).await, Vec::<String>::new());
    });
}

#[test]
fn a_client_that_does_not_read_is_disconnected_at_the_output_limit() {
    runtime().block_on(async {
        let (seen, mut seen_rx) = mpsc::unbounded_channel();
        let settings = ConnectionSettings {
            output_limit: 1024,
            ..ConnectionSettings::default()
        };
        let served = serve_login(settings, move |mut connection| {
            let seen = seen.clone();
            async move {
                // Without yielding, the writer cannot drain anything: the queue overflows exactly at the limit.
                let refused = LoginRefused {
                    reason: LoginRefusal::Maintenance,
                };
                let sent = (0..1000).take_while(|_| connection.send(&refused).is_ok()).count();
                seen.send(format!("{sent}")).unwrap();
                seen.send(format!("{:?}", connection.recv(soon()).await.err())).unwrap();
            }
        })
        .await;
        let _client = TcpStream::connect(served.addr).await.unwrap();
        // `failc 3` and its line end are 8 bytes: 128 of them fill 1024 bytes, the 129th overflows.
        assert_eq!(seen_rx.recv().await.unwrap(), "128");
        assert_eq!(
            seen_rx.recv().await.unwrap(),
            format!("{:?}", Some(RecvError::OutputEnded(OutputEnd::Overflow)))
        );
    });
}

#[test]
fn a_packet_longer_than_the_frame_limit_ends_the_connection() {
    runtime().block_on(async {
        let (seen, mut seen_rx) = mpsc::unbounded_channel();
        let settings = ConnectionSettings {
            frame_limit: 16,
            ..ConnectionSettings::default()
        };
        let served = serve_login(settings, move |mut connection| {
            let seen = seen.clone();
            async move {
                seen.send(connection.recv(soon()).await.err()).unwrap();
            }
        })
        .await;
        let mut client = TcpStream::connect(served.addr).await.unwrap();
        client.write_all(&[0x41; 32]).await.unwrap();
        assert_eq!(
            seen_rx.recv().await.unwrap(),
            Some(RecvError::Frame(proto::FrameError::TooLong { limit: 16 }))
        );
    });
}

#[test]
fn the_shutdown_ends_reads_stops_accepting_and_drains() {
    runtime().block_on(async {
        let (seen, mut seen_rx) = mpsc::unbounded_channel();
        let served = serve_login(ConnectionSettings::default(), move |mut connection| {
            let seen = seen.clone();
            async move {
                let far = Instant::now() + Duration::from_secs(600);
                seen.send(connection.recv(far).await.err()).unwrap();
                connection.finish().await;
            }
        })
        .await;
        let mut client = TcpStream::connect(served.addr).await.unwrap();
        // Let the connection be accepted and start waiting.
        while served.shutdown.running() == 0 {
            tokio::task::yield_now().await;
        }
        served.shutdown.start();
        assert_eq!(seen_rx.recv().await.unwrap(), Some(RecvError::Shutdown));
        assert!(served.shutdown.drained(Duration::from_secs(30)).await);
        assert_eq!(answers(&mut client).await, Vec::<String>::new());
        served.listener.await.unwrap();
        assert!(TcpStream::connect(served.addr).await.is_err());
    });
}

#[test]
fn cancelling_drops_a_connection_stuck_after_the_grace_period() {
    runtime().block_on(async {
        /// Tells the test when the handler's state is dropped: its clean-up runs on cancellation too.
        struct Dropped(mpsc::UnboundedSender<&'static str>);
        impl Drop for Dropped {
            fn drop(&mut self) {
                let _ = self.0.send("dropped");
            }
        }
        let (seen, mut seen_rx) = mpsc::unbounded_channel();
        let served = serve_login(ConnectionSettings::default(), move |connection| {
            let dropped = Dropped(seen.clone());
            async move {
                // Stuck where no shutdown signal reaches it (a query blocked on a lock, say).
                let _held = (connection, dropped);
                std::future::pending::<()>().await;
            }
        })
        .await;
        let mut client = TcpStream::connect(served.addr).await.unwrap();
        while served.shutdown.running() == 0 {
            tokio::task::yield_now().await;
        }
        served.shutdown.start();
        assert!(!served.shutdown.drained(Duration::from_millis(50)).await);
        served.shutdown.cancel();
        assert!(served.shutdown.drained(Duration::from_secs(30)).await);
        assert_eq!(seen_rx.recv().await, Some("dropped"));
        assert_eq!(answers(&mut client).await, Vec::<String>::new());
    });
}

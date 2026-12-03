//! The output queue's bound (`docs/spec/connection/sessions.md` §5): what is queued plus what the writer is writing
//! never exceeds the limit, a push that would exceed it allocates nothing, a write blocked on a slow reader ends at
//! once on overflow, and an idle queue gives its burst's memory back.

use crate::cases::support::{runtime, serve_channel};
use net::{Closed, ConnectionSettings, OutputEnd};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::net::{TcpSocket, TcpStream};
use tokio::sync::mpsc;
use tokio::time::Instant;

const MIB: usize = 1024 * 1024;

/// A client that never reads, with a small receive buffer: the server's socket fills after a few MiB at most
/// (`tcp_wmem` caps the send buffer at 4 MiB by default).
async fn non_reader(addr: std::net::SocketAddr) -> TcpStream {
    let socket = TcpSocket::new_v4().unwrap();
    socket.set_recv_buffer_size(4096).unwrap();
    socket.connect(addr).await.unwrap()
}

#[test]
fn the_batch_being_written_counts_against_the_limit() {
    runtime().block_on(async {
        let (seen, mut seen_rx) = mpsc::unbounded_channel();
        let settings = ConnectionSettings {
            output_limit: 16 * MIB,
            // A blocked write must end on the overflow, not on this.
            write_timeout: Duration::from_secs(600),
            ..ConnectionSettings::default()
        };
        let served = serve_channel(settings, move |connection| {
            let seen = seen.clone();
            async move {
                let outbox = connection.outbox();
                let chunk = vec![0x41; 10 * MIB];
                seen.send(format!("{:?}", outbox.push(&chunk))).unwrap();
                // Let the writer take the batch and block on the socket.
                for _ in 0..10 {
                    tokio::task::yield_now().await;
                }
                seen.send(format!("{}", outbox.queued() / MIB)).unwrap();
                // 10 MiB being written and 10 MiB more would be 20 MiB: refused.
                seen.send(format!("{:?}", outbox.push(&chunk))).unwrap();
                let started = Instant::now();
                let end = outbox.ended().await;
                seen.send(format!("{end:?} {}", started.elapsed() < Duration::from_secs(5)))
                    .unwrap();
                drop(connection);
            }
        })
        .await;
        let _client = non_reader(served.addr).await;
        assert_eq!(seen_rx.recv().await.unwrap(), "Ok(())");
        assert_eq!(seen_rx.recv().await.unwrap(), "10");
        assert_eq!(seen_rx.recv().await.unwrap(), format!("{:?}", Err::<(), _>(Closed)));
        assert_eq!(seen_rx.recv().await.unwrap(), format!("{:?} true", OutputEnd::Overflow));
    });
}

#[test]
fn a_push_beyond_the_limit_is_refused_before_it_is_written() {
    runtime().block_on(async {
        let (seen, mut seen_rx) = mpsc::unbounded_channel();
        let settings = ConnectionSettings {
            output_limit: 1024,
            ..ConnectionSettings::default()
        };
        let served = serve_channel(settings, move |connection| {
            let seen = seen.clone();
            async move {
                let outbox = connection.outbox();
                let mut wrote = false;
                let pushed = outbox.push_with(2048, |queue| {
                    wrote = true;
                    queue.resize(2048, 0);
                });
                seen.send(format!("{pushed:?} {wrote} {}", outbox.held())).unwrap();
                seen.send(format!("{:?}", outbox.ended().await)).unwrap();
            }
        })
        .await;
        let _client = TcpStream::connect(served.addr).await.unwrap();
        assert_eq!(
            seen_rx.recv().await.unwrap(),
            format!("{:?} false 0", Err::<(), _>(Closed))
        );
        assert_eq!(seen_rx.recv().await.unwrap(), format!("{:?}", OutputEnd::Overflow));
    });
}

#[test]
fn an_idle_queue_gives_back_the_memory_of_a_burst() {
    runtime().block_on(async {
        let (seen, mut seen_rx) = mpsc::unbounded_channel();
        let settings = ConnectionSettings {
            output_limit: MIB,
            ..ConnectionSettings::default()
        };
        let served = serve_channel(settings, move |connection| {
            let seen = seen.clone();
            async move {
                let outbox = connection.outbox();
                for _ in 0..16 {
                    outbox.push(&[0x42; 32 * 1024]).unwrap();
                }
                let burst = outbox.held();
                let deadline = Instant::now() + Duration::from_secs(10);
                while (outbox.queued() > 0 || outbox.held() > net::OUTPUT_KEEP * 2) && Instant::now() < deadline {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                seen.send((burst, outbox.queued(), outbox.held())).unwrap();
                drop(connection);
            }
        })
        .await;
        let mut client = TcpStream::connect(served.addr).await.unwrap();
        let reader = tokio::spawn(async move {
            let mut sink = Vec::new();
            let _ = client.read_to_end(&mut sink).await;
            sink.len()
        });
        let (burst, queued, held) = seen_rx.recv().await.unwrap();
        assert!(burst >= 512 * 1024, "{burst}");
        assert_eq!(queued, 0);
        assert!(held <= net::OUTPUT_KEEP * 2, "{held}");
        assert_eq!(reader.await.unwrap(), 512 * 1024);
    });
}

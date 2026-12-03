//! Running a listener with a handler written in the test.

use net::{
    Admission, ChannelConnection, ConnectionSettings, Listener, ListenerContext, LoginConnection, RateLimit, Shutdown,
};
use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinHandle;

/// A runtime on the test's thread: tasks only run while the test awaits, which makes the slow-reader test exact.
pub fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a tokio runtime")
}

/// A server with one listener on a free loopback port.
pub struct Served {
    pub addr: SocketAddr,
    pub shutdown: Shutdown,
    pub listener: JoinHandle<()>,
}

fn context(settings: ConnectionSettings, shutdown: &Shutdown) -> ListenerContext {
    ListenerContext {
        settings,
        admission: Arc::new(Admission::new(
            64,
            RateLimit {
                burst: 64,
                refill: Duration::from_millis(1),
            },
        )),
        shutdown: shutdown.signal(),
    }
}

/// Serves login connections with `handler`. Call inside the runtime.
pub async fn serve_login<F, Fut>(settings: ConnectionSettings, handler: F) -> Served
where
    F: Fn(LoginConnection) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let listener = Listener::bind("127.0.0.1:0".parse().unwrap()).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = Shutdown::new();
    let listener = listener.serve_login(
        context(settings, &shutdown),
        Arc::new(move |connection| Box::pin(handler(connection))),
    );
    Served {
        addr,
        shutdown,
        listener,
    }
}

/// Serves channel connections with `handler`. Call inside the runtime.
pub async fn serve_channel<F, Fut>(settings: ConnectionSettings, handler: F) -> Served
where
    F: Fn(ChannelConnection) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let listener = Listener::bind("127.0.0.1:0".parse().unwrap()).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = Shutdown::new();
    let listener = listener.serve_channel(
        context(settings, &shutdown),
        Arc::new(move |connection| Box::pin(handler(connection))),
    );
    Served {
        addr,
        shutdown,
        listener,
    }
}

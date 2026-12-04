//! Listeners: accept connections, admit them by address, and run a handler per connection.

use crate::connection::{ChannelConnection, ConnectionSettings, LoginConnection};
use crate::outbox::Outbox;
use crate::race::{Either, race};
use crate::rate::{RateLimit, RateLimiter, bucket_key};
use crate::shutdown::{ShutdownSignal, TaskGuard};
use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// The future a connection handler returns.
pub type HandlerFuture = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

/// What runs a login connection, from accept to close.
pub type LoginHandler = Arc<dyn Fn(LoginConnection) -> HandlerFuture + Send + Sync>;

/// What runs a channel connection, from accept to close.
pub type ChannelHandler = Arc<dyn Fn(ChannelConnection) -> HandlerFuture + Send + Sync>;

/// Which connections are let in, per IP address, across every listener that shares it.
#[derive(Debug)]
pub struct Admission {
    max_open_per_ip: usize,
    rate: RateLimiter,
    open: Mutex<HashMap<IpAddr, usize>>,
}

/// An admitted connection's place in its address's count; dropping it frees the place.
#[derive(Debug)]
pub struct AdmissionTicket {
    admission: Arc<Admission>,
    key: IpAddr,
}

/// Why a connection was not admitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The address has opened too many connections recently.
    TooFast,
    /// The address has too many connections open.
    TooMany,
}

impl Admission {
    /// At most `max_open_per_ip` connections open at once per address, opened at most as fast as `rate`.
    #[must_use]
    pub fn new(max_open_per_ip: usize, rate: RateLimit) -> Self {
        Self {
            max_open_per_ip,
            rate: RateLimiter::new(rate),
            open: Mutex::new(HashMap::new()),
        }
    }

    /// Lets a connection from `ip` in at `now`, or says why not.
    ///
    /// # Errors
    /// [`Refusal`] when the address is over one of its limits.
    pub fn admit(self: &Arc<Self>, ip: IpAddr, now: Instant) -> Result<AdmissionTicket, Refusal> {
        let key = bucket_key(ip);
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let count = open.get(&key).copied().unwrap_or(0);
        if count >= self.max_open_per_ip {
            return Err(Refusal::TooMany);
        }
        if !self.rate.allow(ip, now) {
            return Err(Refusal::TooFast);
        }
        open.insert(key, count + 1);
        Ok(AdmissionTicket {
            admission: Arc::clone(self),
            key,
        })
    }

    /// How many connections from `ip` are open.
    #[must_use]
    pub fn open_from(&self, ip: IpAddr) -> usize {
        let open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        open.get(&bucket_key(ip)).copied().unwrap_or(0)
    }
}

impl Drop for AdmissionTicket {
    fn drop(&mut self) {
        let mut open = self.admission.open.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(count) = open.get_mut(&self.key) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                open.remove(&self.key);
            }
        }
    }
}

/// What a connection holds until it ends: its place in the shutdown's count and in its address's count.
#[derive(Debug)]
pub(crate) struct Held {
    _task: TaskGuard,
    _ticket: AdmissionTicket,
}

/// What every listener of a server shares.
#[derive(Debug, Clone)]
pub struct ListenerContext {
    /// Limits of each connection.
    pub settings: ConnectionSettings,
    /// Per-address admission, shared by every listener so the limits count all ports together.
    pub admission: Arc<Admission>,
    /// The server's shutdown.
    pub shutdown: ShutdownSignal,
}

/// A bound TCP listener, not yet accepting.
#[derive(Debug)]
pub struct Listener {
    tcp: TcpListener,
}

impl Listener {
    /// Binds `addr` (port 0 picks a free port).
    ///
    /// # Errors
    /// The operating system's error when the address cannot be bound.
    pub async fn bind(addr: SocketAddr) -> io::Result<Self> {
        Ok(Self {
            tcp: TcpListener::bind(addr).await?,
        })
    }

    /// The address it is bound to.
    ///
    /// # Errors
    /// The operating system's error.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.tcp.local_addr()
    }

    /// Accepts login connections until the shutdown starts, each run by `handler` in a task of its own, which
    /// [`Shutdown::cancel`](crate::Shutdown::cancel) drops wherever it waits.
    pub fn serve_login(self, context: ListenerContext, handler: LoginHandler) -> JoinHandle<()> {
        tokio::spawn(self.accept_loop(context, move |stream, peer, context, held| {
            let (outbox, reader) = start(stream, peer, &context.settings);
            let cancel = context.shutdown.clone();
            let connection = LoginConnection::new(peer, reader, outbox, context.shutdown, &context.settings, held);
            tokio::spawn(cancellable(handler(connection), cancel));
        }))
    }

    /// Accepts channel connections until the shutdown starts, each run by `handler` in a task of its own, which
    /// [`Shutdown::cancel`](crate::Shutdown::cancel) drops wherever it waits.
    pub fn serve_channel(self, context: ListenerContext, handler: ChannelHandler) -> JoinHandle<()> {
        tokio::spawn(self.accept_loop(context, move |stream, peer, context, held| {
            let (outbox, reader) = start(stream, peer, &context.settings);
            let cancel = context.shutdown.clone();
            let connection = ChannelConnection::new(peer, reader, outbox, context.shutdown, &context.settings, held);
            tokio::spawn(cancellable(handler(connection), cancel));
        }))
    }

    async fn accept_loop(
        self,
        context: ListenerContext,
        spawn: impl Fn(TcpStream, SocketAddr, ListenerContext, Held) + Send + 'static,
    ) {
        let local = self.tcp.local_addr().ok();
        let mut stop = context.shutdown.clone();
        loop {
            let accepted = match race(stop.started(), self.tcp.accept()).await {
                Either::Left(()) => break,
                Either::Right(accepted) => accepted,
            };
            let (stream, peer) = match accepted {
                Ok(accepted) => accepted,
                Err(e) => {
                    // Out of descriptors and the like: wait a little instead of spinning.
                    tracing::warn!(listener = ?local, error = %e, "accepting a connection failed");
                    tokio::time::sleep(ACCEPT_BACKOFF).await;
                    continue;
                }
            };
            let ticket = match context.admission.admit(peer.ip(), Instant::now()) {
                Ok(ticket) => ticket,
                Err(refusal) => {
                    tracing::debug!(%peer, ?refusal, "connection refused");
                    continue;
                }
            };
            let _ = stream.set_nodelay(true);
            let held = Held {
                _task: context.shutdown.track(),
                _ticket: ticket,
            };
            tracing::debug!(%peer, listener = ?local, "connection accepted");
            spawn(stream, peer, context.clone(), held);
        }
        tracing::debug!(listener = ?local, "listener stopped");
    }
}

/// Runs a connection's handler until it ends or the shutdown cancels it; cancelling drops the handler, and with it
/// the connection and whatever the handler holds.
async fn cancellable(handler: impl Future<Output = ()>, mut shutdown: ShutdownSignal) {
    if let Either::Right(()) = race(handler, shutdown.cancelled()).await {
        tracing::debug!("connection cancelled by the shutdown");
    }
}

/// How long the accept loop waits after the operating system refused an accept.
const ACCEPT_BACKOFF: Duration = Duration::from_millis(100);

/// Splits the socket and starts the writer task of its output queue.
fn start(
    stream: TcpStream,
    peer: SocketAddr,
    settings: &ConnectionSettings,
) -> (Outbox, tokio::net::tcp::OwnedReadHalf) {
    let (reader, writer) = stream.into_split();
    let outbox = Outbox::new(settings.output_limit, peer);
    tokio::spawn(outbox.clone().write_to(writer, settings.write_timeout));
    (outbox, reader)
}

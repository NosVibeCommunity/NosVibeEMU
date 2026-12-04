//! The login port: one packet (`NoS0575` or `NoS0577`), one answer (`NsTeST` or `failc`), then the connection closes.
//!
//! The checks run in the reference server's order, each refusal with its code; `docs/spec/connection/login.md` lists
//! them with their sources.

use crate::config::LobbyConfig;
use crate::lobby::Shared;
use crate::random;
use crate::rules;
use crate::sessions::{IssueError, LoginMethod, SignedIn};
use ids::{AccountId, ServerId};
use net::{LoginConnection, RecvError};
use packets::login::{
    ChannelEntry, ChannelList, ChannelLocation, CharacterCounts, LauncherLogin, LoginRefusal, LoginRefused,
    PasswordLogin, SERVER_LIST_UNKNOWN, ServerList,
};
use persistence::{Account, AccountStatus, ClientPasswordDigest, LauncherCodeDigest, LoginName, Role, Timestamp};
use proto::channel::SessionKey;
use proto::{Blank, Packet, Reader, Region, Rest, decode_line};
use std::borrow::Cow;
use std::net::IpAddr;
use std::sync::Arc;
use tokio::time::Instant;

/// The server's number in the server list: one server per process.
const SERVER: ServerId = ServerId::new(1);

/// The highest load the server list shows (a full channel).
const FULL_LOAD: usize = 20;

/// [`FULL_LOAD`] as the server list writes it.
const FULL_LOAD_WIRE: u8 = 20;

/// The session key with the most digits.
const LARGEST_KEY: SessionKey = match SessionKey::new(SessionKey::MAX) {
    Some(key) => key,
    None => panic!("the largest session key is valid"),
};

/// A login that succeeded: what the server list needs.
struct Granted {
    login: LoginName,
    key: SessionKey,
    region: Region,
    counts: CharacterCounts,
}

/// Why a login gets no server list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Denied {
    /// Refused with this code.
    Refused(LoginRefusal),
    /// The deadline passed before a session was issued: no answer, the connection just closes.
    TimedOut,
}

impl From<LoginRefusal> for Denied {
    fn from(reason: LoginRefusal) -> Self {
        Self::Refused(reason)
    }
}

/// Serves one login connection.
pub(crate) async fn serve(shared: Arc<Shared>, mut connection: LoginConnection) {
    // The whole sign-in runs within its time from the accept: the packet, the storage, the password check (which may
    // wait for one of the hashing slots), the answer. A sign-in still running then is dropped where it waits, so stale
    // ones neither hold a connection's place nor delay the players behind them in the hashing queue.
    let deadline = connection
        .accepted_at()
        .checked_add(shared.config.timeouts.login)
        .unwrap_or_else(crate::channel::far_future);
    let peer = connection.peer();
    let line = match connection.recv(deadline).await {
        // One short line per connection: copied so the connection is free to answer.
        Ok(line) => line.to_owned(),
        Err(RecvError::Shutdown) => return,
        Err(RecvError::Closed) => {
            tracing::debug!(%peer, "login connection closed by the client before its packet");
            return;
        }
        Err(error) => {
            tracing::debug!(%peer, ?error, "login connection ended before its packet");
            return;
        }
    };
    tracing::debug!(%peer, line = %Redacted(&line), "login packet");
    let answer = tokio::time::timeout_at(deadline, answer(&shared, &mut connection, peer.ip(), &line, deadline)).await;
    match answer {
        Ok(Ok(())) => {}
        Ok(Err(_)) => return,
        Err(_) => {
            tracing::debug!(%peer, "login refused: no answer before the deadline");
            return;
        }
    }
    // Bounded by the write timeout.
    connection.finish().await;
}

/// A login line for the log, its secret replaced: the password hash of `NoS0575`, the launcher code of `NoS0577`; of any
/// other line only the header is shown.
struct Redacted<'a>(&'a str);

impl std::fmt::Display for Redacted<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The fields as the sign-in reads them (runs of spaces are one separator), so the field hidden is the one
        // the sign-in takes for the secret.
        let mut reader = Reader::line(self.0);
        let mut fields = std::iter::from_fn(|| reader.next_token());
        let header = fields.next().unwrap_or_default();
        let secret = match header {
            "NoS0575" => 2,
            "NoS0577" => 0,
            _ => return write!(f, "{header} (not a login packet, {} bytes)", self.0.len()),
        };
        f.write_str(header)?;
        for (i, field) in fields.enumerate() {
            let shown = if i == secret { "<hidden>" } else { field };
            write!(f, " {shown}")?;
        }
        Ok(())
    }
}

/// Signs in with `line` and queues the answer; `Err` when the output is closed.
async fn answer(
    shared: &Shared,
    connection: &mut LoginConnection,
    ip: IpAddr,
    line: &str,
    deadline: Instant,
) -> Result<(), net::Closed> {
    let peer = connection.peer();
    match sign_in(shared, ip, line, deadline).await {
        Some(Ok(granted)) => {
            let entries = channel_entries(shared);
            connection.send(&ServerList {
                blank: Blank,
                region: granted.region,
                account: granted.login.as_str(),
                unknown: SERVER_LIST_UNKNOWN,
                character_counts: granted.counts,
                session_key: granted.key,
                channels: ChannelList(Cow::Owned(entries)),
            })
        }
        Some(Err(Denied::Refused(reason))) => {
            tracing::debug!(%peer, ?reason, "login refused");
            connection.send(&LoginRefused { reason })
        }
        Some(Err(Denied::TimedOut)) => {
            tracing::debug!(%peer, "login refused: no answer before the deadline");
            Ok(())
        }
        None => {
            tracing::debug!(%peer, "login connection sent no login packet");
            Ok(())
        }
    }
}

/// The client's receive buffer, in bytes: the login's answer must fit it whole (client notes: the network core's
/// receive buffer of `0x2000` bytes, which the login reader decrypts and splits in one go).
pub const CLIENT_RECEIVE_BUFFER: usize = 0x2000;

/// The server list of a configuration would not reach the client: every login would end without an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerListTooLong {
    /// The bytes the longest server list takes on the wire.
    pub bytes: usize,
    /// The most bytes that reach the client.
    pub limit: usize,
}

impl std::fmt::Display for ServerListTooLong {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the server list takes up to {} bytes, more than the {} that reach the client",
            self.bytes, self.limit
        )
    }
}

impl std::error::Error for ServerListTooLong {}

/// The most bytes the server list (`NsTeST`) of `config` takes on the wire: every channel with its public address,
/// its server name and the widest values a login can bring (the longest account name and session key, a full load,
/// a five-digit port, the launcher login's longer block), in the client's single-byte codepage, with its line end.
#[must_use]
pub fn largest_server_list(config: &LobbyConfig) -> usize {
    let server_name = config.server_name.replace(' ', "^");
    let account = "N".repeat(LoginName::MAX_LEN);
    let addresses: Vec<String> = config
        .channels
        .iter()
        .map(|channel| channel.public_address.to_string())
        .collect();
    let entries = config
        .channels
        .iter()
        .zip(&addresses)
        .map(|(channel, address)| ChannelEntry {
            address,
            port: u16::MAX,
            load: FULL_LOAD_WIRE,
            location: ChannelLocation {
                server: SERVER,
                channel: channel.id,
                server_name: Rest(&server_name),
            },
        })
        .collect();
    let list = ServerList {
        blank: Blank,
        region: Region::English,
        account: &account,
        unknown: SERVER_LIST_UNKNOWN,
        character_counts: CharacterCounts::LauncherLogin,
        session_key: LARGEST_KEY,
        channels: ChannelList(Cow::Owned(entries)),
    };
    let mut text = String::new();
    proto::encode_into(&list, &mut text);
    let mut bytes = Vec::new();
    Region::English.codepage().encode_into(&text, &mut bytes);
    // The line end; the login cipher maps every byte to one.
    bytes.len() + 1
}

/// Whether the server list of `config` reaches the client: it must fit the client's receive buffer and the login
/// connection's output limit. Checked when the server starts.
///
/// # Errors
/// [`ServerListTooLong`] when it does not.
pub fn check_server_list(config: &LobbyConfig) -> Result<(), ServerListTooLong> {
    let limit = CLIENT_RECEIVE_BUFFER.min(config.limits.connection.output_limit);
    let bytes = largest_server_list(config);
    if bytes > limit {
        return Err(ServerListTooLong { bytes, limit });
    }
    Ok(())
}

/// The channels as the server list shows them.
fn channel_entries(shared: &Shared) -> Vec<ChannelEntry<'_>> {
    shared
        .channels
        .iter()
        .map(|channel| {
            let sessions = shared.sessions.on_channel(channel.config.id);
            let load = sessions.saturating_mul(FULL_LOAD) / channel.config.capacity.max(1);
            ChannelEntry {
                address: &channel.address,
                port: channel.port,
                load: u8::try_from(load.min(FULL_LOAD)).unwrap_or(u8::MAX),
                location: ChannelLocation {
                    server: SERVER,
                    channel: channel.config.id,
                    server_name: Rest(&shared.server_name),
                },
            }
        })
        .collect()
}

/// Runs the login packet in `line`: `None` when it is no login packet (the connection just closes). No session is
/// issued once `deadline` has passed.
async fn sign_in(shared: &Shared, ip: IpAddr, line: &str, deadline: Instant) -> Option<Result<Granted, Denied>> {
    let header = Reader::line(line).token().ok()?;
    if header == PasswordLogin::HEADER {
        let packet = decode_line::<PasswordLogin<'_>>(line).ok()?;
        Some(password_login(shared, ip, &packet, deadline).await)
    } else if header == LauncherLogin::HEADER {
        let packet = decode_line::<LauncherLogin<'_>>(line).ok()?;
        Some(launcher_login(shared, ip, &packet, deadline).await)
    } else {
        None
    }
}

/// `NoS0575`: account name and password.
async fn password_login(
    shared: &Shared,
    ip: IpAddr,
    packet: &PasswordLogin<'_>,
    deadline: Instant,
) -> Result<Granted, Denied> {
    if !shared.login_attempts.allow(ip, std::time::Instant::now()) {
        return Err(LoginRefusal::CantConnect.into());
    }
    // No version check: the reference server never reads the password login's client data (login spec §4).
    let digest = ClientPasswordDigest::from_hex(packet.password_hash).map_err(|_| LoginRefusal::WrongCredentials)?;
    let account = match LoginName::new(packet.name) {
        Ok(login) => shared.repos.accounts.find_by_login(&login).await.map_err(database)?,
        Err(_) => None,
    };
    let Some(account) = account else {
        // As long as a wrong password, so the answer does not tell which names exist.
        shared.hasher.verify_unknown(&digest).await.map_err(credential)?;
        return Err(LoginRefusal::WrongCredentials.into());
    };
    if !shared
        .hasher
        .verify(&account.credential, &digest)
        .await
        .map_err(credential)?
    {
        return Err(LoginRefusal::WrongCredentials.into());
    }
    // The reference server creates the session here, before the ban check: a second login is refused first.
    not_online(shared, account.id, deadline).await?;
    may_sign_in(shared, &account).await?;
    grant(
        shared,
        account,
        LoginMethod::Password,
        Region::English,
        CharacterCounts::PasswordLogin,
        deadline,
    )
}

/// `NoS0577`: a code from the launcher.
async fn launcher_login(
    shared: &Shared,
    ip: IpAddr,
    packet: &LauncherLogin<'_>,
    deadline: Instant,
) -> Result<Granted, Denied> {
    if !shared.login_attempts.allow(ip, std::time::Instant::now()) {
        return Err(LoginRefusal::CantConnect.into());
    }
    let (region, version) = packet.region_and_version();
    let version = Some(version).filter(|v| !v.is_empty());
    if !rules::version_accepted(shared.config.client_version.as_deref(), version) {
        return Err(LoginRefusal::OldClient.into());
    }
    let mut buffer = [0; rules::MAX_LAUNCHER_CODE];
    let code = rules::decode_launcher_code(packet.token_hex, &mut buffer).ok_or(LoginRefusal::CantConnect)?;
    let now = Timestamp::now();
    let accepted_until = now.saturating_add(shared.config.launcher_code_acceptance);
    let account = shared
        .repos
        .accounts
        .redeem_launcher_token(&LauncherCodeDigest::of(code), now, accepted_until)
        .await
        .map_err(database)?
        .ok_or(LoginRefusal::CantConnect)?;
    let account = find_account(shared, account).await?;
    may_sign_in(shared, &account).await?;
    // The reference server creates the launcher login's session after its maintenance check.
    not_online(shared, account.id, deadline).await?;
    let region = region.unwrap_or(Region::English);
    grant(
        shared,
        account,
        LoginMethod::Launcher,
        region,
        CharacterCounts::LauncherLogin,
        deadline,
    )
}

async fn find_account(shared: &Shared, id: AccountId) -> Result<Account, LoginRefusal> {
    shared
        .repos
        .accounts
        .find_by_id(id)
        .await
        .map_err(database)?
        .ok_or(LoginRefusal::CantConnect)
}

/// Refuses an account that is on a channel or moving to another, after waiting for a session of it that is still
/// leaving (the world saving its character, decision D22) until the wait for the world ends, at most until `deadline`.
async fn not_online(shared: &Shared, account: AccountId, deadline: Instant) -> Result<(), Denied> {
    if !shared.sessions.settled(account, deadline).await {
        return Err(Denied::TimedOut);
    }
    if shared.sessions.is_online(account, Instant::now()) {
        return Err(LoginRefusal::AlreadyConnected.into());
    }
    Ok(())
}

/// The checks after the credentials: ban, account status, maintenance.
async fn may_sign_in(shared: &Shared, account: &Account) -> Result<(), LoginRefusal> {
    let ban = shared
        .repos
        .accounts
        .active_ban(account.id, Timestamp::now())
        .await
        .map_err(database)?;
    if ban.is_some() {
        return Err(LoginRefusal::Banned);
    }
    if account.status != AccountStatus::Active {
        return Err(LoginRefusal::CantConnect);
    }
    if shared.in_maintenance() && account.role < Role::TrialGameMaster {
        return Err(LoginRefusal::Maintenance);
    }
    Ok(())
}

/// Starts the session and answers with the server list, unless `deadline` has passed: the timeout around the
/// sign-in only drops it at its next wait, and nothing waits from here on.
fn grant(
    shared: &Shared,
    account: Account,
    method: LoginMethod,
    region: Region,
    counts: CharacterCounts,
    deadline: Instant,
) -> Result<Granted, Denied> {
    if shared.channels.is_empty() {
        return Err(LoginRefusal::Maintenance.into());
    }
    if Instant::now() >= deadline {
        return Err(Denied::TimedOut);
    }
    let signed_in = SignedIn {
        account: account.id,
        login: account.login.clone(),
        method,
        region,
        expires: Instant::now()
            .checked_add(shared.config.session_key_lifetime)
            .unwrap_or_else(crate::channel::far_future),
    };
    // A drawn key already in use (one chance in two billion per session) is drawn again.
    let mut attempts = 0;
    let key = loop {
        let key = random::session_key().map_err(|error| {
            tracing::error!(%error, "login: no session key");
            LoginRefusal::UnhandledError
        })?;
        match shared.sessions.issue(signed_in.clone(), key, Instant::now()) {
            Ok(ticket) => break ticket.key(),
            Err(IssueError::AlreadyConnected) => return Err(LoginRefusal::AlreadyConnected.into()),
            Err(IssueError::KeyInUse) if attempts < 8 => attempts += 1,
            Err(IssueError::KeyInUse) => return Err(LoginRefusal::UnhandledError.into()),
        }
    };
    tracing::info!(account = %account.id, ?method, "signed in");
    Ok(Granted {
        login: account.login,
        key,
        region,
        counts,
    })
}

fn database(error: persistence::RepoError) -> LoginRefusal {
    tracing::error!(%error, "login: storage failed");
    LoginRefusal::UnhandledError
}

fn credential(error: persistence::CredentialError) -> LoginRefusal {
    tracing::error!(%error, "login: credential check failed");
    LoginRefusal::UnhandledError
}

#[cfg(test)]
mod tests {
    use super::Redacted;

    #[test]
    fn a_logged_login_line_hides_its_secret() {
        assert_eq!(
            Redacted("NoS0575 4031 admin 3a9f NONE 0039b8 0 0.9.3.3207 0 c0ff").to_string(),
            "NoS0575 4031 admin <hidden> NONE 0039b8 0 0.9.3.3207 0 c0ff"
        );
        assert_eq!(
            Redacted("NoS0577 61626364 NONE 1f").to_string(),
            "NoS0577 <hidden> NONE 1f"
        );
        assert_eq!(
            Redacted("hello secret").to_string(),
            "hello (not a login packet, 12 bytes)"
        );
    }

    /// The fields as the sign-in reads them: a run of spaces is one separator and leading ones are skipped, so the
    /// hidden field is the secret the sign-in takes.
    #[test]
    fn a_logged_login_line_with_extra_spaces_hides_its_secret() {
        assert_eq!(
            Redacted("  NoS0575  4031   admin 3a9f NONE").to_string(),
            "NoS0575 4031 admin <hidden> NONE"
        );
        assert_eq!(Redacted("NoS0577  61626364 NONE").to_string(), "NoS0577 <hidden> NONE");
    }
}

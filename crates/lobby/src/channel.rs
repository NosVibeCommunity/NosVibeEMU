//! A channel connection: the handshake (or the cross-channel handshake of a channel move), the character screen, the
//! hand-over, then the forwarding of every packet line to the world.
//!
//! `docs/spec/connection/sessions.md` describes the handshake and `docs/spec/characters/selection.md` the screen, each
//! rule with its source. Refusals the reference server answers by closing the connection close it here too; the
//! screen's refusals answer an `info` dialog or nothing, as there.

use crate::inbound::InboundError;
use crate::lobby::Shared;
use crate::rules;
use crate::sessions::{ChannelMove, ClaimError, LoginMethod, Session, SessionGuard, SessionState};
use crate::world::{WorldEntry, WorldLink};
use ids::{AccountId, ChannelId, CharacterSlot, EquipSlot, ItemVnum};
use net::{ChannelConnection, Closed, RecvError, WhenFull};
use packets::character_screen::{
    CharacterListEnd, CharacterListEntry, CharacterListEquipment, CharacterListMates, CharacterListStart,
    CharacterSelected, CreateCharacter, CreateMartialArtist, DeleteCharacter, GameStart, SelectCharacter,
};
use packets::handshake::LAUNCHER_PASSWORD;
use packets::login::{LoginRefusal, LoginRefused};
use packets::ui::Info;
use persistence::{
    Account, AccountStatus, Character, ClientPasswordDigest, CreateCharacterError, ItemPlace, NewCharacter, Role,
    StartingValues, Timestamp,
};
use proto::channel::SessionKey;
use proto::{Nullable, Packet, Reader, Rest};
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

/// Why a channel connection ended, for the log.
#[derive(Debug)]
enum Ended {
    /// Reading ended (the peer left, a timeout, the shutdown, a broken packet).
    Recv(RecvError),
    /// The output queue is closed.
    Output,
    /// The handshake or the screen refused, as the reference server does, by closing.
    Refused(&'static str),
    /// Storage failed where the reference server has no answer but closing.
    Storage,
    /// Storage or a password check did not answer within the screen's deadline (the idle timeout).
    StorageTimedOut(&'static str),
    /// The client filled its inbound queue: it sends faster than the world reads.
    Flooded,
    /// The world closed the session's inbound queue.
    WorldClosed,
}

impl std::fmt::Display for Ended {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Recv(error) => write!(f, "{error:?}"),
            Self::Output => f.write_str("output closed"),
            Self::Refused(why) => f.write_str(why),
            Self::Storage => f.write_str("storage failed"),
            Self::StorageTimedOut(what) => write!(f, "{what} did not answer in time"),
            Self::Flooded => f.write_str("inbound queue full"),
            Self::WorldClosed => f.write_str("the world closed the session"),
        }
    }
}

impl From<RecvError> for Ended {
    fn from(error: RecvError) -> Self {
        Self::Recv(error)
    }
}

impl From<Closed> for Ended {
    fn from(_: Closed) -> Self {
        Self::Output
    }
}

impl From<InboundError> for Ended {
    fn from(error: InboundError) -> Self {
        match error {
            InboundError::Flooded => Self::Flooded,
            InboundError::Closed => Self::WorldClosed,
        }
    }
}

/// Serves one channel connection, from the handshake to its end.
pub(crate) async fn serve(shared: Arc<Shared>, channel: ChannelId, mut connection: ChannelConnection) {
    let peer = connection.peer();
    // The whole handshake, authentication included, runs within its time from the accept.
    let deadline = connection
        .accepted_at()
        .checked_add(shared.config.timeouts.handshake)
        .unwrap_or_else(far_future);
    let handshake = tokio::time::timeout_at(deadline, handshake(&shared, channel, &mut connection, deadline)).await;
    let Entered {
        claim,
        account,
        selected,
    } = match handshake {
        Ok(Ok(entered)) => entered,
        Ok(Err(ended)) => return end_handshake(connection, channel, &ended).await,
        Err(_) => return end_handshake(connection, channel, &Ended::Recv(RecvError::TimedOut)).await,
    };
    tracing::info!(%peer, %channel, account = %account.id, "on the character screen");
    // The handshake's lines (the session key, the account, the password) are behind: what follows may be logged.
    connection.log_text(packets::carries_secret);
    let mut screen = Screen {
        shared: &shared,
        claim,
        account,
        connection,
        selected,
        link: None,
    };
    let Err(ended) = screen.run().await;
    tracing::debug!(%peer, %channel, account = %screen.account.id, %ended, "channel connection ended");
    let Screen {
        connection,
        claim,
        link,
        ..
    } = screen;
    // The inbound queue is sealed before the world hears of the end, so it drains the last lines first; then the world
    // hears of the end and the session goes, before the last output is flushed.
    drop(link);
    drop(claim);
    connection.finish().await;
}

async fn end_handshake(connection: ChannelConnection, channel: ChannelId, ended: &Ended) {
    tracing::debug!(peer = %connection.peer(), %channel, %ended, "handshake ended");
    connection.finish().await;
}

/// A deadline that never comes, for a timeout too large to add to the clock (the configuration bounds them).
pub(crate) fn far_future() -> Instant {
    Instant::now() + Duration::from_secs(86_400 * 365)
}

/// A session this connection claimed on its channel: the guard that ends it, and the client's region.
struct Claim<'s> {
    guard: SessionGuard<'s>,
    region: proto::Region,
}

/// What a handshake ends with: the session claimed, its account, and, after a channel move, the character already
/// selected (the client answers its `OK` with `game_start`).
struct Entered<'s> {
    claim: Claim<'s>,
    account: Account,
    selected: Option<Character>,
}

/// The handshake lines; claims the session on this channel, unless `deadline` has passed.
async fn handshake<'s>(
    shared: &'s Shared,
    channel: ChannelId,
    connection: &mut ChannelConnection,
    deadline: Instant,
) -> Result<Entered<'s>, Ended> {
    let key = {
        let packet = next(connection, deadline).await?;
        session_key(&packet).ok_or(Ended::Refused("no session key"))?
    };
    connection.set_session_key(key);
    let now = Instant::now();
    let session = shared
        .sessions
        .pending(key, now)
        .or_else(|| shared.sessions.moving(key, now))
        .ok_or(Ended::Refused("unknown session key"))?;
    connection.set_region(session.region);

    {
        let packet = next_line(connection, deadline).await?;
        if let Some(line) = CrossChannelLine::parse(&packet) {
            return cross_channel(shared, channel, connection, deadline, &session, &line).await;
        }
        if !matches!(session.state, SessionState::Issued { .. }) {
            return Err(Ended::Refused("a moving session without a cross-channel line"));
        }
        let name = first_word(&packet).ok_or(Ended::Refused("no account line"))?;
        if name != session.login.as_str() {
            return Err(Ended::Refused("account does not match the session"));
        }
    }

    let account = find_account(shared, session.account).await?;
    {
        let packet = next_line(connection, deadline).await?;
        let password = first_word(&packet).ok_or(Ended::Refused("no password line"))?;
        check_password(shared, connection, &session, &account, password).await?;
    }

    if shared.in_maintenance() && account.role < Role::TrialGameMaster {
        return Err(Ended::Refused("maintenance"));
    }
    if account.status != AccountStatus::Active {
        return Err(Ended::Refused("account not active"));
    }
    let banned = shared
        .repos
        .accounts
        .active_ban(account.id, Timestamp::now())
        .await
        .map_err(|error| storage("ban lookup", &error))?;
    if banned.is_some() {
        return Err(Ended::Refused("banned"));
    }
    let capacity = shared
        .channels
        .iter()
        .find(|c| c.config.id == channel)
        .map_or(0, |c| c.config.capacity);
    // The timeout around the handshake only drops it at its next wait; nothing waits from here to the claim.
    let now = Instant::now();
    if now >= deadline {
        return Err(Ended::Recv(RecvError::TimedOut));
    }
    let claimed = shared
        .sessions
        .claim(session.ticket, channel, capacity, account.role >= Role::Moderator, now)
        .map_err(|error| match error {
            ClaimError::NoSession | ClaimError::WrongChannel => Ended::Refused("session taken, replaced or expired"),
            ClaimError::ChannelFull => Ended::Refused("channel full"),
        })?;
    // Claimed on `channel` just above, so it is on a channel.
    let guard = shared
        .sessions
        .hold(&claimed, &*shared.world)
        .ok_or(Ended::Refused("session not on the channel"))?;
    // From here a ban ends the connection (`Sessions::end_account`); one written since the checks above ends it now.
    if !shared
        .sessions
        .watch(claimed.account, claimed.ticket, &connection.outbox())
    {
        return Err(Ended::Refused("the session was ended (a ban)"));
    }
    let claim = Claim {
        guard,
        region: claimed.region,
    };
    Ok(Entered {
        claim,
        account,
        selected: None,
    })
}

/// The cross-channel line that replaces the account and password lines after a channel move: `DAC <account> <slot>
/// <region>`, the region ignored (reference server: channel session, which takes a second line of at least three words
/// starting with `DAC`, `^` read as a space, as cross-server authentication; game: the client's sender writes the
/// region, `docs/spec/world/packets.md` §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CrossChannelLine<'a> {
    account: &'a str,
    /// The slot of the character to select; `None` when the word is not a slot number.
    slot: Option<CharacterSlot>,
}

impl<'a> CrossChannelLine<'a> {
    /// The line in `text` (after its packet number), if it is one.
    fn parse(text: &'a str) -> Option<Self> {
        let mut words = text.split([' ', '^']);
        if words.next()? != CROSS_CHANNEL_HEADER {
            return None;
        }
        let account = words.next()?;
        let slot = words.next()?;
        Some(Self {
            account,
            slot: slot.parse().ok().map(CharacterSlot::new),
        })
    }
}

/// The first word of the cross-channel line.
const CROSS_CHANNEL_HEADER: &str = "DAC";

/// Queues `failc` with `reason`, as the reference server's cross-server authentication answers its refusals before
/// closing, and ends the handshake.
fn refuse(connection: &mut ChannelConnection, reason: LoginRefusal, why: &'static str) -> Ended {
    // A closed output ends the connection all the same.
    let _ = connection.send(&LoginRefused { reason });
    Ended::Refused(why)
}

/// The handshake of a channel move (`docs/spec/connection/sessions.md` §3.1): the session's key (already read) and a
/// [`CrossChannelLine`] take the session the world let move to `channel`, without a password, and select its
/// character at once (`OK`). Checks in the reference server's order (cross-server authentication, then the character
/// pre-load).
async fn cross_channel<'s>(
    shared: &'s Shared,
    channel: ChannelId,
    connection: &mut ChannelConnection,
    deadline: Instant,
    session: &Session,
    line: &CrossChannelLine<'_>,
) -> Result<Entered<'s>, Ended> {
    let slot = line.slot.ok_or(Ended::Refused("cross-channel line without a slot"))?;
    // The move found with the key: the handshake waits for and claims this one only, never a later move of the session
    // (the ticket survives every move).
    let Some(granted) = session.channel_move() else {
        return Err(refuse(
            connection,
            LoginRefusal::CantConnect,
            "cross-channel line without a channel move",
        ));
    };
    if line.account != session.login.as_str() {
        return Err(refuse(
            connection,
            LoginRefusal::CantConnect,
            "cross-channel account does not match",
        ));
    }
    // The old connection may not have ended yet (the client reconnects as soon as it reads `mz`), and the world may
    // still be saving the character: the move waits for both, within the handshake's time (decision D22). The wait and
    // the queries after it read the connection meanwhile, so a client that leaves (it may reconnect again) ends them at
    // once and claims nothing: the move stays for its next try. A client that fills the receive buffer before `OK`
    // ends the handshake too: nothing more would be read, so its leaving could not be noticed (and it has no business
    // sending that much before its answer).
    let checked = connection
        .wait_for(
            deadline,
            WhenFull::End,
            move_checks(shared, granted, session.account, deadline),
        )
        .await?;
    let account = match checked {
        Ok(account) => account,
        Err(MoveRefused::Ended(ended)) => return Err(ended),
        Err(MoveRefused::Answer(reason, why)) => return Err(refuse(connection, reason, why)),
    };
    let now = Instant::now();
    if now >= deadline {
        return Err(Ended::Recv(RecvError::TimedOut));
    }
    let (claimed, moving) = shared
        .sessions
        .claim_move(granted, channel, now)
        .map_err(|error| match error {
            ClaimError::WrongChannel => Ended::Refused("the session moves to another channel"),
            ClaimError::NoSession | ClaimError::ChannelFull => Ended::Refused("no channel move waits"),
        })?;
    // From here the session ends with the connection, as after any claim.
    let guard = shared
        .sessions
        .hold(&claimed, &*shared.world)
        .ok_or(Ended::Refused("session not on the channel"))?;
    // From here a ban ends the connection (`Sessions::end_account`); one written since the checks above ends it now.
    if !shared
        .sessions
        .watch(claimed.account, claimed.ticket, &connection.outbox())
    {
        return Err(Ended::Refused("the session was ended (a ban)"));
    }
    let claim = Claim {
        guard,
        region: claimed.region,
    };
    // The session is claimed: the lookup must not outlast the client, so the connection is read meanwhile (a client
    // that leaves ends the wait, and the session with it; so does one that fills the receive buffer before `OK`),
    // within what is left of the handshake's time.
    let character = connection
        .wait_for(
            deadline,
            WhenFull::End,
            shared.repos.characters.character_in_slot(account.id, slot),
        )
        .await?
        .map_err(|error| storage("character lookup", &error))?
        .ok_or(Ended::Refused("no character in the cross-channel slot"))?;
    if character.id != moving {
        return Err(Ended::Refused("not the character that moved"));
    }
    connection.send(&CharacterSelected)?;
    Ok(Entered {
        claim,
        account,
        selected: Some(character),
    })
}

/// Why the checks of a channel move before its claim refused it.
enum MoveRefused {
    /// Closed without an answer.
    Ended(Ended),
    /// `failc` with this reason, then closed.
    Answer(LoginRefusal, &'static str),
}

/// The checks of a channel move before its claim, in the reference server's order (cross-server authentication):
/// the wait for the move to be claimable, the account, maintenance, its status, its bans. Touches only storage and the
/// registry, so the caller reads the connection meanwhile.
async fn move_checks(
    shared: &Shared,
    granted: ChannelMove,
    account: AccountId,
    deadline: Instant,
) -> Result<Account, MoveRefused> {
    if !shared.sessions.move_settled(granted, deadline).await {
        return Err(MoveRefused::Ended(Ended::Recv(RecvError::TimedOut)));
    }
    let account = match shared.repos.accounts.find_by_id(account).await {
        Ok(Some(account)) => account,
        Ok(None) => return Err(MoveRefused::Answer(LoginRefusal::UnhandledError, "account gone")),
        Err(error) => {
            storage("account lookup", &error);
            return Err(MoveRefused::Answer(
                LoginRefusal::UnhandledError,
                "account lookup failed",
            ));
        }
    };
    if shared.in_maintenance() && account.role < Role::TrialGameMaster {
        return Err(MoveRefused::Answer(LoginRefusal::Maintenance, "maintenance"));
    }
    if account.status != AccountStatus::Active {
        return Err(MoveRefused::Ended(Ended::Refused("account not active")));
    }
    match shared.repos.accounts.active_ban(account.id, Timestamp::now()).await {
        Ok(None) => Ok(account),
        Ok(Some(_)) => Err(MoveRefused::Answer(LoginRefusal::Banned, "banned")),
        Err(error) => {
            storage("ban lookup", &error);
            Err(MoveRefused::Answer(LoginRefusal::UnhandledError, "ban lookup failed"))
        }
    }
}

/// The handshake's password line: the account's password, or the launcher's placeholder after a launcher login.
async fn check_password(
    shared: &Shared,
    connection: &ChannelConnection,
    session: &Session,
    account: &Account,
    password: &str,
) -> Result<(), Ended> {
    if session.method == LoginMethod::Launcher && password == LAUNCHER_PASSWORD {
        return Ok(());
    }
    if !shared
        .login_attempts
        .allow(connection.peer().ip(), std::time::Instant::now())
    {
        return Err(Ended::Refused("too many password attempts"));
    }
    let digest = ClientPasswordDigest::from_password(password);
    match shared.hasher.verify(&account.credential, &digest).await {
        Ok(true) => Ok(()),
        Ok(false) => Err(Ended::Refused("wrong password")),
        Err(error) => {
            tracing::error!(%error, "handshake: credential check failed");
            Err(Ended::Storage)
        }
    }
}

/// The text of the next packet that is not a keep-alive: the session line. Owned: three short lines per connection,
/// and the borrow checker cannot yet return a borrowed packet from inside the loop.
async fn next(connection: &mut ChannelConnection, deadline: Instant) -> Result<String, RecvError> {
    loop {
        let packet = connection.recv(deadline).await?;
        if !packet.is_keepalive() {
            return Ok(packet.text.to_owned());
        }
    }
}

/// The text of the next packet, whatever it is: the account and password lines. The reference server takes the two
/// lines after the session line as they come, so an account or password `0` is not mistaken for a keep-alive.
async fn next_line(connection: &mut ChannelConnection, deadline: Instant) -> Result<String, RecvError> {
    Ok(connection.recv(deadline).await?.text.to_owned())
}

/// The session key of the handshake's first line: its first word, up to a `\` (reference server, channel session).
fn session_key(text: &str) -> Option<SessionKey> {
    let word = first_word(text)?;
    let number = word.split('\\').next()?;
    SessionKey::new(number.parse().ok()?)
}

/// The first word of a header-less line.
fn first_word(text: &str) -> Option<&str> {
    Reader::channel_line(text).next_token()
}

async fn find_account(shared: &Shared, id: AccountId) -> Result<Account, Ended> {
    shared
        .repos
        .accounts
        .find_by_id(id)
        .await
        .map_err(|error| storage("account lookup", &error))?
        .ok_or(Ended::Refused("account gone"))
}

fn storage(what: &'static str, error: &persistence::RepoError) -> Ended {
    tracing::error!(%error, what, "channel: storage failed");
    Ended::Storage
}

/// Reads a channel packet line as `P`; `None` when its header is not `P`'s or a field does not decode, which the
/// reference server answers by ignoring the packet.
fn decode<'a, P: Packet<'a>>(text: &'a str) -> Option<P> {
    let mut reader = Reader::channel_line(text);
    let header = reader.token().ok()?;
    if header != P::HEADER {
        return None;
    }
    P::decode_body(&mut reader).ok()
}

/// The character screen of one connection, and what follows the selection.
struct Screen<'s> {
    shared: &'s Shared,
    /// The world's link, once it took the character: every packet line goes through it. Declared before `claim` so
    /// that, dropped while a panic unwinds too, it seals the inbound queue before the claim tells the world of the end.
    link: Option<WorldLink>,
    /// The session, held until the connection ends.
    claim: Claim<'s>,
    /// The account, as read by the handshake.
    account: Account,
    connection: ChannelConnection,
    /// The character selected with `OK`, waiting for `game_start`.
    selected: Option<Character>,
}

impl Screen<'_> {
    /// Waits for `work` (`what`: a query or a password check) while still reading the connection, at most the idle
    /// timeout from now. The claim must not outlive the client: a client that leaves, the shutdown or the deadline
    /// ends the screen at once, dropping `work`, and the session with it (`docs/spec/characters/selection.md` §1).
    async fn wait<F: Future>(&mut self, what: &'static str, work: F) -> Result<F::Output, Ended> {
        let deadline = Instant::now()
            .checked_add(self.shared.config.timeouts.idle)
            .unwrap_or_else(far_future);
        // A client may send on the screen while it waits; what fills the buffer is read after the work.
        self.connection
            .wait_for(deadline, WhenFull::Pause, work)
            .await
            .map_err(|error| match error {
                RecvError::TimedOut => {
                    tracing::warn!(what, "character screen: no answer before the deadline");
                    Ended::StorageTimedOut(what)
                }
                other => Ended::Recv(other),
            })
    }

    /// Serves the screen until the connection ends; only ever returns why.
    async fn run(&mut self) -> Result<Infallible, Ended> {
        // After a channel move the handshake selected the character and answered `OK`: the client waits for nothing
        // but sends `game_start` (reference server: the character pre-load answers `OK` only); a list would send it
        // back to the character screen at its `clist_end`.
        if self.selected.is_none() {
            self.send_list().await?;
        }
        let idle = self.shared.config.timeouts.idle;
        loop {
            let deadline = Instant::now().checked_add(idle).unwrap_or_else(far_future);
            let packet = self.connection.recv(deadline).await?;
            if packet.is_keepalive() {
                // A keep-alive stays here, but a session whose world closed its queue ends at any packet: a client
                // sending only keep-alives must not stay in a world that dropped it.
                if self.link.as_ref().is_some_and(WorldLink::is_closed) {
                    return Err(Ended::WorldClosed);
                }
                continue;
            }
            if let Some(link) = &self.link {
                // Copied once, into the world's buffer; a warm session allocates nothing here.
                link.forward(packet.text)?;
                continue;
            }
            // The packet borrows the connection; the handlers need it to answer, so they get an owned copy of the
            // line. One short line per screen action, never on the world's path.
            let text = packet.text.to_owned();
            let header = Reader::channel_line(&text).next_token().unwrap_or("");
            let choosing = self.selected.is_none();
            if header == CreateCharacter::HEADER && choosing {
                if let Some(packet) = decode::<CreateCharacter<'_>>(&text) {
                    self.create(packet).await?;
                }
            } else if header == CreateMartialArtist::HEADER && choosing {
                if let Some(packet) = decode::<CreateMartialArtist<'_>>(&text) {
                    self.create_martial_artist(packet).await?;
                }
            } else if header == DeleteCharacter::HEADER && choosing {
                if let Some(packet) = decode::<DeleteCharacter<'_>>(&text) {
                    self.delete(packet).await?;
                }
            } else if header == SelectCharacter::HEADER {
                if let Some(packet) = decode::<SelectCharacter>(&text) {
                    self.select(packet).await?;
                }
            } else if header == GameStart::HEADER {
                if decode::<GameStart>(&text).is_some() {
                    self.start()?;
                }
            } else {
                tracing::trace!(header, "ignored on the character screen");
            }
        }
    }

    /// `clist_start`, a `clist` per character, `clist_end`.
    async fn send_list(&mut self) -> Result<(), Ended> {
        let characters = self.characters().await?;
        self.connection.send(&CharacterListStart { unknown: 0 })?;
        for character in &characters {
            self.connection.send(&list_entry(character))?;
        }
        self.connection.send(&CharacterListEnd)?;
        Ok(())
    }

    fn info(&mut self, message: &str) -> Result<(), Ended> {
        self.connection.send(&Info { message: Rest(message) })?;
        Ok(())
    }

    /// `Char_NEW`.
    async fn create(&mut self, packet: CreateCharacter<'_>) -> Result<(), Ended> {
        let characters = self.characters().await?;
        if characters.iter().any(|c| c.slot == packet.slot) || !rules::slot_exists(packet.slot) {
            return Ok(());
        }
        let request = Creation {
            name: packet.name,
            slot: packet.slot,
            appearance: (packet.gender, packet.hair_style, packet.hair_color),
        };
        let role = self.account.role;
        if !rules::name_length_allowed(request.name, role) {
            return self.info(&self.shared.config.texts.invalid_name);
        }
        if !rules::appearance_allowed(packet.hair_style, packet.hair_color) {
            return Ok(());
        }
        let Some(name) = rules::new_name(request.name) else {
            return self.info(&self.shared.config.texts.invalid_name);
        };
        if let Some(text) = self.cooldown_text() {
            return self.info(&text);
        }
        let mut start = self.shared.config.starting.adventurer.clone();
        let hold = match self.shared.world.starting_items(start.class) {
            Ok(starting) => {
                start.items = starting.items;
                start.stats.extra.skills = starting.skills;
                starting.hold
            }
            Err(reason) => return self.unplaceable(start.class, reason),
        };
        self.store(request, name, &start, hold).await
    }

    /// `Char_NEW_JOB`: a martial artist, whichever class button the client says was pressed (which class each button
    /// stands for is an open question, `docs/spec/connection/packets.md` §6).
    async fn create_martial_artist(&mut self, packet: CreateMartialArtist<'_>) -> Result<(), Ended> {
        let characters = self.characters().await?;
        if characters.iter().any(|c| c.slot == packet.slot)
            || !rules::martial_artist_allowed(&characters)
            || !rules::slot_exists(packet.slot)
        {
            return Ok(());
        }
        if let Some(text) = self.cooldown_text() {
            return self.info(&text);
        }
        let role = self.account.role;
        if !rules::name_length_allowed(packet.name, role) {
            return self.info(&self.shared.config.texts.invalid_name);
        }
        if !rules::appearance_allowed(packet.hair_style, packet.hair_color) {
            return Ok(());
        }
        let Some(name) = rules::new_name(packet.name) else {
            return self.info(&self.shared.config.texts.invalid_name);
        };
        let request = Creation {
            name: packet.name,
            slot: packet.slot,
            appearance: (packet.gender, packet.hair_style, packet.hair_color),
        };
        let mut start = self.shared.config.starting.martial_artist.clone();
        let hold = match self.shared.world.starting_items(start.class) {
            Ok(starting) => {
                start.items = starting.items;
                start.stats.extra.skills = starting.skills;
                starting.hold
            }
            Err(reason) => return self.unplaceable(start.class, reason),
        };
        self.store(request, name, &start, hold).await
    }

    /// The end of both creations: the forbidden words, then the store (which settles a taken name, also against a
    /// creation at the same moment), then the new list.
    ///
    /// The world's `hold` on the starting items lasts until the store committed or rolled back (PR #12 P3), so a
    /// content change removing one of their definitions, which waits for it, counts the stored character. The store
    /// runs in a task of its own that owns the hold and drops it once the write ended: the connection only awaits its
    /// result, so a client that leaves (or a deadline) mid-write drops neither the write nor the hold while the
    /// database may still commit (Q2). The hold is let go before the new list is read.
    async fn store(
        &mut self,
        request: Creation<'_>,
        name: persistence::CharacterName,
        start: &StartingValues,
        hold: Option<Box<dyn Send>>,
    ) -> Result<(), Ended> {
        let account = &self.account;
        if let Some(word) = rules::forbidden_word(request.name, account.role, &self.shared.config.forbidden_names) {
            let text = self.shared.config.texts.forbidden(word);
            return self.info(&text);
        }
        let account_id = account.id;
        let new = NewCharacter::new(account_id, request.slot, name, request.appearance, start);
        let shared = self.shared;
        // The cooldown starts before the insert: if the answer is lost (the client leaves, the deadline passes) the
        // character may still have been stored, and the cooldown must hold then too. Only a certain refusal drops it.
        shared.start_creation_cooldown(account_id, Instant::now());
        let characters = Arc::clone(&shared.repos.characters);
        let write = tokio::spawn(async move {
            let stored = characters.create_character(new).await;
            drop(hold);
            stored
        });
        let stored = match self.wait("character creation", write).await? {
            Ok(stored) => stored,
            // The write's task panicked or the runtime stops: whether it committed is unknown, so the cooldown stays,
            // as for a failed store.
            Err(error) => {
                tracing::error!(%error, "character creation failed: its write ended without an answer");
                return self.info(&self.shared.config.texts.name_taken);
            }
        };
        match stored {
            Ok(character) => {
                tracing::info!(account = %account_id, character = %character.id, "character created");
                self.send_list().await
            }
            // Another creation took the slot first: nothing, as for a taken slot.
            Err(CreateCharacterError::SlotTaken) => {
                shared.cancel_creation_cooldown(account_id);
                Ok(())
            }
            Err(CreateCharacterError::NameTaken) => {
                shared.cancel_creation_cooldown(account_id);
                self.info(&self.shared.config.texts.name_taken)
            }
            Err(CreateCharacterError::Repo(error)) => {
                // Whether the insert committed is unknown, so the cooldown stays. The reference server shows the
                // taken-name dialog when storing fails.
                tracing::error!(%error, "character creation failed");
                self.info(&self.shared.config.texts.name_taken)
            }
        }
    }

    /// The starting items of a class cannot be placed (the content's checks refuse such a version: a bug): the
    /// creation is refused, as when storing fails (the reference server shows the taken-name dialog then), and logged
    /// as an error, never made without its items (council P4B, Y10).
    fn unplaceable(&mut self, class: ids::Class, reason: &'static str) -> Result<(), Ended> {
        tracing::error!(
            ?class,
            reason,
            "the starting items cannot be placed: the creation is refused"
        );
        self.info(&self.shared.config.texts.name_taken)
    }

    /// The cooldown dialog's text, while the account's cooldown runs.
    fn cooldown_text(&self) -> Option<String> {
        let left = self.shared.creation_cooldown(self.account.id, Instant::now())?;
        let minutes = rules::cooldown_minutes(left)?;
        Some(self.shared.config.texts.cooldown(minutes))
    }

    async fn characters(&mut self) -> Result<Vec<Character>, Ended> {
        let shared = self.shared;
        self.wait(
            "character list",
            shared.repos.characters.list_characters(self.account.id),
        )
        .await?
        .map_err(|error| storage("character list", &error))
    }

    /// `Char_DEL`.
    async fn delete(&mut self, packet: DeleteCharacter<'_>) -> Result<(), Ended> {
        if !self
            .shared
            .login_attempts
            .allow(self.connection.peer().ip(), std::time::Instant::now())
        {
            return Err(Ended::Refused("too many password attempts"));
        }
        let shared = self.shared;
        let account = self
            .wait("account lookup", find_account(shared, self.account.id))
            .await??;
        let digest = ClientPasswordDigest::from_password(packet.password);
        match self
            .wait("password check", shared.hasher.verify(&account.credential, &digest))
            .await?
        {
            Ok(true) => {}
            Ok(false) => return self.info(&self.shared.config.texts.wrong_password),
            Err(error) => {
                tracing::error!(%error, "deletion: credential check failed");
                return self.info(&self.shared.config.texts.deletion_failed);
            }
        }
        if !rules::slot_exists(packet.slot) {
            return self.info(&self.shared.config.texts.no_character);
        }
        // A character whose saves are not settled (or still in the world) is not deleted yet: a save of it in flight
        // would never be stored, and a joint save with it would hold its partner's saves (review R1-16).
        let held = self
            .wait(
                "character lookup",
                shared.repos.characters.character_in_slot(account.id, packet.slot),
            )
            .await?;
        match held {
            Ok(Some(character)) if shared.world.is_unsettled(character.id) => {
                tracing::warn!(account = %account.id, character = %character.id,
                    "deletion refused: the character's saves are not settled");
                return self.info(&self.shared.config.texts.deletion_failed);
            }
            Ok(Some(character)) => {
                // A family's head is not deleted: the family would be left without one (R1-2).
                if self
                    .wait("family check", shared.world.is_family_head(character.id))
                    .await?
                {
                    tracing::info!(account = %account.id, character = %character.id,
                        "deletion refused: the character heads a family");
                    return self.info(&self.shared.config.texts.deletion_family_head);
                }
                // Nor a seller with listings: they would stay buyable, and their gold stranded (review R1-5).
                if self
                    .wait("bazaar check", shared.world.has_bazaar_listings(character.id))
                    .await?
                {
                    tracing::info!(account = %account.id, character = %character.id,
                        "deletion refused: the character has bazaar listings");
                    return self.info(&self.shared.config.texts.deletion_bazaar_listings);
                }
            }
            Ok(None) => {}
            Err(error) => {
                tracing::error!(%error, "deletion: character lookup failed");
                return self.info(&self.shared.config.texts.deletion_failed);
            }
        }
        let now = Timestamp::now();
        match self
            .wait(
                "character deletion",
                shared.repos.characters.delete_character(account.id, packet.slot, now),
            )
            .await?
        {
            Ok(Some(character)) => {
                tracing::info!(account = %account.id, %character, "character deleted");
                shared.world.character_deleted(character, now);
                self.send_list().await
            }
            Ok(None) => self.info(&self.shared.config.texts.no_character),
            Err(error) => {
                tracing::error!(%error, "character deletion failed");
                self.info(&self.shared.config.texts.deletion_failed)
            }
        }
    }

    /// `select`: answers `OK`; the client then sends `game_start`.
    async fn select(&mut self, packet: SelectCharacter) -> Result<(), Ended> {
        if self.selected.is_some() {
            return Err(Ended::Refused("second selection"));
        }
        if self.shared.in_maintenance() && self.account.role < Role::TrialGameMaster {
            return Err(Ended::Refused("maintenance"));
        }
        let shared = self.shared;
        // A ban written while the account sat on the character screen keeps it out of the world (council R1-1): the
        // ban also ends this connection (`Sessions::end_account`); this check covers a session claimed between the
        // handshake's check and the ban.
        let banned = self
            .wait(
                "ban lookup",
                shared.repos.accounts.active_ban(self.account.id, Timestamp::now()),
            )
            .await?
            .map_err(|error| storage("ban lookup", &error))?;
        if banned.is_some() {
            return Err(Ended::Refused("banned"));
        }
        let character = self
            .wait(
                "character lookup",
                shared.repos.characters.character_in_slot(self.account.id, packet.slot),
            )
            .await?
            .map_err(|error| storage("character lookup", &error))?
            .ok_or(Ended::Refused("no character in the selected slot"))?;
        self.connection.send(&CharacterSelected)?;
        self.selected = Some(character);
        Ok(())
    }

    /// `game_start` after `OK`: the hand-over to the world.
    fn start(&mut self) -> Result<(), Ended> {
        let Some(character) = self.selected.take() else {
            return Ok(());
        };
        let id = character.id;
        let account = &self.account;
        let claim = &mut self.claim;
        let channel = claim.guard.channel();
        if !self.shared.sessions.enter_world(account.id, claim.guard.ticket(), id) {
            return Err(Ended::Refused("session no longer on the character screen"));
        }
        let entry = WorldEntry {
            account: account.id,
            role: account.role,
            character,
            channel,
            region: claim.region,
            outbox: self.connection.outbox(),
            session: self.shared.sessions.handle(account.id, claim.guard.ticket()),
            inbound_limit: self.shared.config.limits.inbound,
        };
        // A refusal or a panic here records nothing: the world did not take the character, so it hears no exit.
        let link = self
            .shared
            .world
            .enter(entry)
            .map_err(|_| Ended::Refused("the world refused the character"))?;
        // From here the connection's end tells the world.
        claim.guard.entered_world(id, link.id());
        self.link = Some(link);
        tracing::info!(account = %account.id, character = %id, %channel, "entered the world");
        Ok(())
    }
}

/// The player's choices of a creation.
struct Creation<'a> {
    name: &'a str,
    slot: CharacterSlot,
    appearance: (ids::Gender, ids::HairStyle, ids::HairColor),
}

/// The `clist` line of a character: what it wears from its worn items (the list reads only those).
///
/// Source: reference server, its character list (the worn hat, armour, weapon skin over the main weapon, secondary
/// weapon, mask, fairy, costume and costume hat by their items; `-1` for an empty slot; a hidden hat and costume hat
/// show as `0`).
fn list_entry(character: &Character) -> CharacterListEntry<'_> {
    let worn = |slot: EquipSlot| {
        Nullable(
            character
                .items
                .iter()
                .find(|item| item.place == ItemPlace::Worn(slot))
                .map(|item| item.values.vnum),
        )
    };
    let hidden = Nullable(Some(ItemVnum::new(0)));
    let (hat, costume_hat) = if character.stats.extra.options.hide_hat() {
        (hidden, hidden)
    } else {
        (worn(EquipSlot::Hat), worn(EquipSlot::CostumeHat))
    };
    let weapon = match worn(EquipSlot::WeaponSkin) {
        Nullable(None) => worn(EquipSlot::MainWeapon),
        skin => skin,
    };
    CharacterListEntry {
        slot: character.slot,
        name: character.name.as_str(),
        unknown_2: 0,
        gender: character.gender,
        hair_style: character.hair_style,
        hair_color: character.hair_color,
        unknown_6: 0,
        class: character.class,
        level: character.stats.level,
        hero_level: character.stats.hero_level,
        equipment: CharacterListEquipment {
            hat,
            armor: worn(EquipSlot::Armor),
            weapon,
            secondary_weapon: worn(EquipSlot::SecondaryWeapon),
            mask: worn(EquipSlot::Mask),
            fairy: worn(EquipSlot::Fairy),
            costume_suit: worn(EquipSlot::CostumeSuit),
            costume_hat,
        },
        job_level: character.stats.job_level,
        act_progress_1: 1,
        act_progress_2: 1,
        mates: CharacterListMates::default(),
        hat_design: 0,
        can_rename: false,
    }
}

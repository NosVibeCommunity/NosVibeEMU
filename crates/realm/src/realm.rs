//! [`Realm`]: the deterministic realm coordinator (D153). One per server: the runtime runs it on its own thread
//! (`realm-0`), the simulator steps it after each round of the shards; both feed it the same [`RealmInbound`] messages
//! with the time, and carry out its [`RealmOutbound`] messages.

use crate::bazaar::Bazaar;
use crate::directory::Directory;
use crate::friends::{self, Decided, Relations};
use crate::msg::{
    self as realm_msg, BazaarAnswer, BazaarRequest, Listing, PROBE_FAULT, Presence, RealmAnswer, RealmFault,
    RealmInbound, RealmOp, RealmOutbound, RealmRequest, RealmWrite, Refusal, ShardIndex, Tick,
};
use crate::record::{RealmRecorder, RealmRecording};
use crate::reservations::{Reservations, Settled};
use crate::{chat, routing};
use core::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Counters of what the realm did, for metrics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RealmStats {
    /// Messages handled.
    pub messages: u64,
    /// Deliveries sent to shards.
    pub deliveries: u64,
    /// Operations reserved.
    pub reserved: u64,
    /// Operations refused (taken, failed).
    pub refused: u64,
    /// Faults contained.
    pub faults: u64,
}

/// The realm coordinator: its state and what it did (see the module documentation). Everything it does is a function
/// of its messages, their order and their times.
#[derive(Debug, Default)]
pub struct Realm {
    directory: Directory,
    relations: Relations,
    reservations: Reservations,
    bazaar: Bazaar,
    stats: RealmStats,
    now: Tick,
    recorder: Option<Box<RealmRecorder>>,
}

impl Realm {
    /// An empty realm: nobody online, nothing reserved.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A realm with the bazaar's listings as stored (the host's load at start, D167).
    #[must_use]
    pub fn with_listings(listings: impl IntoIterator<Item = Listing>) -> Self {
        Self {
            bazaar: Bazaar::of(listings),
            ..Self::default()
        }
    }

    /// The bazaar.
    #[must_use]
    pub const fn bazaar(&self) -> &Bazaar {
        &self.bazaar
    }

    /// The online directory.
    #[must_use]
    pub const fn directory(&self) -> &Directory {
        &self.directory
    }

    /// The relations it knows.
    #[must_use]
    pub const fn relations(&self) -> &Relations {
        &self.relations
    }

    /// The reservations held.
    #[must_use]
    pub const fn reservations(&self) -> &Reservations {
        &self.reservations
    }

    /// Its counters.
    #[must_use]
    pub const fn stats(&self) -> RealmStats {
        self.stats
    }

    /// The time of its last message.
    #[must_use]
    pub const fn now(&self) -> Tick {
        self.now
    }

    /// Handles one message at `now`; what the host does next, in order.
    ///
    /// A panic while it runs is contained (`docs/spec/realm/coordinator.md` §5): the reservations the message made (or
    /// the one it settled) are released, the requester of a reservation is answered [`Refusal::Failed`], and the
    /// fault is reported ([`RealmOutbound::Fault`]). The realm goes on with the next message.
    pub fn handle(&mut self, message: RealmInbound, now: Tick) -> Vec<RealmOutbound> {
        self.now = self.now.max(now);
        self.stats.messages += 1;
        if let Some(recorder) = &mut self.recorder {
            recorder.inbound(self.now, &message);
        }
        let mark = self.reservations.mark();
        let mut out = Vec::new();
        let outcome = catch_unwind(AssertUnwindSafe(|| self.step(&message, &mut out)));
        if let Err(payload) = outcome {
            out.clear();
            self.stats.faults += 1;
            let mut released = self.reservations.release_since(mark);
            let during = match &message {
                RealmInbound::Request { request, .. } => {
                    if let Some(answer) = request.refused(Refusal::Failed)
                        && let RealmInbound::Request { shard, .. } = &message
                    {
                        out.push(RealmOutbound::ToShard { shard: *shard, answer });
                    }
                    match request {
                        RealmRequest::Presence(_) => "presence",
                        RealmRequest::Broadcast { .. } => "broadcast",
                        RealmRequest::Reserve { .. } => "reserve",
                        RealmRequest::Chat(_) => "chat",
                        RealmRequest::Friends(_) => "friends",
                        RealmRequest::Bazaar(_) => "bazaar",
                    }
                }
                RealmInbound::WriteDone { op, .. } => {
                    if self.reservations.remove(*op).is_some() {
                        released.push(*op);
                    }
                    "write done"
                }
                RealmInbound::Loaded { .. } => "loaded",
                RealmInbound::LoadFailed { .. } => "load failed",
                RealmInbound::CharacterDeleted { .. } => "character deleted",
            };
            out.push(RealmOutbound::Fault(RealmFault {
                during,
                message: panic_message(payload.as_ref()),
                released,
            }));
        }
        if let Some(recorder) = &mut self.recorder {
            recorder.outbound(&out);
        }
        out
    }

    fn step(&mut self, message: &RealmInbound, out: &mut Vec<RealmOutbound>) {
        match message {
            RealmInbound::Request { shard, request } => self.request(*shard, request, out),
            RealmInbound::WriteDone { op, result } => match self.reservations.settle(*op, *result) {
                Settled::Final(reservation) => self.finalize(&reservation.op, out),
                Settled::Released(_) | Settled::Kept | Settled::Unknown => {}
            },
            RealmInbound::Loaded { character, relations } => {
                let mut answers = Vec::new();
                friends::loaded(
                    &mut self.relations,
                    &self.directory,
                    *character,
                    relations,
                    &mut answers,
                );
                self.friends_out(answers, out);
            }
            RealmInbound::LoadFailed { character } => {
                friends::load_failed(&mut self.relations, *character);
            }
            RealmInbound::CharacterDeleted { character } => {
                let mut answers = Vec::new();
                friends::character_deleted(&mut self.relations, &self.directory, *character, &mut answers);
                self.friends_out(answers, out);
            }
        }
    }

    /// Routes friends answers to their shards.
    fn friends_out(&mut self, answers: Vec<realm_msg::FriendsAnswer>, out: &mut Vec<RealmOutbound>) {
        for answer in answers {
            for (shard, answer) in friends::route(&self.directory, answer) {
                self.stats.deliveries += 1;
                out.push(RealmOutbound::ToShard { shard, answer });
            }
        }
    }

    fn request(&mut self, shard: ShardIndex, request: &RealmRequest, out: &mut Vec<RealmOutbound>) {
        match request {
            RealmRequest::Presence(presence) => self.presence(shard, presence, out),
            RealmRequest::Chat(request) => {
                for (to_shard, answer) in chat::route(&self.directory, &self.relations, request) {
                    self.stats.deliveries += 1;
                    out.push(RealmOutbound::ToShard {
                        shard: to_shard,
                        answer,
                    });
                }
            }
            RealmRequest::Friends(request) => {
                let mut decided = Decided::default();
                friends::decide(&mut self.relations, &self.directory, request, &mut decided);
                for write in decided.writes {
                    out.push(RealmOutbound::Persist(write));
                }
                self.friends_out(decided.answers, out);
            }
            RealmRequest::Bazaar(request) => {
                let answer = self.bazaar_request(request);
                self.stats.deliveries += 1;
                out.push(RealmOutbound::ToShard {
                    shard,
                    answer: RealmAnswer::Bazaar(answer),
                });
            }
            RealmRequest::Broadcast { audience, text } => {
                for (to_shard, to) in routing::resolve(&self.directory, &self.relations, audience) {
                    self.stats.deliveries += 1;
                    out.push(RealmOutbound::ToShard {
                        shard: to_shard,
                        answer: RealmAnswer::Deliver { to, text: text.clone() },
                    });
                }
            }
            RealmRequest::Reserve { character, op } => {
                if let RealmOp::Probe { key: PROBE_FAULT, .. } = op {
                    // The probe's fault on purpose, after the reservation: containment must release it.
                    let _ = self.reservations.reserve(shard, *character, op.clone(), self.now);
                    panic!("the probe's fault (key {PROBE_FAULT})");
                }
                // Only for a character in the world on the shard that asks: nobody else would save it (D156).
                let here = self.directory.get(*character).is_some_and(|entry| entry.shard == shard);
                // A bazaar operation is decided on its listing first (D167): what the player saw must still hold.
                let decided = if !here {
                    Err(Refusal::Absent)
                } else if let RealmOp::Bazaar(bazaar) = op {
                    self.bazaar
                        .decide(&self.reservations, bazaar)
                        .map(|decided| RealmOp::Bazaar(Box::new(decided)))
                } else {
                    Ok(op.clone())
                };
                let reserved = decided.and_then(|decided| {
                    self.reservations
                        .reserve(shard, *character, decided.clone(), self.now)
                        .map(|op_id| (op_id, decided))
                });
                let answer = match reserved {
                    Ok((op_id, op)) => {
                        self.stats.reserved += 1;
                        RealmAnswer::Reserved {
                            character: *character,
                            op_id,
                            op,
                        }
                    }
                    Err(why) => {
                        self.stats.refused += 1;
                        RealmAnswer::Refused {
                            character: *character,
                            kind: op.answer_kind(),
                            why,
                        }
                    }
                };
                // To the shard that asked (a reservation is only made for a character there).
                out.push(RealmOutbound::ToShard { shard, answer });
            }
        }
    }

    fn presence(&mut self, shard: ShardIndex, presence: &Presence, out: &mut Vec<RealmOutbound>) {
        match presence {
            Presence::Entered { character, profile } => {
                let first = self.directory.get(*character).is_none();
                self.directory.entered(shard, *character, (**profile).clone());
                let mut answers = Vec::new();
                friends::entered(
                    &mut self.relations,
                    &self.directory,
                    *character,
                    first,
                    out,
                    &mut answers,
                );
                self.friends_out(answers, out);
            }
            Presence::Updated { character, profile } => self.directory.updated(shard, *character, (**profile).clone()),
            Presence::MapChanged { character, map } => self.directory.map_changed(shard, *character, *map),
            Presence::Left { character } => {
                let here = self.directory.get(*character).is_some_and(|entry| entry.shard == shard);
                self.directory.left(shard, *character);
                if here {
                    let mut answers = Vec::new();
                    friends::left(&mut self.relations, &self.directory, *character, &mut answers);
                    self.friends_out(answers, out);
                }
            }
        }
    }

    /// A stored operation's effect on the realm's memory (the rows are written already, with the character's save),
    /// and what it tells: a bazaar sale's seller, wherever it is.
    fn finalize(&mut self, op: &RealmOp, out: &mut Vec<RealmOutbound>) {
        match op.write() {
            RealmWrite::None
            | RealmWrite::BazaarList(_)
            | RealmWrite::BazaarBuy { .. }
            | RealmWrite::BazaarClaim { .. }
            | RealmWrite::BazaarMod { .. } => {}
            RealmWrite::Relations(changes) => {
                for &change in changes {
                    self.relations.apply_stored(change);
                }
            }
        }
        if let RealmOp::Bazaar(bazaar) = op
            && let Some(answer) = self.bazaar.finalize(bazaar)
            && let Some(entry) = self.directory.get(answer.character())
        {
            self.stats.deliveries += 1;
            out.push(RealmOutbound::ToShard {
                shard: entry.shard,
                answer: RealmAnswer::Bazaar(answer),
            });
        }
    }

    /// A bazaar request that reserves nothing: answered to the shard that asked.
    fn bazaar_request(&self, request: &BazaarRequest) -> BazaarAnswer {
        match request {
            BazaarRequest::Search { character, now, query } => BazaarAnswer::Search {
                character: *character,
                page: query.page,
                now: *now,
                listings: self.bazaar.search(query, *now).into_boxed_slice(),
            },
            BazaarRequest::Mine {
                character,
                now,
                page,
                filter,
                page_size,
            } => BazaarAnswer::Mine {
                character: *character,
                page: *page,
                now: *now,
                listings: self
                    .bazaar
                    .mine(*character, *filter, *page, *page_size, *now)
                    .into_boxed_slice(),
            },
            BazaarRequest::Quote {
                character,
                listing,
                price,
            } => BazaarAnswer::Quote {
                character: *character,
                price: *price,
                listing: self
                    .bazaar
                    .get(*listing)
                    .filter(|found| found.seller == *character)
                    .map(|found| Box::new(found.clone())),
            },
        }
    }

    /// Starts recording the realm's inbox from its state now (`docs/spec/toolkit/recorder.md`, format 14's realm
    /// part); a recording that runs is replaced.
    pub fn start_recording(&mut self) {
        self.recorder = Some(Box::new(RealmRecorder::new(self)));
    }

    /// Ends the recording that runs, if any, and hands it over.
    pub fn stop_recording(&mut self) -> Option<RealmRecording> {
        self.recorder.take().map(|recorder| recorder.finish())
    }

    /// Whether a recording runs.
    #[must_use]
    pub const fn is_recording(&self) -> bool {
        self.recorder.is_some()
    }

    /// A realm in the state a recording starts from.
    pub(crate) fn restored(
        directory: Directory,
        relations: Relations,
        reservations: Reservations,
        bazaar: Bazaar,
        now: Tick,
    ) -> Self {
        Self {
            directory,
            relations,
            reservations,
            bazaar,
            stats: RealmStats::default(),
            now,
            recorder: None,
        }
    }
}

/// The message of a panic: its `&str` or `String` payload.
fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "a panic without a message".to_owned()
    }
}

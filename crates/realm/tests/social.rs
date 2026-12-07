//! Chat across channels and friends (task 8.3; `docs/spec/chat/chat.md`, `docs/spec/social/friends.md`): whispers
//! checked before the echo, shouts filtered per receiver, relations loaded at the first entry, friend requests,
//! deletion, blacklist and friend chat, and their text in recordings.

use ids::{ChannelId, CharacterId, Class, FamilyId, Gender, MapId};
use realm::{
    ChatAnswer, ChatRequest, FriendNotice, FriendsAnswer, FriendsRequest, LoadedRelation, Presence, Profile, Realm,
    RealmAnswer, RealmInbound, RealmOutbound, RealmRecording, RealmRequest, RealmWrite, RelationChange, RelationType,
    ShoutKind, ShoutScope, Tick, WhisperRefusal,
};

const WHISPER_BLOCKED: u32 = 1 << 3;
const FRIEND_REQUEST_BLOCKED: u32 = 1 << 1;
const HERO_CHAT_BLOCKED: u32 = 1 << 9;

fn c(id: u64) -> CharacterId {
    CharacterId::new(id)
}

fn profile(name: &str, channel: u8, options: u32, family: Option<u64>) -> Box<Profile> {
    Box::new(Profile {
        name: name.into(),
        channel: ChannelId::new(channel),
        map: MapId::new(1),
        level: 10,
        hero_level: 0,
        class: Class::Adventurer,
        gender: Gender::Male,
        options,
        muted_until: None,
        family: family.map(FamilyId::new),
    })
}

fn ask(realm: &mut Realm, shard: u16, request: RealmRequest) -> Vec<RealmOutbound> {
    realm.handle(RealmInbound::Request { shard, request }, Tick(1))
}

/// Enters a character and answers its load with `relations`; what the realm sent after the load.
fn enter_with(
    realm: &mut Realm,
    shard: u16,
    id: u64,
    name: &str,
    channel: u8,
    options: u32,
    relations: &[LoadedRelation],
) -> Vec<RealmOutbound> {
    let out = ask(
        realm,
        shard,
        RealmRequest::Presence(Presence::Entered {
            character: c(id),
            profile: profile(name, channel, options, None),
        }),
    );
    // The relations' load, then mail's (task 8.6).
    assert_eq!(
        out,
        vec![
            RealmOutbound::Load(c(id)),
            RealmOutbound::Mail(realm::MailJob::Load { character: c(id) })
        ]
    );
    realm.handle(
        RealmInbound::Loaded {
            character: c(id),
            relations: relations.into(),
        },
        Tick(1),
    )
}

fn enter(realm: &mut Realm, shard: u16, id: u64, name: &str, channel: u8, options: u32) -> Vec<RealmOutbound> {
    enter_with(realm, shard, id, name, channel, options, &[])
}

fn answers(out: &[RealmOutbound]) -> Vec<(u16, &RealmAnswer)> {
    out.iter()
        .filter_map(|out| match out {
            RealmOutbound::ToShard { shard, answer } => Some((*shard, answer)),
            _ => None,
        })
        .collect()
}

fn writes(out: &[RealmOutbound]) -> Vec<&RealmWrite> {
    out.iter()
        .filter_map(|out| match out {
            RealmOutbound::Persist(write) => Some(write),
            _ => None,
        })
        .collect()
}

fn whisper(realm: &mut Realm, from: u64, gm: bool, to: &str) -> Vec<RealmOutbound> {
    ask(
        realm,
        0,
        RealmRequest::Chat(ChatRequest::Whisper {
            from: c(from),
            gm,
            to: to.into(),
            text: "hi".into(),
        }),
    )
}

fn friends(realm: &mut Realm, request: FriendsRequest) -> Vec<RealmOutbound> {
    ask(realm, 0, RealmRequest::Friends(request))
}

fn blacklisted(by: u64, name: &str) -> LoadedRelation {
    LoadedRelation {
        related: c(by),
        relation: RelationType::Blacklisted,
        name: name.into(),
    }
}

/// An empty character's lists are pushed at its first entry all the same (D162: `finit` and `blinit` always).
#[test]
fn the_lists_come_at_the_first_entry_even_empty() {
    let mut realm = Realm::new();
    let out = enter(&mut realm, 0, 1, "Ada", 1, 0);
    assert_eq!(
        answers(&out),
        vec![(
            0,
            &RealmAnswer::Friends(FriendsAnswer::Lists {
                character: c(1),
                friends: Box::new([]),
                blacklist: Box::new([]),
            })
        )]
    );
    // A second entry (another channel) has them already: no load, the lists at once, no online status again.
    let again = ask(
        &mut realm,
        1,
        RealmRequest::Presence(Presence::Entered {
            character: c(1),
            profile: profile("Ada", 2, 0, None),
        }),
    );
    assert_eq!(answers(&again).len(), 1);
    assert!(!again.iter().any(|out| matches!(out, RealmOutbound::Load(_))));
}

/// A whisper is refused, without an echo, when the receiver is offline, blocks whispers or blacklists the sender; a
/// game master passes both checks; a whisper across channels names the other channel on both sides.
#[test]
fn a_whisper_is_checked_before_its_echo() {
    let mut realm = Realm::new();
    enter(&mut realm, 0, 1, "Ada", 1, 0);
    enter(&mut realm, 1, 2, "Bo", 2, WHISPER_BLOCKED);
    enter_with(&mut realm, 0, 3, "Cy", 1, 0, &[blacklisted(1, "Ada")]);
    let refused = |why| vec![(0, RealmAnswer::Chat(ChatAnswer::WhisperRefused { sender: c(1), why }))];
    let owned = |out: Vec<RealmOutbound>| -> Vec<(u16, RealmAnswer)> {
        answers(&out).into_iter().map(|(s, a)| (s, a.clone())).collect()
    };
    assert_eq!(
        owned(whisper(&mut realm, 1, false, "nobody")),
        refused(WhisperRefusal::Offline)
    );
    assert_eq!(
        owned(whisper(&mut realm, 1, false, "BO")),
        refused(WhisperRefusal::Blocked)
    );
    assert_eq!(
        owned(whisper(&mut realm, 1, false, "cy")),
        refused(WhisperRefusal::Blacklisted)
    );
    assert!(whisper(&mut realm, 1, false, "ada").is_empty(), "to oneself: dropped");
    // A game master passes; Bo is on channel 2.
    let out = owned(whisper(&mut realm, 1, true, "bo"));
    assert_eq!(
        out,
        vec![
            (
                0,
                RealmAnswer::Chat(ChatAnswer::WhisperSent {
                    sender: c(1),
                    to: "Bo".into(),
                    channel: Some(ChannelId::new(2)),
                    text: "hi".into(),
                })
            ),
            (
                1,
                RealmAnswer::Chat(ChatAnswer::Whisper {
                    receiver: c(2),
                    from: c(1),
                    name: "Ada".into(),
                    gm: true,
                    channel: Some(ChannelId::new(1)),
                    text: "hi".into(),
                })
            ),
        ]
    );
    // Same channel: no channel on either side.
    let out = owned(whisper(&mut realm, 3, false, "Ada"));
    assert!(matches!(
        &out[1].1,
        RealmAnswer::Chat(ChatAnswer::Whisper { channel: None, .. })
    ));
}

/// A speaker skips who blocks speakers and who blacklists the sender; hero chat skips only the first; a channel's
/// scope keeps to it.
#[test]
fn shouts_skip_who_does_not_take_them() {
    let mut realm = Realm::new();
    enter(&mut realm, 0, 1, "Ada", 1, 0);
    enter(&mut realm, 1, 2, "Bo", 2, HERO_CHAT_BLOCKED);
    enter_with(&mut realm, 0, 3, "Cy", 1, 0, &[blacklisted(1, "Ada")]);
    enter(&mut realm, 1, 4, "Di", 2, 0);
    let shout = |realm: &mut Realm, kind: ShoutKind, scope| {
        let out = ask(
            realm,
            0,
            RealmRequest::Chat(ChatRequest::Shout {
                from: c(1),
                kind,
                scope,
                text: "hello".into(),
            }),
        );
        answers(&out)
            .into_iter()
            .map(|(shard, answer)| match answer {
                RealmAnswer::Chat(ChatAnswer::Shout { receivers, .. }) => (shard, receivers.to_vec()),
                other => panic!("{other:?}"),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        shout(&mut realm, ShoutKind::Speaker, ShoutScope::Realm),
        vec![(0, vec![c(1)]), (1, vec![c(4)])]
    );
    assert_eq!(
        shout(&mut realm, ShoutKind::Hero, ShoutScope::Realm),
        vec![(0, vec![c(1), c(3)]), (1, vec![c(4)])]
    );
    assert_eq!(
        shout(&mut realm, ShoutKind::Speaker, ShoutScope::Channel(ChannelId::new(2))),
        vec![(1, vec![c(4)])]
    );
}

/// An invitation and its acceptance: both rows written in one write, both told and both lists pushed; refusing
/// tells the inviter; the checks refuse a full list, a blacklist either way, friend requests blocked.
#[test]
fn a_friendship_is_made_whole_and_checked_both_ways() {
    let mut realm = Realm::new();
    enter(&mut realm, 0, 1, "Ada", 1, 0);
    enter(&mut realm, 1, 2, "Bo", 2, 0);
    let out = friends(
        &mut realm,
        FriendsRequest::Invite {
            from: c(1),
            to: c(2),
            max_friends: 50,
        },
    );
    assert_eq!(
        answers(&out),
        vec![(
            1,
            &RealmAnswer::Friends(FriendsAnswer::Invited {
                invitee: c(2),
                inviter: c(1),
                name: "Ada".into(),
            })
        )]
    );
    let out = friends(
        &mut realm,
        FriendsRequest::Answer {
            inviter: c(1),
            invitee: c(2),
            accept: true,
            max_friends: 50,
        },
    );
    let rows = |relation| {
        RealmWrite::Relations(Box::new([
            RelationChange {
                character: c(1),
                related: c(2),
                relation,
            },
            RelationChange {
                character: c(2),
                related: c(1),
                relation,
            },
        ]))
    };
    assert_eq!(writes(&out), vec![&rows(Some(RelationType::Friend))]);
    assert_eq!(answers(&out).len(), 4, "added and the lists, to both");
    assert_eq!(realm.relations().get(c(2), c(1)), Some(RelationType::Friend));
    // Already friends.
    let out = friends(
        &mut realm,
        FriendsRequest::Invite {
            from: c(2),
            to: c(1),
            max_friends: 50,
        },
    );
    assert!(matches!(
        answers(&out)[0].1,
        RealmAnswer::Friends(FriendsAnswer::Notice {
            notice: FriendNotice::AlreadyFriend(_),
            ..
        })
    ));
    // A full list (1 here) refuses an invitation, never a refusal.
    enter(&mut realm, 0, 3, "Cy", 1, FRIEND_REQUEST_BLOCKED);
    let notice = |out: &[RealmOutbound]| match answers(out).first() {
        Some((_, RealmAnswer::Friends(FriendsAnswer::Notice { notice, .. }))) => Some(notice.clone()),
        _ => None,
    };
    let invite = |realm: &mut Realm, from, to, max| {
        friends(
            realm,
            FriendsRequest::Invite {
                from: c(from),
                to: c(to),
                max_friends: max,
            },
        )
    };
    assert_eq!(notice(&invite(&mut realm, 1, 3, 1)), Some(FriendNotice::ListFull));
    assert_eq!(
        notice(&invite(&mut realm, 1, 3, 50)),
        Some(FriendNotice::RequestBlocked)
    );
    assert_eq!(notice(&invite(&mut realm, 3, 1, 1)), Some(FriendNotice::TargetListFull));
    let out = friends(
        &mut realm,
        FriendsRequest::Answer {
            inviter: c(3),
            invitee: c(1),
            accept: false,
            max_friends: 1,
        },
    );
    assert_eq!(
        notice(&out),
        Some(FriendNotice::Refused),
        "a refusal with a full list goes through"
    );
    // Blacklists, both ways.
    enter_with(&mut realm, 0, 4, "Di", 1, 0, &[blacklisted(5, "Ed")]);
    enter(&mut realm, 0, 5, "Ed", 1, 0);
    assert_eq!(notice(&invite(&mut realm, 4, 5, 50)), Some(FriendNotice::Blocking));
    assert_eq!(notice(&invite(&mut realm, 5, 4, 50)), Some(FriendNotice::Blocked));
    // Deleting writes both rows away, offline friend too.
    ask(
        &mut realm,
        1,
        RealmRequest::Presence(Presence::Left { character: c(2) }),
    );
    let out = friends(
        &mut realm,
        FriendsRequest::Delete {
            from: c(1),
            friend: c(2),
        },
    );
    assert_eq!(writes(&out), vec![&rows(None)]);
    assert_eq!(realm.relations().get(c(2), c(1)), None);
}

/// The blacklist: an offline character the realm knows by name can be blacklisted; a friend, oneself, a family
/// member or one past the limit cannot; taking it off writes the row away. Friend chat goes to a friend online only.
#[test]
fn the_blacklist_and_friend_chat() {
    let mut realm = Realm::new();
    enter(&mut realm, 0, 1, "Ada", 1, 0);
    enter(&mut realm, 1, 2, "Bo", 2, 0);
    ask(
        &mut realm,
        1,
        RealmRequest::Presence(Presence::Left { character: c(2) }),
    );
    let block = |realm: &mut Realm, target, max| {
        friends(
            realm,
            FriendsRequest::Block {
                from: c(1),
                target: c(target),
                max_blacklist: max,
            },
        )
    };
    assert!(
        block(&mut realm, 9, 50).is_empty(),
        "a character never seen: no name, nothing"
    );
    assert!(block(&mut realm, 1, 50).is_empty(), "oneself");
    let out = block(&mut realm, 2, 0);
    assert!(matches!(
        answers(&out)[0].1,
        RealmAnswer::Friends(FriendsAnswer::Notice {
            notice: FriendNotice::BlacklistFull,
            ..
        })
    ));
    let out = block(&mut realm, 2, 50);
    assert_eq!(writes(&out).len(), 1, "Bo is offline: blacklisted all the same");
    assert!(realm.relations().blacklists(c(1), c(2)));
    let out = friends(
        &mut realm,
        FriendsRequest::Unblock {
            from: c(1),
            target: c(2),
        },
    );
    assert_eq!(writes(&out).len(), 1);
    assert!(!realm.relations().blacklists(c(1), c(2)));
    // Friend chat: not a friend; a friend offline; a friend online.
    let talk = |realm: &mut Realm, to| {
        friends(
            realm,
            FriendsRequest::Talk {
                from: c(1),
                to: c(to),
                text: "yo".into(),
            },
        )
    };
    assert!(matches!(
        answers(&talk(&mut realm, 2))[0].1,
        RealmAnswer::Friends(FriendsAnswer::Notice {
            notice: FriendNotice::NotFriend,
            ..
        })
    ));
    let friend = LoadedRelation {
        related: c(1),
        relation: RelationType::Friend,
        name: "Ada".into(),
    };
    let mut realm = Realm::new();
    enter_with(
        &mut realm,
        0,
        1,
        "Ada",
        1,
        0,
        &[LoadedRelation {
            related: c(2),
            relation: RelationType::Friend,
            name: "Bo".into(),
        }],
    );
    assert!(matches!(
        answers(&talk(&mut realm, 2))[0].1,
        RealmAnswer::Friends(FriendsAnswer::Notice {
            notice: FriendNotice::NotConnected,
            ..
        })
    ));
    // Bo comes online: Ada is told (online status), then gets Bo's line.
    let out = enter_with(&mut realm, 1, 2, "Bo", 2, 0, &[friend]);
    assert!(answers(&out).iter().any(|(shard, answer)| *shard == 0
        && matches!(answer, RealmAnswer::Friends(FriendsAnswer::Status { online: true, .. }))));
    assert_eq!(
        answers(&talk(&mut realm, 2)),
        vec![(
            1,
            &RealmAnswer::Friends(FriendsAnswer::Talk {
                to: c(2),
                from: c(1),
                text: "yo".into(),
            })
        )]
    );
    // Bo leaves: Ada is told.
    let out = ask(
        &mut realm,
        1,
        RealmRequest::Presence(Presence::Left { character: c(2) }),
    );
    assert!(matches!(
        answers(&out)[0].1,
        RealmAnswer::Friends(FriendsAnswer::Status { online: false, .. })
    ));
}

/// Every new request and answer reads back from a recording's text, and the replay does what the realm did.
#[test]
fn a_social_recording_reads_back_and_replays() {
    let mut realm = Realm::new();
    realm.start_recording();
    enter(&mut realm, 0, 1, "Ada Lo%", 1, 0);
    enter_with(&mut realm, 1, 2, "Bo", 2, 0, &[blacklisted(9, "N:ine")]);
    whisper(&mut realm, 1, false, "bo");
    whisper(&mut realm, 1, false, "nobody");
    ask(
        &mut realm,
        0,
        RealmRequest::Chat(ChatRequest::Shout {
            from: c(1),
            kind: ShoutKind::ItemSpeaker {
                vnum: 7,
                info: "e_info 0 1+2:3".into(),
            },
            scope: ShoutScope::Channel(ChannelId::new(1)),
            text: "look at %s".into(),
        }),
    );
    for request in [
        FriendsRequest::Invite {
            from: c(1),
            to: c(2),
            max_friends: 50,
        },
        FriendsRequest::Answer {
            inviter: c(1),
            invitee: c(2),
            accept: true,
            max_friends: 50,
        },
        FriendsRequest::Talk {
            from: c(2),
            to: c(1),
            text: "hey, you".into(),
        },
        FriendsRequest::Block {
            from: c(2),
            target: c(1),
            max_blacklist: 50,
        },
        FriendsRequest::Unblock {
            from: c(2),
            target: c(9),
        },
        FriendsRequest::Delete {
            from: c(2),
            friend: c(1),
        },
    ] {
        friends(&mut realm, request);
    }
    ask(
        &mut realm,
        1,
        RealmRequest::Presence(Presence::Left { character: c(2) }),
    );
    let recording = realm.stop_recording().unwrap();
    recording.replay().unwrap();
    let text = recording.to_text();
    let back = RealmRecording::from_text(&text).unwrap();
    assert_eq!(back, recording, "{text}");
    back.replay().unwrap();
    // And a recording started later keeps the loaded characters and the names.
    realm.start_recording();
    whisper(&mut realm, 1, false, "bo");
    let later = realm.stop_recording().unwrap();
    let back = RealmRecording::from_text(&later.to_text()).unwrap();
    assert_eq!(back, later);
    back.replay().unwrap();
}

fn friend(of: u64, name: &str) -> LoadedRelation {
    LoadedRelation {
        related: c(of),
        relation: RelationType::Friend,
        name: name.into(),
    }
}

fn enters_loading(realm: &mut Realm, shard: u16, id: u64, name: &str, channel: u8, options: u32) {
    let out = ask(
        realm,
        shard,
        RealmRequest::Presence(Presence::Entered {
            character: c(id),
            profile: profile(name, channel, options, None),
        }),
    );
    // The relations' load, then mail's (task 8.6).
    assert_eq!(
        out,
        vec![
            RealmOutbound::Load(c(id)),
            RealmOutbound::Mail(realm::MailJob::Load { character: c(id) })
        ]
    );
}

fn loaded(realm: &mut Realm, id: u64, relations: &[LoadedRelation]) -> Vec<RealmOutbound> {
    realm.handle(
        RealmInbound::Loaded {
            character: c(id),
            relations: relations.into(),
        },
        Tick(1),
    )
}

/// Review R1-3: a change to a character's relations made while its load is in flight is not undone by the rows read
/// (which may predate the change's write): Bo deletes Ada while Ada's load runs, and the read still names Bo.
#[test]
fn a_change_made_while_a_load_is_in_flight_outlives_the_read() {
    let mut realm = Realm::new();
    enter_with(&mut realm, 1, 2, "Bo", 2, 0, &[friend(1, "Ada")]);
    enters_loading(&mut realm, 0, 1, "Ada", 1, 0);
    assert!(realm.relations().is_loading(c(1)));
    // A takeover meanwhile asks no more relations: the same load answers it (its mail is read again: a new session's
    // parcel numbers start again, task 8.6).
    let again = ask(
        &mut realm,
        0,
        RealmRequest::Presence(Presence::Entered {
            character: c(1),
            profile: profile("Ada", 1, 0, None),
        }),
    );
    assert_eq!(
        again,
        vec![RealmOutbound::Mail(realm::MailJob::Load { character: c(1) })]
    );
    let out = friends(
        &mut realm,
        FriendsRequest::Delete {
            from: c(2),
            friend: c(1),
        },
    );
    assert_eq!(writes(&out).len(), 1, "both rows written away");
    // The read predates the write: it still holds Bo.
    let out = loaded(&mut realm, 1, &[friend(2, "Bo")]);
    assert_eq!(realm.relations().get(c(1), c(2)), None, "the deletion is replayed");
    assert!(!realm.relations().is_loading(c(1)) && realm.relations().is_loaded(c(1)));
    assert_eq!(
        answers(&out).first(),
        Some(&(
            0,
            &RealmAnswer::Friends(FriendsAnswer::Lists {
                character: c(1),
                friends: Box::new([]),
                blacklist: Box::new([]),
            })
        )),
        "Ada's lists hold no Bo"
    );
}

/// Review R1-17: while a character's load is in flight its blacklist is unknown, so what it would filter fails closed:
/// a whisper to it is refused as offline (a game master's passes), a speaker skips it, an invitation to it is dropped.
#[test]
fn a_character_whose_load_is_in_flight_fails_closed() {
    let mut realm = Realm::new();
    enter(&mut realm, 0, 1, "Ada", 1, 0);
    enters_loading(&mut realm, 1, 2, "Bo", 2, 0);
    assert_eq!(
        answers(&whisper(&mut realm, 1, false, "bo")),
        vec![(
            0,
            &RealmAnswer::Chat(ChatAnswer::WhisperRefused {
                sender: c(1),
                why: WhisperRefusal::Offline,
            })
        )]
    );
    assert_eq!(
        answers(&whisper(&mut realm, 1, true, "bo")).len(),
        2,
        "a game master's passes"
    );
    let shout = ask(
        &mut realm,
        0,
        RealmRequest::Chat(ChatRequest::Shout {
            from: c(1),
            kind: ShoutKind::Speaker,
            scope: ShoutScope::Realm,
            text: "hi".into(),
        }),
    );
    assert!(
        answers(&shout).iter().all(|(shard, _)| *shard == 0),
        "Bo is skipped: {shout:?}"
    );
    let invite = friends(
        &mut realm,
        FriendsRequest::Invite {
            from: c(1),
            to: c(2),
            max_friends: 50,
        },
    );
    assert!(invite.is_empty());
    // Read: Bo blacklists Ada.
    loaded(&mut realm, 2, &[blacklisted(1, "Ada")]);
    assert_eq!(
        answers(&whisper(&mut realm, 1, false, "bo")),
        vec![(
            0,
            &RealmAnswer::Chat(ChatAnswer::WhisperRefused {
                sender: c(1),
                why: WhisperRefusal::Blacklisted,
            })
        )]
    );
}

/// Review R1-8: a friend invitation ends when its inviter leaves the world: accepting it afterwards (or after the
/// inviter came back) makes no friendship; an answer to an invitation the realm never let through neither.
#[test]
fn an_invitation_ends_when_its_inviter_leaves() {
    let mut realm = Realm::new();
    enter(&mut realm, 0, 1, "Ada", 1, 0);
    enter(&mut realm, 1, 2, "Bo", 2, 0);
    let invite = |realm: &mut Realm| {
        friends(
            realm,
            FriendsRequest::Invite {
                from: c(1),
                to: c(2),
                max_friends: 50,
            },
        )
    };
    let accept = |realm: &mut Realm| {
        friends(
            realm,
            FriendsRequest::Answer {
                inviter: c(1),
                invitee: c(2),
                accept: true,
                max_friends: 50,
            },
        )
    };
    assert!(accept(&mut realm).is_empty(), "never invited");
    assert_eq!(answers(&invite(&mut realm)).len(), 1);
    ask(
        &mut realm,
        0,
        RealmRequest::Presence(Presence::Left { character: c(1) }),
    );
    assert!(accept(&mut realm).is_empty(), "the inviter left");
    assert_eq!(realm.relations().get(c(2), c(1)), None);
    // Back in the world (loaded already): the old invitation is gone all the same.
    ask(
        &mut realm,
        0,
        RealmRequest::Presence(Presence::Entered {
            character: c(1),
            profile: profile("Ada", 1, 0, None),
        }),
    );
    assert!(accept(&mut realm).is_empty(), "the old invitation is gone");
    // A new one goes through, once.
    invite(&mut realm);
    assert_eq!(writes(&accept(&mut realm)).len(), 1);
    assert_eq!(realm.relations().get(c(2), c(1)), Some(RelationType::Friend));
}

/// Review R1-12: the friend request block stops the requests a character receives, not the answer to its own: Cy,
/// blocking requests, invites Ada, and Ada's acceptance makes them friends.
#[test]
fn an_inviter_blocking_requests_is_still_answered() {
    let mut realm = Realm::new();
    enter(&mut realm, 0, 1, "Ada", 1, 0);
    enter(&mut realm, 0, 3, "Cy", 1, FRIEND_REQUEST_BLOCKED);
    friends(
        &mut realm,
        FriendsRequest::Invite {
            from: c(3),
            to: c(1),
            max_friends: 50,
        },
    );
    let out = friends(
        &mut realm,
        FriendsRequest::Answer {
            inviter: c(3),
            invitee: c(1),
            accept: true,
            max_friends: 50,
        },
    );
    assert_eq!(writes(&out).len(), 1, "{out:?}");
    assert_eq!(realm.relations().get(c(1), c(3)), Some(RelationType::Friend));
}

/// The loads in flight (with the changes made meanwhile) and the invitations pending are part of a recording's state.
#[test]
fn a_recording_keeps_the_loads_in_flight_and_the_invitations() {
    let mut realm = Realm::new();
    enter_with(&mut realm, 1, 2, "Bo", 2, 0, &[friend(1, "Ada")]);
    enter(&mut realm, 0, 3, "Cy", 1, 0);
    enters_loading(&mut realm, 0, 1, "Ada", 1, 0);
    friends(
        &mut realm,
        FriendsRequest::Delete {
            from: c(2),
            friend: c(1),
        },
    );
    friends(
        &mut realm,
        FriendsRequest::Invite {
            from: c(3),
            to: c(2),
            max_friends: 50,
        },
    );
    realm.start_recording();
    loaded(&mut realm, 1, &[friend(2, "Bo")]);
    friends(
        &mut realm,
        FriendsRequest::Answer {
            inviter: c(3),
            invitee: c(2),
            accept: true,
            max_friends: 50,
        },
    );
    let recording = realm.stop_recording().unwrap();
    let text = recording.to_text();
    assert!(
        text.contains("\nloading 1\npending ") && text.contains("\ninvitation 3 2\n"),
        "{text}"
    );
    let back = RealmRecording::from_text(&text).unwrap();
    assert_eq!(back, recording, "{text}");
    back.replay().unwrap();
}

/// PR #20 review: a character deletion purges cached relations in both directions, frees social list slots, and
/// pushes fresh lists to online characters whose cache held the deleted character.
#[test]
fn character_deleted_purges_cached_relations_and_refreshes_online_lists() {
    let mut realm = Realm::new();
    enter_with(&mut realm, 0, 1, "Ada", 1, 0, &[friend(2, "Bo")]);
    enter_with(&mut realm, 0, 2, "Bo", 1, 0, &[friend(1, "Ada")]);
    ask(
        &mut realm,
        0,
        RealmRequest::Presence(Presence::Left { character: c(2) }),
    );
    let out = realm.handle(RealmInbound::CharacterDeleted { character: c(2), at: 0 }, Tick(0));
    assert!(realm.relations().get(c(1), c(2)).is_none());
    assert!(realm.relations().get(c(2), c(1)).is_none());
    assert!(realm.relations().name(c(2)).is_none());
    assert!(
        answers(&out).iter().any(|(_, a)| matches!(
            a,
            RealmAnswer::Friends(FriendsAnswer::Lists {
                character,
                friends,
                blacklist,
            }) if *character == c(1) && friends.is_empty() && blacklist.is_empty()
        )),
        "Ada receives refreshed empty lists: {out:?}"
    );
    // Ada can now invite a new friend under a 1-friend limit because Bo no longer occupies the slot.
    enter(&mut realm, 0, 3, "Cy", 1, 0);
    let out = friends(
        &mut realm,
        FriendsRequest::Invite {
            from: c(1),
            to: c(3),
            max_friends: 1,
        },
    );
    assert!(
        answers(&out)
            .iter()
            .any(|(_, a)| matches!(a, RealmAnswer::Friends(FriendsAnswer::Invited { .. }))),
        "{out:?}"
    );
}

/// PR #20 review: when loading a character's relations fails after retries, the character stays unloaded
/// (fail-closed for whispers/speakers) and retries loading on its next entry instead of caching an empty list.
#[test]
fn load_failed_stays_unloaded_and_fails_closed_until_retry() {
    let mut realm = Realm::new();
    enter(&mut realm, 0, 1, "Ada", 1, 0);
    enters_loading(&mut realm, 0, 2, "Bo", 1, 0);
    let out = realm.handle(RealmInbound::LoadFailed { character: c(2) }, Tick(0));
    assert!(out.is_empty(), "{out:?}");
    assert!(!realm.relations().is_loaded(c(2)));
    assert!(!realm.relations().is_loading(c(2)));
    // Whispers to Bo remain refused (fail-closed) while Bo's relations are unloaded.
    let out = ask(
        &mut realm,
        0,
        RealmRequest::Chat(ChatRequest::Whisper {
            from: c(1),
            gm: false,
            to: "Bo".into(),
            text: "hi".into(),
        }),
    );
    assert!(
        answers(&out).iter().any(|(_, a)| matches!(
            a,
            RealmAnswer::Chat(ChatAnswer::WhisperRefused {
                why: WhisperRefusal::Offline,
                ..
            })
        )),
        "{out:?}"
    );
    // On re-entry, the realm asks to load Bo's relations again.
    ask(
        &mut realm,
        0,
        RealmRequest::Presence(Presence::Left { character: c(2) }),
    );
    let out = ask(
        &mut realm,
        0,
        RealmRequest::Presence(Presence::Entered {
            character: c(2),
            profile: profile("Bo", 1, 0, None),
        }),
    );
    assert!(
        out.iter().any(|o| matches!(o, RealmOutbound::Load(id) if *id == c(2))),
        "re-entry retries loading Bo's relations: {out:?}"
    );
}

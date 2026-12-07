//! Friends and the blacklist (`packets::friends`): the client's requests and the lists, against the reference servers'
//! layouts, and round trips.

use ids::CharacterId;
use packets::chat::ChatText;
use packets::friends::{
    Blacklist, BlacklistDelete, BlacklistEntry, BlacklistInsert, Entries, FriendDelete, FriendEntry, FriendInsert,
    FriendKind, FriendList, FriendMessage, FriendRequestKind, FriendState, FriendStatus, FriendTalk,
};
use std::borrow::Cow;

use crate::support::{Rng, channel_packet, round_trip, wire};

#[test]
fn the_client_requests() {
    let invite = channel_packet::<FriendInsert>("fins 1 42").unwrap();
    assert_eq!(
        (invite.kind, invite.character),
        (FriendRequestKind::Invite, CharacterId::new(42))
    );
    assert_eq!(
        channel_packet::<FriendInsert>("fins 2 42").unwrap().kind,
        FriendRequestKind::Accept
    );
    assert_eq!(
        channel_packet::<FriendInsert>("fins 0 42").unwrap().kind,
        FriendRequestKind::Refuse
    );
    assert!(proto::decode_line::<FriendInsert>("fins 3 42").is_err());
    assert_eq!(
        channel_packet::<FriendDelete>("fdel 9").unwrap().character,
        CharacterId::new(9)
    );
    assert_eq!(
        channel_packet::<BlacklistInsert>("blins 9").unwrap().character,
        CharacterId::new(9)
    );
    assert_eq!(
        channel_packet::<BlacklistDelete>("bldel 9").unwrap().character,
        CharacterId::new(9)
    );
    let message = channel_packet::<FriendMessage<'_>>("btk 9 hi^there").unwrap();
    assert_eq!(message.character, CharacterId::new(9));
    assert_eq!(message.message, ChatText::new("hi there"));
}

#[test]
fn the_lists_as_the_reference_servers_write_them() {
    wire!(FriendList { entries: None }, "finit", FriendList<'_>);
    wire!(Blacklist { entries: None }, "blinit", Blacklist<'_>);
    let friends = [
        FriendEntry {
            character: CharacterId::new(2),
            kind: FriendKind::Friend,
            online: true,
            name: "Bo",
        },
        FriendEntry {
            character: CharacterId::new(3),
            kind: FriendKind::Spouse,
            online: false,
            name: "Cy",
        },
    ];
    wire!(
        FriendList {
            entries: Some(Entries(Cow::Borrowed(&friends))),
        },
        "finit 2|0|1|Bo 3|5|0|Cy",
        FriendList<'_>
    );
    let blocked = [BlacklistEntry {
        character: CharacterId::new(4),
        name: "Dee",
    }];
    wire!(
        Blacklist {
            entries: Some(Entries(Cow::Borrowed(&blocked))),
        },
        "blinit 4|Dee",
        Blacklist<'_>
    );
    wire!(
        FriendStatus {
            status: FriendState {
                character: CharacterId::new(2),
                online: true,
                name: "Bo",
            },
        },
        "finfo 2.1.Bo",
        FriendStatus<'_>
    );
    wire!(
        FriendTalk {
            character: CharacterId::new(2),
            message: ChatText::new("hello you"),
        },
        "talk 2 hello you",
        FriendTalk<'_>
    );
}

#[test]
fn every_friend_packet_round_trips() {
    let mut rng = Rng::new(0x0f41_e4d5);
    let kinds = [FriendKind::Friend, FriendKind::HiddenSpouse, FriendKind::Spouse];
    let requests = [
        FriendRequestKind::Refuse,
        FriendRequestKind::Invite,
        FriendRequestKind::Accept,
    ];
    for _ in 0..200 {
        let id = CharacterId::new(rng.next() >> 1);
        round_trip!(
            FriendInsert {
                kind: requests[rng.below(3)],
                character: id,
            },
            FriendInsert
        );
        round_trip!(FriendDelete { character: id }, FriendDelete);
        round_trip!(BlacklistInsert { character: id }, BlacklistInsert);
        round_trip!(BlacklistDelete { character: id }, BlacklistDelete);
        let text = String::from_utf8({
            let n = 1 + rng.below(30);
            rng.bytes(n, b"ab c!")
        })
        .unwrap();
        let text = text.trim_start();
        if !text.is_empty() {
            round_trip!(
                FriendMessage {
                    character: id,
                    message: ChatText::new(text),
                },
                FriendMessage<'_>
            );
            round_trip!(
                FriendTalk {
                    character: id,
                    message: ChatText::new(text),
                },
                FriendTalk<'_>
            );
        }
        let names: Vec<String> = (0..rng.below(5))
            .map(|_| {
                String::from_utf8({
                    let n = 1 + rng.below(10);
                    rng.bytes(n, b"abXY09")
                })
                .unwrap()
            })
            .collect();
        let mut friends: Vec<FriendEntry<'_>> = Vec::new();
        for name in &names {
            friends.push(FriendEntry {
                character: CharacterId::new(rng.next() >> 1),
                kind: kinds[rng.below(3)],
                online: rng.below(2) == 0,
                name,
            });
        }
        let entries = (!friends.is_empty()).then_some(Entries(Cow::Borrowed(friends.as_slice())));
        round_trip!(FriendList { entries }, FriendList<'_>);
        let mut blocked: Vec<BlacklistEntry<'_>> = Vec::new();
        for name in &names {
            blocked.push(BlacklistEntry {
                character: CharacterId::new(rng.next() >> 1),
                name,
            });
        }
        let entries = (!blocked.is_empty()).then_some(Entries(Cow::Borrowed(blocked.as_slice())));
        round_trip!(Blacklist { entries }, Blacklist<'_>);
        if let Some(name) = names.first() {
            round_trip!(
                FriendStatus {
                    status: FriendState {
                        character: id,
                        online: rng.below(2) == 0,
                        name,
                    },
                },
                FriendStatus<'_>
            );
        }
    }
}

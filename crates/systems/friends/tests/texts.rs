//! The texts the friend and blacklist windows show (`docs/spec/social/friends.md`).

use game_api::realm::FriendNotice;
use system_friends::messages::{invitation, notice, status};

/// Each outcome's text as the reference servers' English texts write it; friend chat's in the middle.
#[test]
fn each_notice_has_its_text() {
    assert_eq!(
        notice(&FriendNotice::Added),
        ("Friend request accepted!".to_owned(), false)
    );
    assert_eq!(
        notice(&FriendNotice::AlreadyFriend("Bo".into())),
        ("Player Bo is already your friend!".to_owned(), false)
    );
    assert_eq!(
        notice(&FriendNotice::BlacklistAdded("Bo".into())).0,
        "Player Bo added to blacklist!"
    );
    assert_eq!(
        notice(&FriendNotice::NotConnected),
        ("User is not connected.".to_owned(), true)
    );
    assert!(notice(&FriendNotice::NotFriend).1);
    assert_eq!(invitation("Ada"), "Do you want to become friends with Ada?");
    assert_eq!(status("Ada", true), "Ada has logged in.");
    assert_eq!(status("Ada", false), "Ada has logged out.");
}

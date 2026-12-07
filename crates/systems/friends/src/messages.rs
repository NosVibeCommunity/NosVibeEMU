//! What the friend and blacklist windows tell the player, in English (the server's translations are not built).
//!
//! Source of every text: reference servers, their English game dialog texts (the key is named on each).

use game_api::realm::FriendNotice;

/// `FRIEND_DIALOG_DO_YOU_WANT_TO_ADD` (`{0}` the inviter).
#[must_use]
pub fn invitation(name: &str) -> String {
    format!("Do you want to become friends with {name}?")
}

/// `FRIEND_CHATMESSAGE_CHARACTER_LOGGED_IN` / `_LOGGED_OUT` (`{0}` the friend).
#[must_use]
pub fn status(name: &str, online: bool) -> String {
    if online {
        format!("{name} has logged in.")
    } else {
        format!("{name} has logged out.")
    }
}

/// `INFORMATION_MESSAGE_USER_NOT_CONNECTED`: friend chat to a friend offline.
pub const NOT_CONNECTED: &str = "User is not connected.";

/// `FRIEND_MESSAGE_NOT_FRIEND`.
pub const NOT_FRIEND: &str = "You are not friends!";

/// The `info` text of a notice, and whether it is a `msg 0` in the middle instead (friend chat's).
///
/// Source: reference servers, the relation handlers (`info` for the friend list and the blacklist; `msg 0` for friend
/// chat) and their texts.
#[must_use]
pub fn notice(notice: &FriendNotice) -> (String, bool) {
    let info = |text: &str| (text.to_owned(), false);
    match notice {
        // `FRIEND_INFO_FRIENDLIST_FULL`; the other's full list is the same text (the references' `FULL`).
        FriendNotice::ListFull | FriendNotice::TargetListFull => info("Your friend list is full!"),
        // `BLACKLIST_INFO_BLOCKING`.
        FriendNotice::Blocking => info("This player is on your blacklist."),
        // `BLACKLIST_INFO_BLOCKED`.
        FriendNotice::Blocked => info("You have been blocked."),
        // `FRIEND_INFO_ALREADY_FRIEND`.
        FriendNotice::AlreadyFriend(name) => (format!("Player {name} is already your friend!"), false),
        // `FRIEND_INFO_REQUEST_BLOCKED`.
        FriendNotice::RequestBlocked => info("The player is blocking friend requests."),
        // `FRIEND_INFO_ADDED`.
        FriendNotice::Added => info("Friend request accepted!"),
        // `FRIEND_INFO_REFUSED`.
        FriendNotice::Refused => info("Friend request refused."),
        // `FRIEND_INFO_DELETED`.
        FriendNotice::Deleted => info("Friend deleted!"),
        // `BLACKLIST_INFO_ADDED`.
        FriendNotice::BlacklistAdded(name) => (format!("Player {name} added to blacklist!"), false),
        // `BLACKLIST_INFO_DELETED`.
        FriendNotice::BlacklistDeleted => info("Removed the player from blacklist!"),
        // No reference text (no limit there): ours, in the friend list's words.
        FriendNotice::BlacklistFull => info("Your blacklist is full!"),
        FriendNotice::NotFriend => (NOT_FRIEND.to_owned(), true),
        FriendNotice::NotConnected => (NOT_CONNECTED.to_owned(), true),
    }
}

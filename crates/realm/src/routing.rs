//! Cross-channel routing (D154, `docs/spec/realm/coordinator.md` §4): an audience resolved with the directory into one
//! delivery per shard that has someone in it, in shard order, so each shard writes the text once per codepage of its
//! own receivers.

use crate::directory::Directory;
use crate::friends::Relations;
use crate::msg::{Deliver, RealmAudience, ShardIndex};
use ids::CharacterId;
use std::collections::BTreeMap;

/// The deliveries of `audience`, by shard in order; none for an audience nobody online is in.
#[must_use]
pub fn resolve(directory: &Directory, relations: &Relations, audience: &RealmAudience) -> Vec<(ShardIndex, Deliver)> {
    match audience {
        RealmAudience::All => directory
            .shards()
            .into_iter()
            .map(|shard| (shard, Deliver::All))
            .collect(),
        RealmAudience::AllExcept(except) => {
            let theirs = directory.get(*except).map(|entry| entry.shard);
            directory
                .shards()
                .into_iter()
                .map(|shard| {
                    if theirs == Some(shard) {
                        (shard, Deliver::AllExcept(*except))
                    } else {
                        (shard, Deliver::All)
                    }
                })
                .collect()
        }
        RealmAudience::Channel(channel) => {
            let mut shards: Vec<ShardIndex> = directory
                .iter()
                .filter(|(_, entry)| entry.profile.channel == *channel)
                .map(|(_, entry)| entry.shard)
                .collect();
            shards.sort_unstable();
            shards.dedup();
            shards
                .into_iter()
                .map(|shard| (shard, Deliver::Channel(*channel)))
                .collect()
        }
        RealmAudience::Character(character) => directory
            .get(*character)
            .map(|entry| (entry.shard, Deliver::Characters(Box::new([*character]))))
            .into_iter()
            .collect(),
        RealmAudience::Family(family) => by_shard(
            directory,
            directory
                .iter()
                .filter(|(_, entry)| entry.profile.family == Some(*family))
                .map(|(character, _)| character),
        ),
        RealmAudience::Friends(of) => by_shard(directory, relations.friends_of(*of)),
    }
}

/// The characters of `who` that are online, grouped by their shard (each group in character order).
fn by_shard(directory: &Directory, who: impl Iterator<Item = CharacterId>) -> Vec<(ShardIndex, Deliver)> {
    let mut groups: BTreeMap<ShardIndex, Vec<CharacterId>> = BTreeMap::new();
    for character in who {
        if let Some(entry) = directory.get(character) {
            groups.entry(entry.shard).or_default().push(character);
        }
    }
    groups
        .into_iter()
        .map(|(shard, mut characters)| {
            characters.sort_unstable();
            (shard, Deliver::Characters(characters.into_boxed_slice()))
        })
        .collect()
}

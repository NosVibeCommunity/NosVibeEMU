//! Helpers: players to insert, and reading packed output back into lines.

use ids::{AccountId, ChannelId, CharacterId, Class, Gender, HairColor, HairStyle};
use proto::Codepage;
use proto::channel::ChannelDecoder;
use world::{Appearance, Levels, NewPlayer, Player, Role, SessionId};

pub const CHANNEL: ChannelId = ChannelId::new(1);

/// Player `n`: character `n`, session `n`, named `P<n>`, writing in `codepage`.
pub fn player(n: u64, codepage: Codepage) -> Player {
    player_in_session(n, n, codepage)
}

/// Player `n` in session `session`.
pub fn player_in_session(n: u64, session: u64, codepage: Codepage) -> Player {
    Player::new(NewPlayer {
        character: CharacterId::new(n),
        account: AccountId::new(n),
        session: SessionId::new(session),
        role: Role::Player,
        channel: CHANNEL,
        codepage,
        name: format!("P{n}").into(),
        appearance: Appearance {
            class: Class::Adventurer,
            gender: Gender::Male,
            hair_style: HairStyle::new(0),
            hair_color: HairColor::new(0),
        },
        levels: Levels {
            level: 1,
            job: 1,
            hero: 0,
        },
        hp: 200,
        mp: 60,
        speed: 11,
        save_version: 0,
    })
}

/// The packets in packed server bytes, as text in `codepage`.
pub fn lines(bytes: &[u8], codepage: Codepage) -> Vec<String> {
    let mut decoder = ChannelDecoder::from_server(1 << 20);
    decoder.feed(bytes).unwrap();
    let mut lines = Vec::new();
    while let Some(packet) = decoder.next_packet().unwrap() {
        let mut text = String::new();
        codepage.decode_into(packet, &mut text);
        lines.push(text);
    }
    lines
}

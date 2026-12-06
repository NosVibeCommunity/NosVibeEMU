//! Helpers: players to insert, and reading packed output back into lines.

use content::{Content, ContentBuilder, Grid, MapDoc, MapFlag};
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
        items: world::items::Inventory::new(),
        progress: world::Progress::default(),
        companions: world::Companions::default(),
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

/// Content with the base maps 1 (the town), 2 (the field) and 5 (the town's twin, linked to it, drawn on its grid).
pub fn content() -> Content {
    let base = |id: u16| MapDoc {
        flags: vec![MapFlag::Base],
        ..MapDoc::new(id, u32::from(id), 1)
    };
    ContentBuilder::new(content::testing::world_doc(1, (1, 1)))
        .grid(1, Grid::from_text("...\n...\n...").unwrap())
        .grid(2, Grid::from_text("...\n...\n...").unwrap())
        .map(MapDoc {
            linked: Some(5),
            ..base(1)
        })
        .map(base(2))
        .map(MapDoc {
            client_map: Some(1),
            linked: Some(1),
            ..base(5)
        })
        .build()
        .unwrap()
}

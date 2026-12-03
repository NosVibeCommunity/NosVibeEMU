//! Between the database's types and the shard's: game crates never see `persistence` (plan, "Shards and messages").

use content::CellPos;
use persistence::{Character, CharacterSnapshot, CharacterStats, Position};
use shard::{CharacterRecord, SaveSnapshot};

/// The shard's record of a stored character, entering with save version `save_version`.
pub(crate) fn record(character: &Character, save_version: u64) -> CharacterRecord {
    let stats = &character.stats;
    CharacterRecord {
        id: character.id,
        name: character.name.as_str().into(),
        class: character.class,
        gender: character.gender,
        hair_style: character.hair_style,
        hair_color: character.hair_color,
        level: stats.level,
        job_level: stats.job_level,
        hero_level: stats.hero_level,
        hp: stats.hp,
        mp: stats.mp,
        map: stats.position.map,
        cell: CellPos {
            x: stats.position.x,
            y: stats.position.y,
        },
        save_version,
    }
}

/// The world's role of a stored role.
pub(crate) const fn role(role: persistence::Role) -> world::Role {
    match role {
        persistence::Role::Player => world::Role::Player,
        persistence::Role::Moderator => world::Role::Moderator,
        persistence::Role::TrialGameMaster => world::Role::TrialGameMaster,
        persistence::Role::GameMaster => world::Role::GameMaster,
        persistence::Role::Administrator => world::Role::Administrator,
    }
}

/// What a save writes: the character as it entered, with what the world changed since (this phase: the position).
pub(crate) fn snapshot(
    character: ids::CharacterId,
    entered: &CharacterStats,
    saved: SaveSnapshot,
) -> CharacterSnapshot {
    let mut stats = entered.clone();
    stats.position = Position {
        map: saved.map,
        x: saved.cell.x,
        y: saved.cell.y,
    };
    CharacterSnapshot { id: character, stats }
}

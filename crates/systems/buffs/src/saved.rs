//! The buffs that survive a logout (`docs/spec/combat/buffs.md` §5; plan D97): a running `saved` card is kept in the
//! character's progress with its end (`game_api::Progress::buffs`), which a save writes as its time left
//! (`characters.extra` version 3); the next entry starts each again with that time.

use crate::{Reads, apply::land_until};
use game_api::{Ctx, Effects, Entity, Event, PlayerKey, SavedBuff};

/// Writes a player's running `saved` buffs into its progress, when they differ from what it holds (then the progress
/// is marked for the next save). Allocates only when the list grows.
pub fn sync(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    if saved_of(p.effects.as_deref()).eq(p.progress().buffs.iter().copied()) {
        return;
    }
    let mut list = core::mem::take(&mut p.progress_mut().buffs);
    list.clear();
    list.extend(saved_of(p.effects.as_deref()));
    p.progress_mut().buffs = list;
}

/// The running `saved` buffs with an end, as the progress keeps them.
fn saved_of(effects: Option<&Effects>) -> impl Iterator<Item = SavedBuff> + Clone + '_ {
    effects
        .into_iter()
        .flat_map(Effects::buffs)
        .filter(|buff| buff.saved)
        .filter_map(|buff| {
            buff.ends.map(|ends| SavedBuff {
                card: buff.card,
                level: buff.level,
                ends,
            })
        })
}

/// On `EnteredWorld`: each saved buff that has time left lands again (cast by the player itself at its level), with
/// the time it had left; one whose card the content no longer has is dropped.
///
/// Source: reference server, the character load (each saved buff created again with its remaining time).
pub fn on_entered(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::EnteredWorld { player } = *event else {
        return;
    };
    let now = ctx.now();
    let Some(saved) = ctx.player(player).map(|p| p.progress().buffs.clone()) else {
        return;
    };
    if saved.is_empty() {
        return;
    }
    let holder = Entity::Player(player);
    for buff in saved.iter().filter(|buff| buff.ends > now) {
        if ctx.view::<Reads>().card(buff.card).is_none() {
            continue;
        }
        land_until(ctx, holder, buff.card, Some(holder), buff.level, Some(buff.ends));
    }
    sync(ctx, player);
}

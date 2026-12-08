//! A grouped kill (D161, `docs/spec/rewards/drops.md` §4, `experience.md` §6; `docs/spec/social/groups.md` §7): who
//! owns each drop by the owner's group's share mode, and who shares the experience. The groups are the shard's
//! social side tables (`game_api::social`), which the groups system keeps: the rewards read them, they never call it.

use crate::Reads;
use content::Lang;
use game_api::social::Sharing;
use game_api::{Ctx, MapInstanceId, Player, PlayerKey};
use ids::{ItemVnum, TextKey, TextTable};
use packets::chat::{ChatColor, ChatText, Speech};
use packets::entity::EntityRef;

/// `GROUP_CHATMESSAGE_DROP_ORDERED` (reference server, English): `{0}` the amount, `{1}` the item, `{2}` its owner.
pub const DROP_ORDERED: &str = "(Group) [{0}x {1}] for: {2}";

/// `GROUP_CHATMESSAGE_DROP_SHARED` (reference server, English): `{0}` the amount, `{1}` the item.
pub const DROP_SHARED: &str = "(Group) [{0}x {1}] for everyone";

/// Who owns a drop of `amount` × `vnum` from a kill on `instance` whose rewards are `owner`'s (its first damager on
/// the instance, else the killer: [`crate::drops::owner`]): outside a group, `owner`; in a group sharing by order,
/// the next member in turn among those standing on the instance (the turn passes; `owner` when none stands there);
/// sharing with everyone, `owner` itself (a member of the group, so every member picks it up at once). A grouped drop
/// tells every member with a yellow line.
///
/// Source: reference server, the kill bonus (per item and per gold drop: the next ordered member and
/// `GROUP_CHATMESSAGE_DROP_ORDERED`, or the killer and `GROUP_CHATMESSAGE_DROP_SHARED`); the turn over the members on
/// the kill's instance only is ours (the reference's turn reaches members on other maps: a defect, D161). Everyone's
/// owner is ours: the reference's killer may be an outsider who landed the last blow on the group's first-damaged
/// monster, so the group would be told "for everyone" and refused the pickup (review R1-5); when the killer is a
/// member, the owner is a member too and nothing changes for the group.
pub fn drop_owner(
    ctx: &mut Ctx<'_>,
    instance: MapInstanceId,
    owner: PlayerKey,
    vnum: ItemVnum,
    amount: u32,
) -> PlayerKey {
    let groups = &ctx.world().social().groups;
    let Some((id, sharing)) = groups.of(owner).and_then(|id| Some((id, groups.get(id)?.sharing))) else {
        return owner;
    };
    let world_here =
        |member: PlayerKey, world: &game_api::World| world.player(member).and_then(Player::instance) == Some(instance);
    let chosen = match sharing {
        Sharing::ByOrder => {
            // The turn reads the world, so the candidates are taken first.
            let here: Vec<PlayerKey> = ctx
                .world()
                .social()
                .groups
                .get(id)
                .map(|g| {
                    g.members
                        .iter()
                        .copied()
                        .filter(|&m| world_here(m, ctx.world()))
                        .collect()
                })
                .unwrap_or_default();
            ctx.social_mut()
                .groups
                .next_in_turn(id, |member| here.contains(&member))
                .unwrap_or(owner)
        }
        Sharing::Everyone => owner,
    };
    let item = item_name(ctx, vnum);
    let line = match sharing {
        Sharing::ByOrder => {
            let name = ctx.player(chosen).map(|p| p.name.to_string()).unwrap_or_default();
            DROP_ORDERED
                .replace("{0}", &amount.to_string())
                .replace("{1}", &item)
                .replace("{2}", &name)
        }
        Sharing::Everyone => DROP_SHARED.replace("{0}", &amount.to_string()).replace("{1}", &item),
    };
    let members = ctx
        .world()
        .social()
        .groups
        .get(id)
        .map(|g| g.members.clone())
        .unwrap_or_default();
    for member in members {
        let Some(character) = ctx.player(member).map(Player::character) else {
            continue;
        };
        ctx.send(
            member,
            &Speech {
                speaker: EntityRef::player(character).into(),
                color: ChatColor::YELLOW,
                message: ChatText::new(&line),
            },
        );
    }
    chosen
}

/// An item's name in the client's texts (`^` for every space, as a chat line holds it); empty when unknown.
fn item_name(ctx: &Ctx<'_>, vnum: ItemVnum) -> String {
    let view = ctx.view::<Reads>();
    view.item_attributes(vnum)
        .and_then(|attributes| view.text(Lang::Uk, TextKey::new(TextTable::Item, attributes.name)))
        .unwrap_or("")
        .replace(' ', "^")
}

/// The members who share a grouped kill's experience: every member of `killer`'s group standing on `instance`
/// (dead ones too: they count in the split, [`ExperienceSplit`]), in join order; `None` when the killer is in no group
/// or stands alone there.
///
/// Source: reference server, the experience generation (the group's members on the killer's map instance, their
/// count and the sum of their levels; only the living ones get experience).
#[must_use]
pub fn members_here(ctx: &Ctx<'_>, killer: PlayerKey, instance: MapInstanceId) -> Option<Vec<PlayerKey>> {
    let groups = &ctx.world().social().groups;
    let group = groups.get(groups.of(killer)?)?;
    let here: Vec<PlayerKey> = group
        .members
        .iter()
        .copied()
        .filter(|&m| ctx.player(m).and_then(Player::instance) == Some(instance))
        .collect();
    (here.len() > 1).then_some(here)
}

/// A member's part of a grouped kill's experience: `level` (or `job`) over `denominator` of its row for the members
/// on the instance, × `member level × members / sum of their levels` (`progression.toml` `[groups]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExperienceSplit {
    /// The row's level experience share.
    pub level_share: u16,
    /// The row's job experience share.
    pub job_share: u16,
    /// The shares' unit.
    pub denominator: u16,
    /// The member's level.
    pub member_level: u8,
    /// How many members stand on the instance.
    pub members: u8,
    /// The sum of their levels.
    pub sum_levels: u32,
}

impl ExperienceSplit {
    /// `value` × the level (`job: false`) or job share of this member, rounded down.
    ///
    /// Source: reference server, the group penalty (`levelPenalty` or `jobPenalty` × `memberLevel × N / ΣLevels`,
    /// applied before the low-level multiplier and floored).
    #[must_use]
    pub fn apply(&self, value: u64, job: bool) -> u64 {
        let share = if job { self.job_share } else { self.level_share };
        let numerator =
            u128::from(value) * u128::from(share) * u128::from(self.member_level) * u128::from(self.members);
        let denominator = u128::from(self.denominator.max(1)) * u128::from(self.sum_levels.max(1));
        u64::try_from(numerator / denominator).unwrap_or(u64::MAX)
    }
}

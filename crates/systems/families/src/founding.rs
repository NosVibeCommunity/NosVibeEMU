//! Founding and disbanding (`docs/spec/families/families.md` §2, §3): Mimi Mentor's `n_run 23 0|1`, `glmk`, `glrm`.

use crate::messages::{self, info};
use crate::summary::{self, family};
use crate::{Reads, run_kind};
use game_api::realm::RealmRequest;
use game_api::realm::families::{FamiliesRequest, FamilyRefusal};
use game_api::{Ctx, NpcKey, NpcRunCall, OpenWindow, PacketError, PlayerKey, WindowKind};
use ids::{CharacterId, Class};
use packets::chat::ChatText;
use packets::families::requests::{FamilyCreate, FamilyDisband};
use packets::families::window::FamilyNamePrompt;
use packets::ui::{DialogAnswer, Question};
use std::borrow::Cow;

/// The window a founding keeps open between Mimi's button and the name (`glmk`): ours, never sent to the client (no
/// `wopen` has this code).
pub const FOUNDING_WINDOW: u8 = 250;

/// The answer of the disband's question (`qna #glrm^1`).
const CONFIRMED: i64 = 1;

/// The player's character.
pub(crate) fn character(ctx: &Ctx<'_>, player: PlayerKey) -> Result<CharacterId, PacketError> {
    ctx.player(player)
        .map(game_api::Player::character)
        .ok_or(PacketError::NotNow)
}

/// The wall-clock time of the step, in microseconds.
pub(crate) fn wall(ctx: &Ctx<'_>) -> i64 {
    ctx.wall_now().0
}

/// The NPC of the window `player` has open with `code`, if it is still within reach.
pub(crate) fn window_npc(ctx: &Ctx<'_>, player: PlayerKey, code: u8) -> Option<NpcKey> {
    match ctx.player(player)?.window() {
        Some(&OpenWindow {
            window: WindowKind::Npc { code: open },
            npc: Some(npc),
            ..
        }) if open == code && ctx.npc_in_reach(player, npc).is_ok() => Some(npc),
        _ => None,
    }
}

/// Opens the window `code` at `npc` for `player`.
pub(crate) fn open_window(ctx: &mut Ctx<'_>, player: PlayerKey, npc: Option<NpcKey>, code: u8) {
    let version = ctx.view::<Reads>().version();
    if let Some(p) = ctx.player_mut(player) {
        p.open_window(OpenWindow {
            window: WindowKind::Npc { code },
            npc,
            version,
            shown: None,
        });
    }
}

/// The party `player` founds with: its members when it has exactly `[create] party_size` of them, else `None`.
fn party(ctx: &Ctx<'_>, player: PlayerKey, size: u8) -> Option<Vec<PlayerKey>> {
    let social = ctx.world().social();
    let group = social.groups.get(social.groups.of(player)?)?;
    (group.members.len() == usize::from(size)).then(|| group.members.clone())
}

/// `n_run 23 0` at Mimi Mentor: the founding's name prompt (`inbox #glmk^ 14 1 191`) for a player outside a family in
/// a party of `[create] party_size` (3); `n_run 23 1`: the disband's question to the head (`qna #glrm^1`).
///
/// Source: the client's `npctalk.dat` (Mimi Mentor: dialog 3, `n_run 23 0` and `23 1`; a party of three); reference
/// servers, the family dialog handler (the `inbox` prompt) and the disband handler (`qna #glrm^1`).
///
/// # Errors
/// [`PacketError::NotNow`] without a player or for another argument.
pub fn mimi(ctx: &mut Ctx<'_>, player: PlayerKey, call: NpcRunCall) -> Result<(), PacketError> {
    debug_assert_eq!(call.kind, run_kind::FAMILY);
    match call.arg {
        0 => {
            if family(ctx, player).is_some() {
                info(ctx, player, messages::refusal(&FamilyRefusal::InFamily));
                return Ok(());
            }
            let size = ctx.view::<Reads>().family_rules().create().party_size;
            if party(ctx, player, size).is_none() {
                info(ctx, player, messages::PARTY);
                return Ok(());
            }
            open_window(ctx, player, call.npc, FOUNDING_WINDOW);
            ctx.send(player, &FamilyNamePrompt::FOUNDING);
            Ok(())
        }
        1 => {
            ask_disband(ctx, player);
            Ok(())
        }
        _ => Err(PacketError::NotNow),
    }
}

/// The disband's question to the head; a refusal for anyone else.
pub(crate) fn ask_disband(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(rank) = family(ctx, player).map(|f| f.rank) else {
        info(ctx, player, messages::refusal(&FamilyRefusal::NoFamily));
        return;
    };
    if rank != 0 {
        info(ctx, player, messages::refusal(&FamilyRefusal::NotAllowed));
        return;
    }
    ctx.send(
        player,
        &Question {
            answer: DialogAnswer {
                header: "glrm",
                arguments: Cow::Borrowed(&[CONFIRMED]),
            },
            message: ChatText::new(messages::ASK_DISBAND),
        },
    );
}

/// Whether `name` is a family name the rule allows: `[create] name_min_chars` to `name_max_chars` characters (3 to
/// 20), each a letter, a digit, `_`, `-` or `*`.
///
/// Source: reference servers, the family creation (`^[a-zA-Z0-9_\-\*]*$`, 3 to 20 characters; research 2 §1.11).
#[must_use]
pub fn name_allowed(name: &str, min: u8, max: u8) -> bool {
    let count = name.chars().count();
    count >= usize::from(min)
        && count <= usize::from(max)
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '*'))
}

/// `glmk <name>`: the founder (with Mimi's prompt open, within her reach) founds `name` with its party. Checked here,
/// each refused with its text before anything changes: the name ([`name_allowed`]), a party of exactly `[create]
/// party_size` whose members have each chosen a profession (no adventurer) and stand within Mimi's reach, the fee
/// (`[create] fee`, 200,000). The realm checks the rest (nobody in a family or founding one, the rejoin cooldown of
/// each, the name free without case) and reserves the founding; the fee is taken when its answer comes, saved with
/// the family's rows in one write ([`crate::reserved`]). The faction is drawn here (1 angel, 2 demon).
///
/// Source: the client's `npctalk.dat` (a party of three who have chosen a profession; 200,000 gold; the applicant the
/// head, the two others deputies; a fresh Power of Protection); reference servers, the family creation (the name
/// rule; the faction `RandomNumber(1, 3)`); D163 (the fee and the family stored together).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `glmk`; [`PacketError::NotNow`] without the prompt open.
pub fn create(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: FamilyCreate<'_> = game_api::decode(line)?;
    let npc = window_npc(ctx, player, FOUNDING_WINDOW).ok_or(PacketError::NotNow)?;
    if ctx.busy(player) {
        info(ctx, player, messages::BUSY);
        return Ok(());
    }
    let view = ctx.view::<Reads>();
    let rules = view.family_rules().create();
    let name = packet.name.trim();
    if !name_allowed(name, rules.name_min_chars, rules.name_max_chars) {
        info(ctx, player, messages::BAD_NAME);
        return Ok(());
    }
    let Some(members) = party(ctx, player, rules.party_size) else {
        info(ctx, player, messages::PARTY);
        return Ok(());
    };
    let mut deputies = Vec::new();
    let mut left = Vec::new();
    for &member in core::iter::once(&player).chain(members.iter().filter(|&&m| m != player)) {
        let Some(p) = ctx.player(member) else {
            info(ctx, player, messages::PARTY);
            return Ok(());
        };
        if p.appearance.class == Class::Adventurer {
            info(ctx, player, messages::ADVENTURER);
            return Ok(());
        }
        let near = ctx.npc_in_reach(member, npc).is_ok();
        let (character, last) = (
            p.character(),
            p.progress().social().family_left_at.map(|at| at.0),
        );
        if !near {
            info(ctx, player, messages::NOT_NEAR);
            return Ok(());
        }
        if member != player {
            deputies.push(character);
        }
        left.push(last);
    }
    let gold = ctx.player(player).map_or(0, |p| p.progress().gold());
    if gold < rules.fee {
        info(ctx, player, messages::NO_GOLD);
        return Ok(());
    }
    let founder = character(ctx, player)?;
    let faction = u8::try_from(ctx.rng().below(2)).unwrap_or(0) + 1;
    let limits = summary::limits(view, None);
    let wall = wall(ctx);
    ctx.realm(RealmRequest::Families(Box::new(FamiliesRequest::Create {
        founder,
        name: name.into(),
        deputies: deputies.into_boxed_slice(),
        faction,
        fee: rules.fee,
        left: left.into_boxed_slice(),
        limits,
        wall,
    })));
    Ok(())
}

/// `glrm 1`: the head disbands the family (the realm refuses while the warehouse holds items: none may be lost with
/// it; D163); `glrm` alone (or `%Familydisband`) asks first.
///
/// Source: reference servers, the disband packet handler and event (head only; `qna #glrm^1` first); the warehouse's
/// refusal is ours (they orphan its items).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `glrm`; [`PacketError::NotNow`] without a player.
pub fn disband(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: FamilyDisband = game_api::decode(line)?;
    if packet.confirmed != Some(1) {
        ask_disband(ctx, player);
        return Ok(());
    }
    let character = character(ctx, player)?;
    let wall = wall(ctx);
    ctx.realm(RealmRequest::Families(Box::new(FamiliesRequest::Disband { character, wall })));
    Ok(())
}

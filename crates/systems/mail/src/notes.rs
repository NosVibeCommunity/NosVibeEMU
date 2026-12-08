//! Notes (`docs/spec/mail/notes.md`): `pst` to the realm, `post` back.

use crate::{Reads, messages};
use game_api::realm::{MailAnswer, MailNotice, MailRequest, NoteLimits, NoteList, NoteLook, RealmRequest, SendNote};
use game_api::{Ctx, PacketError, PlayerKey};
use ids::EquipSlot;
use packets::chat::ChatColor;
use packets::mail::{NoteText, PostAction, PostContent, PostList, PostRemoved, stamp};

/// The slots of the client's equipment list, in its order.
///
/// Source: reference servers, the equipment list of `eq`, `in` and the note (hat, armour, main weapon, secondary
/// weapon, mask, fairy, costume suit, costume hat, weapon skin, wings, mini-pet).
const LOOK_SLOTS: [EquipSlot; 11] = [
    EquipSlot::Hat,
    EquipSlot::Armor,
    EquipSlot::MainWeapon,
    EquipSlot::SecondaryWeapon,
    EquipSlot::Mask,
    EquipSlot::Fairy,
    EquipSlot::CostumeSuit,
    EquipSlot::CostumeHat,
    EquipSlot::WeaponSkin,
    EquipSlot::Wings,
    EquipSlot::MiniPet,
];

/// `text` cut to `most` characters.
#[must_use]
pub fn cut(text: &str, most: u16) -> Box<str> {
    text.chars()
        .take(usize::from(most))
        .collect::<String>()
        .into_boxed_str()
}

/// The player's look now, as a note keeps it.
fn look(ctx: &Ctx<'_>, player: PlayerKey) -> Option<NoteLook> {
    let p = ctx.player(player)?;
    let items = p.items();
    let equipment: Vec<String> = LOOK_SLOTS
        .iter()
        .map(|&slot| {
            items
                .worn_in(slot)
                .map_or_else(|| "-1".to_owned(), |item| item.vnum.get().to_string())
        })
        .collect();
    let a = p.appearance;
    Some(NoteLook {
        class: a.class.code(),
        gender: a.gender.code(),
        hair_style: a.hair_style.code(),
        hair_color: a.hair_color.code(),
        equipment: equipment.join(".").into_boxed_str(),
    })
}

/// `pst <argument> <list> <id> …`: `1` sends a note (read safely: a line without a receiver or a title is dropped, a
/// missing message is empty), `2` deletes one from a list, `3` opens one. Other arguments are dropped.
///
/// A note is cut to `[notes] title_max_chars` and `body_max_chars`; one to oneself (by name, without case) is refused
/// here; the realm checks the cooldown, then its store the receiver (offline too), its blacklist and both limits.
///
/// Source: reference servers, the note packet handler and the note create event (cut to 30 and 200, 5 s between
/// notes, the receiver looked up by name, "User not found"); D165 (the blacklist, both limits, case-insensitive self).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `pst`; [`PacketError::NotNow`] without a player.
pub fn post(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: PostAction<'_> = game_api::decode(line)?;
    let (me, name) = ctx
        .player(player)
        .map(|p| (p.character(), p.name.clone()))
        .ok_or(PacketError::NotNow)?;
    let list = NoteList::from_code(packet.list);
    let id = u64::try_from(packet.id).ok();
    let request = match packet.argument {
        1 => {
            let Some(draft) = packet.draft() else {
                return Ok(());
            };
            if draft.receiver.eq_ignore_ascii_case(&name) {
                messages::notice(ctx, me, &MailNotice::ToSelf);
                return Ok(());
            }
            let rules = *ctx.view::<Reads>().social_rules().notes();
            let Some(look) = look(ctx, player) else {
                return Ok(());
            };
            MailRequest::SendNote(Box::new(SendNote {
                from: me,
                to: draft.receiver.into(),
                title: cut(&draft.title.0, rules.title_max_chars),
                message: cut(&draft.message.0, rules.body_max_chars),
                look,
                sent_at: ctx.wall_now().0,
                cooldown_ms: rules.send_cooldown_ms,
                limits: NoteLimits {
                    max_inbox: rules.max_inbox,
                    max_outbox: rules.max_outbox,
                    block_blacklisted: rules.block_blacklisted,
                },
            }))
        }
        2 => {
            let (Some(list), Some(id)) = (list, id) else {
                return Ok(());
            };
            MailRequest::DeleteNote {
                character: me,
                list,
                id,
            }
        }
        3 => {
            let (Some(list), Some(id)) = (list, id) else {
                return Ok(());
            };
            MailRequest::OpenNote {
                character: me,
                list,
                id,
            }
        }
        _ => return Ok(()),
    };
    ctx.realm(RealmRequest::Mail(request));
    Ok(())
}

/// The realm's note answers: the lists at entry, a note arriving (with the green line to its receiver), a note
/// opened, a note deleted.
///
/// Source: reference servers, the mail packet generators and the note received message (`post 1` to both sides, the
/// receiver's green "A new note has arrived!").
pub fn answered(ctx: &mut Ctx<'_>, answer: &MailAnswer) {
    let Some(player) = ctx.world().player_by_character(answer.character()) else {
        return;
    };
    match answer {
        MailAnswer::Notes { notes, .. } => {
            for note in notes {
                send_line(ctx, player, note);
            }
        }
        MailAnswer::Note { line, .. } => {
            send_line(ctx, player, line);
            if line.list == NoteList::Inbox {
                messages::chat(ctx, player, ChatColor::GREEN, messages::NEW_NOTE);
            }
        }
        MailAnswer::Content { content, .. } => {
            ctx.send(
                player,
                &PostContent {
                    kind: 5,
                    list: content.list.code(),
                    note: content.id,
                    unknown_1: 0,
                    unknown_2: 0,
                    class: content.look.class,
                    gender: content.look.gender,
                    unknown_3: -1,
                    unknown_4: 0,
                    hair_style: content.look.hair_style,
                    hair_color: content.look.hair_color,
                    equipment: &content.look.equipment,
                    sender: &content.sender,
                    title: NoteText::new(&content.title),
                    message: NoteText::new(&content.message),
                },
            );
        }
        MailAnswer::NoteDeleted { list, id, .. } => {
            ctx.send(
                player,
                &PostRemoved {
                    kind: 2,
                    list: list.code(),
                    note: *id,
                },
            );
        }
        MailAnswer::Parcels { .. } | MailAnswer::Notice { .. } => {}
    }
}

fn send_line(ctx: &mut Ctx<'_>, player: PlayerKey, note: &game_api::realm::NoteLine) {
    ctx.send(
        player,
        &PostList {
            kind: 1,
            list: note.list.code(),
            note: note.id,
            unknown: 0,
            opened: note.opened,
            sent: stamp(note.sent_at),
            other: &note.other,
            title: NoteText::new(&note.title),
        },
    );
}

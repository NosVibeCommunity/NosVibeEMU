//! The character's options (`gop`, D158; `docs/spec/social/options.md`): presence owns them. Each option the client's
//! option window sends is stored with the client's polarity (the "blocked" options 1 to 5, the hat and the interface
//! arrive as "allowed" and are stored inverted), saved with the character, synced to the realm's directory
//! ([`Event::OptionChanged`]), confirmed in the middle of the screen and drawn again by `stat`, whose last field
//! carries them all (`world::Social::stat_bits`). The automatic revivals (6, 7) are the world's `AutoRevive`, which
//! the companions system reads; group sharing (8) is the groups system's ([`Event::GroupSharingRequested`]).

use game_api::{Audience, Ctx, Event, PacketError, PlayerKey};
use packets::chat::{ChatText, MessageKind, ScreenMessage};
use packets::world::{OptionToggle, Vitals};

/// How an option is stored from the client's `on`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Store {
    /// As sent.
    Direct,
    /// Inverted (the client sends "allowed", the server keeps "blocked").
    Inverted,
    /// The pets' automatic revival (`AutoRevive::pets`), as sent.
    PetRevive,
    /// The partners' automatic revival (`AutoRevive::partners`), as sent.
    PartnerRevive,
    /// Group sharing: the groups system's.
    GroupSharing,
}

/// One option of the window: its number, how it is stored, and the messages when its stored value is set and clear
/// (`None`: no message, for the options the reference servers' texts do not cover).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptionRule {
    /// The option's number (`gop <id>`).
    pub id: u8,
    /// How it is stored.
    pub store: Store,
    /// The message when the stored value is set.
    pub when_set: Option<&'static str>,
    /// The message when the stored value is clear.
    pub when_clear: Option<&'static str>,
}

const fn rule(id: u8, store: Store, when_set: &'static str, when_clear: &'static str) -> OptionRule {
    OptionRule {
        id,
        store,
        when_set: Some(when_set),
        when_clear: Some(when_clear),
    }
}

/// Every option, by number. The polarity is the client's (keep it: research O-table, D158).
///
/// Source: reference servers, the character option packet handler (each option's stored value and its message key)
/// and their English texts (`OPTIONS_SHOUTMESSAGE_*`); options 18 and 19 are one reference's, without English texts.
pub const OPTIONS: [OptionRule; 19] = [
    rule(1, Store::Inverted, "Trade requests disabled", "Trade requests enabled"),
    rule(
        2,
        Store::Inverted,
        "Friend requests disabled",
        "Friend requests enabled",
    ),
    rule(
        3,
        Store::Inverted,
        "Family requests disabled",
        "Family requests enabled",
    ),
    rule(4, Store::Inverted, "Whispers disabled", "Whispers enabled"),
    rule(5, Store::Inverted, "Group requests disabled", "Group requests enabled"),
    rule(
        6,
        Store::PetRevive,
        "After death your NosMate will be revived by Seeds of Power.",
        "After death your NosMate will return to Miniland.",
    ),
    rule(
        7,
        Store::PartnerRevive,
        "After death your partner will be revived by Seeds of Power.",
        "After death your partner will return to Miniland.",
    ),
    OptionRule {
        id: 8,
        store: Store::GroupSharing,
        when_set: None,
        when_clear: None,
    },
    rule(9, Store::Direct, "Mouse lock enabled", "Mouse lock disabled"),
    rule(10, Store::Direct, "Speakers disabled", "Speakers enabled"),
    rule(11, Store::Direct, "Quick get up enabled", "Quick get up disabled"),
    rule(12, Store::Direct, "Emotes disabled", "Emotes enabled"),
    rule(
        13,
        Store::Direct,
        "HP Regeneration info disabled",
        "HP Regeneration info enabled",
    ),
    rule(14, Store::Direct, "Blinking buffs disabled", "Blinking buffs enabled"),
    rule(
        15,
        Store::Direct,
        "Miniland invites disabled",
        "Miniland invites enabled",
    ),
    rule(16, Store::Inverted, "Hat is now hidden", "Hat is now visible"),
    rule(17, Store::Inverted, "UI disabled", "UI enabled"),
    OptionRule {
        id: 18,
        store: Store::Inverted,
        when_set: None,
        when_clear: None,
    },
    OptionRule {
        id: 19,
        store: Store::Inverted,
        when_set: None,
        when_clear: None,
    },
];

/// `gop 16`: the hat hidden (stored inverted); the look drawn again for the map.
pub const HIDE_HAT: u8 = 16;

/// The rule of option `id`.
#[must_use]
pub fn rule_of(id: u8) -> Option<&'static OptionRule> {
    OPTIONS.iter().find(|rule| rule.id == id)
}

/// What option `id` sent `on` is stored as (the value the stored bit takes).
#[must_use]
pub const fn stored(store: Store, on: bool) -> bool {
    match store {
        Store::Inverted => !on,
        Store::Direct | Store::PetRevive | Store::PartnerRevive | Store::GroupSharing => on,
    }
}

/// `gop <option> <on>`: the option stored (see the module documentation), `msg 0` with its message, `stat` with every
/// option, and for the hat the look (`eq`) to the map. Option 8 is handed to the groups system. An option the window
/// does not have is ignored.
///
/// Source: reference servers, the character option packet handler (each branch: the stored value, its message in the
/// middle, the hat's `eq` to the map; then `stat` in every case).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `gop`; [`PacketError::NotNow`] without a player.
pub fn toggle(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: OptionToggle = game_api::decode(line)?;
    let Some(rule) = rule_of(packet.option) else {
        return Ok(());
    };
    let value = stored(rule.store, packet.on);
    let p = ctx.player_mut(player).ok_or(PacketError::NotNow)?;
    match rule.store {
        Store::GroupSharing => {
            ctx.emit(Event::GroupSharingRequested {
                player,
                by_order: packet.on,
            });
            send_stat(ctx, player);
            return Ok(());
        }
        Store::PetRevive => p.progress_mut().auto_revive.pets = value,
        Store::PartnerRevive => p.progress_mut().auto_revive.partners = value,
        Store::Direct | Store::Inverted => {
            let mut social = p.progress().social();
            social.set_option(rule.id, value);
            p.progress_mut().set_social(social);
        }
    }
    ctx.emit(Event::OptionChanged { player });
    if let Some(text) = if value { rule.when_set } else { rule.when_clear } {
        ctx.send(
            player,
            &ScreenMessage {
                kind: MessageKind::Middle,
                message: ChatText::new(text),
            },
        );
    }
    send_stat(ctx, player);
    if rule.id == HIDE_HAT
        && let Some(p) = ctx.player(player)
    {
        let audience = match p.instance() {
            Some(instance) if crate::visibility::is_seen(p) => Audience::Map(instance),
            _ => Audience::Player(player),
        };
        let look = crate::look::appearance(p);
        ctx.broadcast(audience, &look);
    }
    Ok(())
}

/// `stat`: HP and MP with the sheet's maxima, and the options.
pub fn send_stat(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(p) = ctx.player(player) else {
        return;
    };
    let vitals = p.stats.sheet.vitals();
    let packet = Vitals {
        hp: p.hp,
        hp_max: u32::try_from(vitals.hp_max).unwrap_or(0),
        mp: p.mp,
        mp_max: u32::try_from(vitals.mp_max).unwrap_or(0),
        transformed: false,
        options: p.progress().social().stat_bits(p.progress().auto_revive),
    };
    ctx.send(player, &packet);
}

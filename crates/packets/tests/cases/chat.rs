//! Talking (`packets::chat`): `say` both ways, `msg`, and the `$` command line.

use ids::CharacterId;
use packets::chat::{COMMAND_PREFIX, ChatColor, ChatText, CommandLine, MessageKind, Say, ScreenMessage, Speech};
use packets::entity::EntityRef;
use proto::{DecodeErrorKind, Fields, Reader, Rest, Writer};

use crate::support::{channel_packet, wire};

#[test]
fn the_server_lines() {
    wire!(
        Speech {
            speaker: EntityRef::player(CharacterId::new(42)).into(),
            color: ChatColor::WHITE,
            message: ChatText::new("hello world"),
        },
        "say 1 42 0 hello world",
        Speech<'_>
    );
    // A shout reaches each player with the player itself as the speaker.
    wire!(
        Speech {
            speaker: EntityRef::player(CharacterId::new(7)).into(),
            color: ChatColor::YELLOW,
            message: ChatText::new("(Administrator): Server restarts soon"),
        },
        "say 1 7 10 (Administrator): Server restarts soon",
        Speech<'_>
    );
    wire!(
        ScreenMessage {
            kind: MessageKind::MiddleYellow,
            message: ChatText::new("Server restarts soon"),
        },
        "msg 2 Server restarts soon",
        ScreenMessage<'_>
    );
}

#[test]
fn say_as_the_client_sends_it() {
    let say = channel_packet::<Say<'_>>("say hello world").unwrap();
    assert_eq!(say.message.raw(), "hello world");
    // The reference server reads the text from the first character after the spaces that follow the header, and
    // keeps the rest as it is (its handler trims it).
    let spaced = channel_packet::<Say<'_>>("say   spaced  out  ").unwrap();
    assert_eq!(spaced.message.raw(), "spaced  out  ");
    // Nothing to say is no `say`.
    assert_eq!(
        channel_packet::<Say<'_>>("say"),
        Err((DecodeErrorKind::UnexpectedEnd, "Say.message"))
    );
    assert_eq!(
        channel_packet::<Say<'_>>("say   "),
        Err((DecodeErrorKind::UnexpectedEnd, "Say.message"))
    );
}

#[test]
fn a_caret_is_a_space_once_read_and_once_written() {
    let say = channel_packet::<Say<'_>>("say^a^b c^").unwrap();
    assert_eq!(say.message.raw(), "a^b c^");
    assert_eq!(say.message.chars().collect::<String>(), "a b c ");
    assert_eq!(say.message.char_count(), 6);
    let mut line = String::new();
    proto::encode_into(
        &Speech {
            speaker: EntityRef::player(CharacterId::new(1)).into(),
            color: ChatColor::WHITE,
            message: say.message,
        },
        &mut line,
    );
    assert_eq!(line, "say 1 1 0 a b c ");
}

#[test]
fn text_counts_characters_not_bytes_and_knows_blank_text() {
    assert_eq!(ChatText::new("żółw").char_count(), 4);
    assert!(ChatText::new("^ ^").is_blank());
    assert!(ChatText::new("").is_blank());
    assert!(!ChatText::new("^a").is_blank());
}

#[test]
fn a_command_line() {
    let line = "$teleport 1 79 116";
    let command = CommandLine::decode_fields(&mut Reader::channel_line(line)).unwrap();
    assert_eq!(command.name, "teleport");
    assert_eq!(command.arguments, Some(Rest("1 79 116")));
    let mut arguments = command.arguments();
    assert_eq!(arguments.token(), Ok("1"));
    assert_eq!(arguments.token(), Ok("79"));
    assert_eq!(arguments.token(), Ok("116"));
    assert!(arguments.is_at_end());

    // Arguments stay as typed (`^` included); reading them field by field splits on `^` as on a space.
    let shout = CommandLine::decode_fields(&mut Reader::channel_line("$shout^hello^world")).unwrap();
    assert_eq!(shout.name, "shout");
    assert_eq!(shout.arguments, Some(Rest("hello^world")));
    assert_eq!(shout.arguments().token(), Ok("hello"));

    let bare = CommandLine::decode_fields(&mut Reader::channel_line("$players")).unwrap();
    assert_eq!(bare.arguments, None);
    assert!(bare.arguments().is_at_end());
}

#[test]
fn what_is_not_a_command_line() {
    for line in ["$", "say $x", "teleport 1", "%teleport 1"] {
        let error = CommandLine::decode_fields(&mut Reader::channel_line(line)).map_err(|e| e.kind());
        assert_eq!(error, Err(DecodeErrorKind::WrongHeader), "{line:?}");
    }
    assert!(CommandLine::is_command("$x"));
    assert!(!CommandLine::is_command("$"));
    assert!(!CommandLine::is_command("x$"));
    assert!(!CommandLine::is_command(""));
    assert_eq!(COMMAND_PREFIX, '$');
}

#[test]
fn a_command_line_written_reads_back() {
    for command in [
        CommandLine {
            name: "teleport",
            arguments: Some(Rest("1 79 116")),
        },
        CommandLine {
            name: "players",
            arguments: None,
        },
    ] {
        let mut line = String::new();
        command.encode_fields(&mut Writer::new(&mut line));
        assert!(line.starts_with('$'));
        let back = CommandLine::decode_fields(&mut Reader::channel_line(&line)).unwrap();
        assert_eq!(back, command, "{line:?}");
    }
}

#[test]
fn every_message_kind_has_its_number() {
    for (kind, number) in [
        (MessageKind::Middle, "0"),
        (MessageKind::BottomCard, "1"),
        (MessageKind::MiddleYellow, "2"),
        (MessageKind::SmallMiddle, "3"),
        (MessageKind::BottomRed, "5"),
        (MessageKind::MiddleAndBottomCard, "6"),
    ] {
        let line = format!("msg {number} x");
        assert_eq!(proto::decode_line::<ScreenMessage<'_>>(&line).map(|m| m.kind), Ok(kind));
    }
    assert!(proto::decode_line::<ScreenMessage<'_>>("msg 4 x").is_err());
}

#[test]
fn texts_that_read_the_same_are_equal() {
    assert_eq!(ChatText::new("a^b"), ChatText::new("a b"));
    assert_ne!(ChatText::new("a^b"), ChatText::new("ab"));
    assert_ne!(ChatText::new("a "), ChatText::new("a"));
    // So a line relayed with its `^` written as spaces reads back as the same packet.
    let say = channel_packet::<Say<'_>>("say a^b").unwrap();
    let mut line = String::new();
    proto::encode_into(&say, &mut line);
    assert_eq!(line, "say a b");
    assert_eq!(channel_packet::<Say<'_>>(&line), Ok(say));
}

#[test]
fn a_guri_emote_and_a_longer_guri() {
    use packets::chat::Guri;
    let emote = channel_packet::<Guri<'_>>("guri 10 1 3 984").unwrap();
    assert_eq!(
        (emote.kind, emote.argument, emote.user, emote.data, emote.value),
        (Guri::EMOTE, Some(1), Some(3), Some(984), None)
    );
    let bar = channel_packet::<Guri<'_>>("guri 5 1 3 50 3").unwrap();
    assert_eq!((bar.kind, bar.data, bar.value.map(|v| v.0)), (5, Some(50), Some("3")));
    let bare = channel_packet::<Guri<'_>>("guri 2").unwrap();
    assert_eq!((bare.kind, bare.argument, bare.user), (2, None, None));
}

/// A line in the chat window with no speaker (`docs/spec/world/packets.md` question 9, settled): the family chat's
/// `say 1 -1 6 ...` reads and writes back; a `-1` of another kind is refused.
#[test]
fn a_line_without_a_speaker() {
    use packets::chat::SpeechSpeaker;
    wire!(
        Speech {
            speaker: SpeechSpeaker::Nobody,
            color: ChatColor::BLUE,
            message: ChatText::new("[Ada]:hello"),
        },
        "say 1 -1 6 [Ada]:hello",
        Speech<'_>
    );
    assert!(proto::decode_line::<Speech<'_>>("say 2 -1 6 x").is_err());
    let speech = proto::decode_line::<Speech<'_>>("say 1 42 0 x").unwrap();
    assert_eq!(speech.speaker.entity(), Some(EntityRef::player(CharacterId::new(42))));
    assert_eq!(SpeechSpeaker::Nobody.entity(), None);
}

#[test]
fn the_official_colours_have_their_codes() {
    for (color, code) in [
        (ChatColor::WHITE, 0),
        (ChatColor::PLAYER_SAY, 1),
        (ChatColor::BLUE, 6),
        (ChatColor::LIGHT_YELLOW, 7),
        (ChatColor::YELLOW, 10),
        (ChatColor::RED, 11),
        (ChatColor::GREEN, 12),
        (ChatColor::LIGHT_PURPLE, 13),
        (ChatColor::BLACK_PURPLE, 17),
        (ChatColor::NOSVILLE_TO_CYLLOAN, 30),
        (ChatColor::CYLLOAN_TO_NOSVILLE, 31),
    ] {
        assert_eq!(color.code(), code);
    }
}

/// `spk`, `sayitemt` and `hero` as the reference servers write and the client sends them.
#[test]
fn speak_item_speaker_and_hero_lines() {
    use packets::chat::{HeroChat, SayItem, Speak, SpeakType};
    wire!(
        Speak {
            sender: EntityRef::player(CharacterId::new(7)),
            speak_type: SpeakType::Player,
            name: "Ada",
            message: ChatText::new("hi there"),
        },
        "spk 1 7 5 Ada hi there",
        Speak<'_>
    );
    for (kind, code) in [
        (SpeakType::Normal, 0),
        (SpeakType::Family, 1),
        (SpeakType::Group, 3),
        (SpeakType::Player, 5),
        (SpeakType::TimeSpace, 7),
        (SpeakType::GameMaster, 15),
    ] {
        let line = format!("spk 1 7 {code} Ada x");
        assert_eq!(proto::decode_line::<Speak<'_>>(&line).map(|s| s.speak_type), Ok(kind));
    }
    assert!(proto::decode_line::<Speak<'_>>("spk 1 7 2 Ada x").is_err());
    wire!(
        SayItem {
            sender: EntityRef::player(CharacterId::new(7)),
            color: ChatColor::BLACK_PURPLE,
            unknown_4: 1,
            vnum: 1,
            name: "Ada",
            message: "look|at|%s!",
            info: Rest("IconInfo 1"),
        },
        "sayitemt 1 7 17 1 1 Ada look|at|%s! IconInfo 1",
        SayItem<'_>
    );
    let hero = channel_packet::<HeroChat<'_>>("hero hello^all").unwrap();
    assert_eq!(hero.message, ChatText::new("hello all"));
    assert_eq!(
        channel_packet::<HeroChat<'_>>("hero"),
        Err((DecodeErrorKind::UnexpectedEnd, "HeroChat.message"))
    );
}

/// Every new chat packet reads back as written, over seeded random values.
#[test]
fn the_new_chat_packets_round_trip() {
    use crate::support::{Rng, round_trip};
    use packets::chat::{SayItem, Speak, SpeakType, SpeechSpeaker};
    let mut rng = Rng::new(0x5eed_c4a7);
    let kinds = [
        SpeakType::Normal,
        SpeakType::Family,
        SpeakType::Group,
        SpeakType::Player,
        SpeakType::TimeSpace,
        SpeakType::GameMaster,
    ];
    for _ in 0..200 {
        let id = CharacterId::new(rng.next() >> 1);
        let name = String::from_utf8({
            let n = 1 + rng.below(12);
            rng.bytes(n, b"abcXYZ019")
        })
        .unwrap();
        let text = String::from_utf8({
            let n = 1 + rng.below(40);
            rng.bytes(n, b"ab c!?%s")
        })
        .unwrap();
        let text = text.trim_start();
        if text.is_empty() {
            continue;
        }
        round_trip!(
            Speak {
                sender: EntityRef::player(id),
                speak_type: kinds[rng.below(kinds.len())],
                name: &name,
                message: ChatText::new(text),
            },
            Speak<'_>
        );
        let speaker = if rng.below(2) == 0 {
            SpeechSpeaker::Nobody
        } else {
            SpeechSpeaker::Entity(EntityRef::player(id))
        };
        round_trip!(
            Speech {
                speaker,
                color: ChatColor::new(rng.below(60) as u8),
                message: ChatText::new(text),
            },
            Speech<'_>
        );
        let word = text.replace(' ', "|");
        round_trip!(
            SayItem {
                sender: EntityRef::player(id),
                color: ChatColor::BLACK_PURPLE,
                unknown_4: 1,
                vnum: rng.next() as u32,
                name: &name,
                message: &word,
                info: Rest("e_info 0 1 2"),
            },
            SayItem<'_>
        );
    }
}

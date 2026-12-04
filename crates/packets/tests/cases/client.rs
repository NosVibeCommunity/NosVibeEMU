//! What the client sends, as its send templates write it (client reverse engineering notes in the reference
//! repository, and the reference server's packet classes).

use ids::CharacterSlot;
use ids::{Gender, HairColor, HairStyle};
use packets::character_screen::{CreateCharacter, CreateMartialArtist, DeleteCharacter, GameStart, SelectCharacter};
use packets::handshake::{AccountLine, LAUNCHER_PASSWORD, PasswordLine, SessionLine};
use packets::login::{LauncherLogin, PasswordLogin};
use proto::channel::SessionKey;
use proto::{DecodeErrorKind, Fields, Packet, Reader, Region, Rest, decode_line};

/// A channel line after its packet number, as the server reads it.
fn channel_packet<'a, P: Packet<'a>>(line: &'a str) -> Result<P, (DecodeErrorKind, &'static str)> {
    let mut r = Reader::channel_line(line);
    assert_eq!(r.token(), Ok(P::HEADER));
    P::decode_body(&mut r).map_err(|e| (e.kind(), e.field()))
}

#[test]
fn a_password_login() {
    // `NoS0575 {int} {str} {str} NONE {str} {int} {str} 0 {str}`
    let line = "NoS0575 4380925 admin 0DEADBEEF NONE 0039A3F2 0 0.9.3.3179 0 6A7D";
    assert_eq!(
        decode_line::<PasswordLogin<'_>>(line),
        Ok(PasswordLogin {
            session_number: 4_380_925,
            name: "admin",
            password_hash: "0DEADBEEF",
            installation_id: "NONE",
            client_data: Some(Rest("0039A3F2 0 0.9.3.3179 0 6A7D")),
        })
    );
}

#[test]
fn a_launcher_login_with_and_without_the_region_in_the_version() {
    let line = "NoS0577 6132623364  0e8bd0a8-3c2a-4a8b 0039A3F2 4\u{b}0.9.3.3179 0 C1A3";
    let login = decode_line::<LauncherLogin<'_>>(line).unwrap();
    assert_eq!(login.token_hex, "6132623364");
    assert_eq!(login.installation_id, Some("0e8bd0a8-3c2a-4a8b"));
    assert_eq!(login.client_hash, Some("C1A3"));
    assert_eq!(login.region_and_version(), (Some(Region::Polish), "0.9.3.3179"));

    let older = decode_line::<LauncherLogin<'_>>("NoS0577 61 id 01 0.9.3.3100 2 C1").unwrap();
    assert_eq!(older.region_and_version(), (Some(Region::French), "0.9.3.3100"));

    let bare = decode_line::<LauncherLogin<'_>>("NoS0577 61").unwrap();
    assert_eq!(bare.installation_id, None);
    assert_eq!(bare.region_and_version(), (None, ""));
}

#[test]
fn the_channel_handshake_lines() {
    let session = SessionLine::decode_fields(&mut Reader::channel_line("123456")).unwrap();
    assert_eq!(session.key, SessionKey::new(123_456).unwrap());
    assert!(SessionLine::decode_fields(&mut Reader::channel_line("0")).is_err());

    let account = AccountLine::decode_fields(&mut Reader::channel_line("admin GF 0")).unwrap();
    assert_eq!(account.account, "admin");
    assert_eq!(account.extra, Some(Rest("GF 0")));

    let password = PasswordLine::decode_fields(&mut Reader::channel_line(LAUNCHER_PASSWORD)).unwrap();
    assert_eq!(password.password, "thisisgfmode");
    assert_eq!(password.extra, None);
}

#[test]
fn creating_deleting_and_selecting() {
    let expected = CreateCharacter {
        name: "Hero",
        slot: CharacterSlot::new(1),
        gender: Gender::Male,
        hair_style: HairStyle::B,
        hair_color: HairColor::new(5),
    };
    assert_eq!(channel_packet("Char_NEW Hero 1 0 1 5"), Ok(expected));

    // The client appends the index of the creation button pressed, 1 to 4 (council round 3; packets.md, Char_NEW_JOB).
    let brawler = channel_packet::<CreateMartialArtist<'_>>("Char_NEW_JOB Fist 3 1 0 9 2").unwrap();
    assert_eq!(brawler.slot, CharacterSlot::new(3));
    assert_eq!(brawler.gender, Gender::Female);
    assert_eq!(brawler.hair_color, HairColor::new(9));
    assert_eq!(brawler.button, 2);
    // The client always sends it.
    assert!(channel_packet::<CreateMartialArtist<'_>>("Char_NEW_JOB Fist 3 1 0 9").is_err());

    assert_eq!(
        channel_packet("Char_DEL 2 my-password"),
        Ok(DeleteCharacter {
            slot: CharacterSlot::new(2),
            password: "my-password",
        })
    );
    assert_eq!(
        channel_packet("select 0"),
        Ok(SelectCharacter {
            slot: CharacterSlot::new(0)
        })
    );
    assert_eq!(channel_packet("game_start"), Ok(GameStart));
}

#[test]
fn refused_values_name_their_field() {
    assert_eq!(
        channel_packet::<CreateCharacter<'_>>("Char_NEW Hero 1 2 1 5"),
        Err((DecodeErrorKind::InvalidValue, "CreateCharacter.gender"))
    );
    assert_eq!(
        channel_packet::<CreateCharacter<'_>>("Char_NEW Hero 1 0 256 5"),
        Err((DecodeErrorKind::InvalidNumber, "CreateCharacter.hair_style"))
    );
    assert_eq!(
        channel_packet::<CreateCharacter<'_>>("Char_NEW Hero 1 0 1"),
        Err((DecodeErrorKind::UnexpectedEnd, "CreateCharacter.hair_color"))
    );
    assert_eq!(
        channel_packet::<SelectCharacter>("select -1"),
        Err((DecodeErrorKind::InvalidNumber, "SelectCharacter.slot"))
    );
}

/// A log must not show the account password `Char_DEL` carries, nor a command line's arguments (council G3: a
/// `$fixture.apply` carries a password); other lines may be shown.
#[test]
fn only_the_lines_with_a_password_carry_a_secret() {
    assert!(packets::carries_secret("Char_DEL"));
    assert!(packets::carries_secret("$fixture.apply"));
    assert!(packets::carries_secret("$tp"));
    for header in ["select", "Char_NEW", "walk", "say", "game_start", "", "$"] {
        assert!(!packets::carries_secret(header), "{header}");
    }
}

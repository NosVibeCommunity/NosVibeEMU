//! Moving to another channel (`packets::channel`) and coming back on it (`DAC`, `packets::handshake`).

use ids::CharacterSlot;
use packets::channel::{ChannelMove, ChannelTravel, Travel};
use packets::handshake::CrossChannelLogin;
use proto::DecodeErrorKind;

use crate::support::{channel_packet, wire};

#[test]
fn the_server_lines() {
    wire!(
        ChannelMove {
            address: "127.0.0.1",
            port: 4001,
            slot: CharacterSlot::new(2),
        },
        "mz 127.0.0.1 4001 2",
        ChannelMove<'_>
    );
    wire!(
        ChannelTravel {
            mode: Travel::ToPortAlveus
        },
        "it 3",
        ChannelTravel
    );
}

#[test]
fn every_travel_mode_has_its_number() {
    for (number, mode) in [(1, Travel::ShipToAct4), (2, Travel::ToAct4), (3, Travel::ToPortAlveus)] {
        let line = format!("it {number}");
        assert_eq!(proto::decode_line::<ChannelTravel>(&line), Ok(ChannelTravel { mode }));
    }
    assert!(proto::decode_line::<ChannelTravel>("it 0").is_err());
}

#[test]
fn dac_as_the_client_sends_it() {
    // `DAC {str} {int} {int}`: the account, the slot `mz` gave, the client's region number.
    assert_eq!(
        channel_packet::<CrossChannelLogin<'_>>("DAC alice 0 0"),
        Ok(CrossChannelLogin {
            account: "alice",
            slot: CharacterSlot::new(0),
            region: Some(0),
        })
    );
    assert_eq!(
        channel_packet::<CrossChannelLogin<'_>>("DAC^alice^3^4"),
        Ok(CrossChannelLogin {
            account: "alice",
            slot: CharacterSlot::new(3),
            region: Some(4),
        })
    );
    // The reference server reads two fields; a line without the region is still the login.
    assert_eq!(
        channel_packet::<CrossChannelLogin<'_>>("DAC alice 3"),
        Ok(CrossChannelLogin {
            account: "alice",
            slot: CharacterSlot::new(3),
            region: None,
        })
    );
}

#[test]
fn dac_without_a_slot_number_is_refused() {
    assert_eq!(
        channel_packet::<CrossChannelLogin<'_>>("DAC alice x 0"),
        Err((DecodeErrorKind::InvalidNumber, "CrossChannelLogin.slot"))
    );
    assert_eq!(
        channel_packet::<CrossChannelLogin<'_>>("DAC alice 256"),
        Err((DecodeErrorKind::InvalidNumber, "CrossChannelLogin.slot"))
    );
    assert_eq!(
        channel_packet::<CrossChannelLogin<'_>>("DAC alice"),
        Err((DecodeErrorKind::UnexpectedEnd, "CrossChannelLogin.slot"))
    );
}

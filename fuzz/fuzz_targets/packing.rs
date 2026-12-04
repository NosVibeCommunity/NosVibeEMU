//! Packing round trips: any text packed by either side unpacks to itself, and unpacking arbitrary bytes never
//! panics.

#![no_main]

use libfuzzer_sys::fuzz_target;
use proto::channel::pack;

fuzz_target!(|data: &[u8]| {
    let mut unpacked = Vec::new();
    pack::unpack(data, &mut unpacked);

    for pack_side in [pack::pack_client, pack::pack_server] {
        let mut packed = Vec::new();
        pack_side(data, &mut packed);
        assert_eq!(packed.pop(), Some(pack::END));
        unpacked.clear();
        pack::unpack(&packed, &mut unpacked);
        assert_eq!(unpacked, data);
    }
});

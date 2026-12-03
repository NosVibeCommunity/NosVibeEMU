//! Byte vectors produced by the reference server's own cipher code (run in a throwaway harness outside the
//! repository): what it sends, and what it decodes from bytes our client side encrypted.

/// `(text, bytes)`: the reference server's login encrypter.
pub const LOGIN_SERVER: &[(&str, &str)] = &[
    ("failc 5", "7570787b722f4419"),
    (
        "NsTeST  0 admin 2 -99 0 -99 127.0.0.1:4005:0:1.1.NosVibe -1:-1:-1:10000.10000.1",
        "5d82637462632f2f3f2f70737c787d2f412f3c48482f3f2f3c48482f4041463d3f3d3f3d4049433f3f44493f49403d403d5d7e82657871742f3c40493c40493c4049403f3f3f3f3d403f3f3f3f3d4019",
    ),
];

/// `(code page, text, bytes)`: the reference server's channel encrypter.
pub const CHANNEL_SERVER: &[(u16, &str, &str)] = &[
    (1252, "", "ff"),
    (1252, "clist_end", "099c93968c8ba09a919bff"),
    (
        1252,
        "say bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "7e8c9e86df9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9dff",
    ),
    (
        1252,
        "say bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "7e8c9e86df9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d019dff",
    ),
    (
        1252,
        "say cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
        "7e8c9e86df9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c7e9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c309c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9c9cff",
    ),
    (
        1250,
        "info Zażółć gęślą jaźń",
        "1696919990dfa59e400c4c19df9815639346df959e600eff",
    ),
    (1252, "info € ÿ", "0896919990df7fdf00ff"),
    (1254, "info Ğİş", "0896919990df2f2201ff"),
    (1252, "info 中", "0696919990dfc0ff"),
];

/// `(session key or 0 for the handshake, packets as the reference server decodes them, bytes)`: packets our client
/// side encrypted (code page 1250), checked against the reference server's channel decrypter. Packets in one read
/// are joined by `\u{ff}`.
pub const CHANNEL_CLIENT: &[(u32, &str, &str)] = &[
    (0, "4321 1234", "98967424768f0e"),
    (2, "4322 admin", "c7c9a85247e0ddd4d8d341"),
    (
        2,
        "4323 Char_NEW Za\u{17c}\u{f3}\u{142}\u{107} 0 1 0 5",
        "c7c9a9524afed9e0cfe2f3fceac35248e7e0824e8e5bca5657565b41",
    ),
    (2, "4324 walk 10 -20 1 11", "c7c9aa5246cae0d5d6ce57836883939741"),
    (
        2,
        "4325 say aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "c7c9ab5245cee0c8c352bce0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e041",
    ),
    (2, "4326 0", "c8c9ac5641"),
    (
        2,
        "4327 select 0\u{ff}4328 game_start",
        "c7c9ad5248cedcd5dcdecdc45641c7c9ae524cdae0d4dce2cecde0cfcd41",
    ),
    (66, "4322 admin", "0305e48e831c1910140f7d"),
    (
        66,
        "4323 Char_NEW Za\u{17c}\u{f3}\u{142}\u{107} 0 1 0 5",
        "0305e58e863a151c0b1e2f3826ff8e84231cbe8aca9706929392977d",
    ),
    (66, "4324 walk 10 -20 1 11", "0305e68e82061c11120a93bfa4bfcfd37d"),
    (
        66,
        "4325 say aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "0305e78e810a1c04ff8ef81c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c7d",
    ),
    (66, "4326 0", "0405e8927d"),
    (
        66,
        "4327 select 0\u{ff}4328 game_start",
        "0305e98e840a1811181a0900927d0305ea8e88161c10181e0a091c0b097d",
    ),
    (130, "4322 admin", "08066795881f1a131714fe"),
    (
        130,
        "4323 Char_NEW Za\u{17c}\u{f3}\u{142}\u{107} 0 1 0 5",
        "080666958d41161f1025343b2d049587281f4591519c0d9998999cfe",
    ),
    (130, "4324 walk 10 -20 1 11", "08066d95890d1f1219119844a7445458fe"),
    (
        130,
        "4325 say aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "08066c9582111f0704957b1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1ffe",
    ),
    (130, "4326 0", "07066b99fe"),
    (
        130,
        "4327 select 0\u{ff}4328 game_start",
        "08066a9587111b121b210a0399fe080671958b1d1f131b25110a1f100afe",
    ),
    (194, "4322 admin", "4442a3d1c45b564f53503a"),
    (
        194,
        "4323 Char_NEW Za\u{17c}\u{f3}\u{142}\u{107} 0 1 0 5",
        "4442a2d1c97d525b4c6170776940d1c3645b81cd8dd849d5d4d5d83a",
    ),
    (194, "4324 walk 10 -20 1 11", "4442a9d1c5495b4e554dd480e38090943a"),
    (
        194,
        "4325 say aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "4442a8d1be4d5b4340d1b75b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b5b3a",
    ),
    (194, "4326 0", "4342a7d53a"),
    (
        194,
        "4327 select 0\u{ff}4328 game_start",
        "4442a6d1c34d574e575d463fd53a4442add1c7595b4f57614d465b4c463a",
    ),
    (305419896, "4322 admin", "cdcfae584de6e3daded947"),
    (
        305419896,
        "4323 Char_NEW Za\u{17c}\u{f3}\u{142}\u{107} 0 1 0 5",
        "cdcfaf585004dfe6d5e8f902f0c9584eede688549461d05c5d5c6147",
    ),
    (305419896, "4324 walk 10 -20 1 11", "cdcfb0584cd0e6dbdcd45d896e89999d47"),
    (
        305419896,
        "4325 say aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "cdcfb1584bd4e6cec958c2e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e6e647",
    ),
    (305419896, "4326 0", "cecfb25c47"),
    (
        305419896,
        "4327 select 0\u{ff}4328 game_start",
        "cdcfb3584ed4e2dbe2e4d3ca5c47cdcfb45852e0e6dae2e8d4d3e6d5d347",
    ),
];

/// The login packet the client sends, checked against the reference server's login decrypter.
pub const LOGIN_CLIENT: (&str, &str) = (
    "NoS0575 1234 admin 0DEADBEEF NONE 0039A3F2 0 0.9.3.3179 0 HASH",
    "9cbb9f02050305f20100ff06f2b1b6bdb9bcf2029695919690959594f29c9b9c95f20202ff0991ff9400f202f202fc09fcfffcff010309f202f29a919f9ad8",
);

/// Every byte but the line end, client-encrypted, as one login packet (the reference decrypter gives each back).
pub const LOGIN_CLIENT_ALL_BYTES: &str = "d2d1d0cfd6d5d4d3dad9d7dedddcdbe2e1e0dfe6e5e4e3eae9e8e7eeedecebf2f1f0eff6f5f4f3faf9f8f7fefdfcfb020100ff060504030a0908070e0d0c0b9291908f969594939a9998979e9d9c9ba2a1a09fa6a5a4a3aaa9a8a7aeadacabb2b1b0afb6b5b4b3bab9b8b7bebdbcbbc2c1c0bfc6c5c4c3cac9c8c7cecdcccb5251504f565554535a5958575e5d5c5b6261605f666564636a6968676e6d6c6b7271706f767574737a7978777e7d7c7b8281807f868584838a8988878e8d8c8b1211100f161514131a1918171e1d1c1b2221201f262524232a2928272e2d2c2b3231302f363534333a3938373e3d3c3b4241403f464544434a4948474e4d4c4bd8";

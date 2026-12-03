//! A seeded generator for the tests.

/// A small deterministic generator (xorshift64*): the same seed gives the same cases on every run.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A number in `0..n`.
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    /// `len` bytes, drawn from `alphabet` when it is not empty.
    pub fn bytes(&mut self, len: usize, alphabet: &[u8]) -> Vec<u8> {
        (0..len)
            .map(|_| {
                if alphabet.is_empty() {
                    self.next() as u8
                } else {
                    alphabet[self.below(alphabet.len())]
                }
            })
            .collect()
    }
}

/// Checks a packet against a line the reference server writes: encoding gives the line, and decoding the line gives
/// the packet. `$ty` names the packet type (with `'_` for a borrowed one).
macro_rules! wire {
    ($packet:expr, $line:expr, $ty:ty) => {{
        let packet = $packet;
        let line: &str = $line;
        let mut out = String::new();
        proto::encode_into(&packet, &mut out);
        assert_eq!(out, line, "encoding {packet:?}");
        let back: $ty = proto::decode_line(line).unwrap_or_else(|e| panic!("{line:?}: {e}"));
        assert_eq!(back, packet, "decoding {line:?}");
    }};
}

/// Encodes `$packet`, decodes it as `$ty`, and compares.
macro_rules! round_trip {
    ($packet:expr, $ty:ty) => {{
        let packet = $packet;
        let mut line = String::new();
        proto::encode_into(&packet, &mut line);
        let back: $ty = proto::decode_line(&line).unwrap_or_else(|e| panic!("{line:?}: {e}"));
        assert_eq!(back, packet, "{line:?}");
    }};
}

/// A client line (after its packet number) read as the server reads it, with `^` as a separator.
pub fn channel_packet<'a, P: proto::Packet<'a>>(line: &'a str) -> Result<P, (proto::DecodeErrorKind, &'static str)> {
    let mut r = proto::Reader::channel_line(line);
    assert_eq!(r.token(), Ok(P::HEADER));
    P::decode_body(&mut r).map_err(|e| (e.kind(), e.field()))
}

pub(crate) use {round_trip, wire};

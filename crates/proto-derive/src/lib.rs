//! The in-house `#[derive(Packet)]` macro. It will generate the encoder and decoder of each packet and
//! reject, at compile time, field gaps, optional fields that are not last, and rest-of-line strings that are not
//! last.

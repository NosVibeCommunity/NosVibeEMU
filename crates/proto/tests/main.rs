//! Tests of the wire protocol: codepages, the reader and field codecs, and both ciphers with their framing, checked
//! against byte vectors of the reference server.

#[path = "cases/channel.rs"]
mod channel;
#[path = "cases/codepage.rs"]
mod codepage;
#[path = "cases/field.rs"]
mod field;
#[path = "cases/login.rs"]
mod login;
#[path = "cases/reader.rs"]
mod reader;
#[path = "cases/support.rs"]
mod support;
#[path = "cases/vectors.rs"]
mod vectors;

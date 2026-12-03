//! Tests of the packets: exact text against the reference server's layouts, decoding of what the client sends,
//! round trips of every packet, hostile input, and the derive's behaviour.

#[path = "cases/client.rs"]
mod client;
#[path = "cases/derive.rs"]
mod derive;
#[path = "cases/hostile.rs"]
mod hostile;
#[path = "cases/round_trip.rs"]
mod round_trip;
#[path = "cases/server.rs"]
mod server;
#[path = "cases/server_lists.rs"]
mod server_lists;
#[path = "cases/support.rs"]
mod support;

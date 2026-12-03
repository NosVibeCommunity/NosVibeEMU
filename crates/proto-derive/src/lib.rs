//! The in-house `#[derive(Packet)]` macro: the encoder and decoder of every packet, from its declaration.
//!
//! Written without `syn` or `quote`: the inputs are small and regular, and the macro is on the build's critical path
//! (every crate with packets waits for it), so it reads the compiler's tokens itself and stays quick to compile.

mod expand;
mod model;
mod parse;

use proc_macro::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

/// Derives the wire codec of a packet, a sub-packet or an enum (traits of the `proto` crate).
///
/// - `#[packet(header = "clist")]` on a struct: a **packet** (`proto::Packet` and `proto::Fields`). Its fields
///   follow the header, separated by spaces, in declaration order.
/// - `#[packet(sep = '.')]` on a struct: a **sub-packet** (`proto::Field`), one field of its parent whose own
///   fields are separated by `sep` (`1.2.3`).
/// - neither on a struct: a **line** without a header (`proto::Fields` only), like the channel handshake.
/// - on a fieldless enum with `#[repr(u8)]` (or another integer) and explicit numbers: one field, written as its
///   number (`proto::Field`).
///
/// On a field, `#[packet(as = u32)]` sends the value as `u32` through `From`/`TryFrom` (typed IDs), also inside
/// `Option` and `proto::Nullable`; `#[packet(rest)]` marks a field type of your own that reads to the end.
///
/// Compile-time rules (plan §10.1), each a compile error: field order is declaration order (so no gaps or
/// duplicates); optional fields (`Option<T>`) come after every required one; a field that reads to the end
/// (`proto::Rest`, or `#[packet(rest)]`) is the last.
#[proc_macro_derive(Packet, attributes(packet))]
pub fn derive_packet(input: TokenStream) -> TokenStream {
    let checked = parse::input(input).and_then(|input| model::check(&input).map(|()| input));
    match checked {
        Ok(input) => expand::expand(&input)
            .parse()
            .unwrap_or_else(|_| compile_error("`Packet` generated invalid code", Span::call_site())),
        Err(error) => compile_error(&error.message, error.span),
    }
}

/// `compile_error!("message");`, pointing at `span`.
fn compile_error(message: &str, span: Span) -> TokenStream {
    let mut text = Literal::string(message);
    text.set_span(span);
    let mut args = Group::new(Delimiter::Parenthesis, TokenStream::from(TokenTree::Literal(text)));
    args.set_span(span);
    let mut bang = Punct::new('!', Spacing::Alone);
    bang.set_span(span);
    let mut end = Punct::new(';', Spacing::Alone);
    end.set_span(span);
    [
        TokenTree::Ident(Ident::new("compile_error", span)),
        TokenTree::Punct(bang),
        TokenTree::Group(args),
        TokenTree::Punct(end),
    ]
    .into_iter()
    .collect()
}

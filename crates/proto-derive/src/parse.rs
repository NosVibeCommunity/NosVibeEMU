//! Reads a derive input into the [`model`](crate::model), straight from the compiler's tokens.
//!
//! The grammar is small (a struct with named fields or a fieldless enum, its attributes, at most one lifetime), so a
//! hand-written reader replaces `syn` and keeps the macro quick to compile.

use proc_macro::{Delimiter, Group, Span, TokenStream, TokenTree};

use crate::model::{Attr, Body, Error, Field, Input, Variant};

type Result<T> = core::result::Result<T, Error<Span>>;

fn error<T>(span: Span, message: impl Into<String>) -> Result<T> {
    Err(Error {
        message: message.into(),
        span,
    })
}

fn is_punct(tree: Option<&TokenTree>, c: char) -> bool {
    matches!(tree, Some(TokenTree::Punct(p)) if p.as_char() == c)
}

fn is_ident(tree: Option<&TokenTree>, name: &str) -> bool {
    matches!(tree, Some(TokenTree::Ident(i)) if i.to_string() == name)
}

/// The attributes this macro reads from one `#[...]` list.
#[derive(Default)]
struct Attrs {
    header: Option<Attr<String, Span>>,
    separator: Option<Attr<char, Span>>,
    via: Option<String>,
    rest: bool,
    repr: Option<String>,
}

/// Reads the input of `#[derive(Packet)]`.
pub fn input(stream: TokenStream) -> Result<Input<Span>> {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut at = 0;
    let attrs = attributes(&tokens, &mut at)?;
    skip_visibility(&tokens, &mut at);
    let keyword = match tokens.get(at) {
        Some(TokenTree::Ident(i)) => i.to_string(),
        _ => return error(Span::call_site(), "expected `struct` or `enum`"),
    };
    at += 1;
    let (name, span) = match tokens.get(at) {
        Some(TokenTree::Ident(i)) => (i.to_string(), i.span()),
        _ => return error(Span::call_site(), "expected the type's name"),
    };
    at += 1;
    let (lifetime, unsupported_generics) = generics(&tokens, &mut at);
    if is_ident(tokens.get(at), "where") {
        return error(span, "`Packet` does not support `where` clauses");
    }
    let body = match (keyword.as_str(), tokens.get(at)) {
        ("struct", Some(TokenTree::Group(g))) if g.delimiter() == Delimiter::Brace => Body::Struct {
            fields: fields(g)?,
            unit: false,
        },
        ("struct", Some(TokenTree::Group(g))) if g.delimiter() == Delimiter::Parenthesis => Body::TupleStruct,
        ("struct", _) => Body::Struct {
            fields: Vec::new(),
            unit: true,
        },
        ("enum", Some(TokenTree::Group(g))) => Body::Enum {
            repr: attrs.repr,
            variants: variants(g)?,
        },
        _ => return error(span, "`Packet` derives only for structs and enums"),
    };
    Ok(Input {
        name,
        lifetime,
        unsupported_generics,
        header: attrs.header,
        separator: attrs.separator,
        body,
        span,
    })
}

/// Reads the `#[...]` attributes starting at `*at`.
fn attributes(tokens: &[TokenTree], at: &mut usize) -> Result<Attrs> {
    let mut attrs = Attrs::default();
    while is_punct(tokens.get(*at), '#') {
        let Some(TokenTree::Group(group)) = tokens.get(*at + 1) else {
            return error(Span::call_site(), "expected `[` after `#`");
        };
        *at += 2;
        let inner: Vec<TokenTree> = group.stream().into_iter().collect();
        match (inner.first(), inner.get(1)) {
            (Some(TokenTree::Ident(name)), Some(TokenTree::Group(args))) if name.to_string() == "packet" => {
                packet_attribute(args, &mut attrs)?;
            }
            (Some(TokenTree::Ident(name)), Some(TokenTree::Group(args))) if name.to_string() == "repr" => {
                attrs.repr = args.stream().into_iter().find_map(|t| match t {
                    TokenTree::Ident(i) => Some(i.to_string()),
                    _ => None,
                });
            }
            _ => {} // `doc`, `derive` and every other attribute belong to someone else.
        }
    }
    Ok(attrs)
}

/// Reads `packet(key = value, flag, ...)`.
fn packet_attribute(args: &Group, attrs: &mut Attrs) -> Result<()> {
    let tokens: Vec<TokenTree> = args.stream().into_iter().collect();
    for entry in tokens.split(|t| is_punct(Some(t), ',')) {
        let Some(TokenTree::Ident(key)) = entry.first() else {
            if entry.is_empty() {
                continue;
            }
            return error(
                args.span(),
                "expected `header = \"...\"`, `sep = '.'`, `as = Type` or `rest`",
            );
        };
        let span = key.span();
        let value = match entry.get(1) {
            Some(t) if is_punct(Some(t), '=') => Some(entry.get(2..).unwrap_or(&[])),
            Some(t) => return error(t.span(), "expected `=`"),
            None => None,
        };
        match (key.to_string().as_str(), value) {
            ("header", Some([TokenTree::Literal(lit)])) => {
                attrs.header = Some(Attr {
                    value: unquote(&lit.to_string(), '"', lit.span())?,
                    span: lit.span(),
                });
            }
            ("sep", Some([TokenTree::Literal(lit)])) => {
                let text = unquote(&lit.to_string(), '\'', lit.span())?;
                let mut chars = text.chars();
                let (Some(c), None) = (chars.next(), chars.next()) else {
                    return error(lit.span(), "expected one character, like `'.'`");
                };
                attrs.separator = Some(Attr {
                    value: c,
                    span: lit.span(),
                });
            }
            ("as", Some(ty)) if !ty.is_empty() => {
                attrs.via = Some(ty.iter().cloned().collect::<TokenStream>().to_string());
            }
            ("rest", None) => attrs.rest = true,
            _ => {
                return error(span, "expected `header = \"...\"`, `sep = '.'`, `as = Type` or `rest`");
            }
        }
    }
    Ok(())
}

/// The text of a plain literal quoted with `quote`, without escapes.
fn unquote(literal: &str, quote: char, span: Span) -> Result<String> {
    match literal.strip_prefix(quote).and_then(|s| s.strip_suffix(quote)) {
        Some(inner) if !inner.contains('\\') => Ok(inner.to_owned()),
        _ => error(span, format!("expected a plain {quote}...{quote} literal")),
    }
}

/// Skips `pub`, `pub(crate)` and the like.
fn skip_visibility(tokens: &[TokenTree], at: &mut usize) {
    if is_ident(tokens.get(*at), "pub") {
        *at += 1;
        if let Some(TokenTree::Group(g)) = tokens.get(*at)
            && g.delimiter() == Delimiter::Parenthesis
        {
            *at += 1;
        }
    }
}

/// Reads `<'a>`: the lifetime's name, and the span of anything else (which is not supported).
fn generics(tokens: &[TokenTree], at: &mut usize) -> (Option<String>, Option<Span>) {
    if !is_punct(tokens.get(*at), '<') {
        return (None, None);
    }
    *at += 1;
    let mut lifetime = None;
    let mut unsupported = None;
    let mut depth = 1;
    while let Some(tree) = tokens.get(*at) {
        *at += 1;
        match tree {
            TokenTree::Punct(p) if p.as_char() == '<' => depth += 1,
            TokenTree::Punct(p) if p.as_char() == '>' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            TokenTree::Punct(p) if p.as_char() == '\'' && lifetime.is_none() => {
                if let Some(TokenTree::Ident(name)) = tokens.get(*at) {
                    lifetime = Some(name.to_string());
                    *at += 1;
                }
            }
            TokenTree::Punct(p) if p.as_char() == ',' => {}
            other => {
                unsupported.get_or_insert(other.span());
            }
        }
    }
    (lifetime, unsupported)
}

/// Splits the tokens of a body on the commas outside angle brackets.
fn split_items(group: &Group) -> Vec<Vec<TokenTree>> {
    let mut items = vec![Vec::new()];
    let mut depth = 0_u32;
    for tree in group.stream() {
        match &tree {
            TokenTree::Punct(p) if p.as_char() == '<' => depth += 1,
            TokenTree::Punct(p) if p.as_char() == '>' => depth = depth.saturating_sub(1),
            TokenTree::Punct(p) if p.as_char() == ',' && depth == 0 => {
                items.push(Vec::new());
                continue;
            }
            _ => {}
        }
        if let Some(item) = items.last_mut() {
            item.push(tree);
        }
    }
    items.retain(|item| !item.is_empty());
    items
}

fn fields(group: &Group) -> Result<Vec<Field<Span>>> {
    split_items(group).iter().map(|item| field(item)).collect()
}

fn field(tokens: &[TokenTree]) -> Result<Field<Span>> {
    let mut at = 0;
    let attrs = attributes(tokens, &mut at)?;
    skip_visibility(tokens, &mut at);
    let Some(TokenTree::Ident(name)) = tokens.get(at) else {
        return error(Span::call_site(), "expected a field name");
    };
    if !is_punct(tokens.get(at + 1), ':') {
        return error(name.span(), "expected `:` after the field name");
    }
    let ty = tokens.get(at + 2..).unwrap_or(&[]);
    let (outer, inner) = type_names(ty);
    Ok(Field {
        name: name.to_string(),
        ty: ty.iter().cloned().collect::<TokenStream>().to_string(),
        outer,
        inner,
        via: attrs.via,
        rest: attrs.rest,
        span: name.span(),
    })
}

/// The last path segment of a type, and that of its first generic type argument:
/// `("Option", Some("Rest"))` for `Option<proto::Rest<'a>>`.
fn type_names(ty: &[TokenTree]) -> (String, Option<String>) {
    let mut outer = String::new();
    let mut inner = None;
    let mut depth = 0_u32;
    let mut after_quote = false;
    for tree in ty {
        match tree {
            TokenTree::Punct(p) if p.as_char() == '<' => depth += 1,
            TokenTree::Punct(p) if p.as_char() == '>' => depth = depth.saturating_sub(1),
            // Only the first type argument counts.
            TokenTree::Punct(p) if p.as_char() == ',' && depth == 1 && inner.is_some() => break,
            // The name of a lifetime (`'a`) is not a type.
            TokenTree::Ident(ident) if !after_quote => match depth {
                0 => outer = ident.to_string(),
                1 => inner = Some(ident.to_string()),
                _ => {}
            },
            _ => {}
        }
        after_quote = matches!(tree, TokenTree::Punct(p) if p.as_char() == '\'');
    }
    (outer, inner)
}

fn variants(group: &Group) -> Result<Vec<Variant<Span>>> {
    split_items(group)
        .iter()
        .map(|tokens| {
            let mut at = 0;
            attributes(tokens, &mut at)?;
            let Some(TokenTree::Ident(name)) = tokens.get(at) else {
                return error(group.span(), "expected a variant name");
            };
            let has_fields = matches!(tokens.get(at + 1), Some(TokenTree::Group(_)));
            let discriminant = is_punct(tokens.get(at + 1), '=').then(|| {
                tokens
                    .get(at + 2..)
                    .unwrap_or(&[])
                    .iter()
                    .cloned()
                    .collect::<TokenStream>()
                    .to_string()
            });
            Ok(Variant {
                name: name.to_string(),
                discriminant,
                has_fields,
                span: name.span(),
            })
        })
        .collect()
}

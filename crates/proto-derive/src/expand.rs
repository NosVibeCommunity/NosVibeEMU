//! Writes the generated impls as source text, from a checked [`model`](crate::model).

use core::fmt::Write as _;

use crate::model::{Body, Field, Input, Shape, Variant};

/// The lifetime the impls use when the type has none.
const FRESH_LIFETIME: &str = "__packet";

/// The source of every impl `input` gets.
pub fn expand<S>(input: &Input<S>) -> String {
    let lifetime = input.lifetime.as_deref().unwrap_or(FRESH_LIFETIME);
    let ty = match &input.lifetime {
        Some(l) => format!("{}<'{l}>", input.name),
        None => input.name.clone(),
    };
    let head = |trait_name: &str| format!("impl<'{lifetime}> ::proto::{trait_name}<'{lifetime}> for {ty}");
    match &input.body {
        Body::Struct { fields, unit } => {
            let separator = input.separator.as_ref().map_or(' ', |s| s.value);
            let mut out = fields_impl(&head("Fields"), &input.name, lifetime, fields, *unit, separator);
            if let Some(header) = &input.header {
                let _ = write!(
                    out,
                    "{} {{ const HEADER: &'static str = {:?}; }}",
                    head("Packet"),
                    header.value
                );
            } else if input.separator.is_some() {
                out.push_str(&sub_packet_impl(&head("Field"), lifetime, separator));
            }
            out
        }
        Body::Enum { repr, variants } => enum_impl(&head("Field"), lifetime, repr.as_deref().unwrap_or("u8"), variants),
        Body::TupleStruct => String::new(),
    }
}

fn fields_impl<S>(head: &str, name: &str, lifetime: &str, fields: &[Field<S>], unit: bool, separator: char) -> String {
    let mut encode = String::new();
    let mut decode = String::new();
    let mut optional = String::new();
    for (index, field) in fields.iter().enumerate() {
        let separate = if index == 0 {
            String::new()
        } else {
            format!("w.separator(b{separator:?});")
        };
        let f = &field.name;
        match (field.shape(), &field.via) {
            (Shape::Optional | Shape::OptionalRest, via) => {
                let write = match via {
                    Some(r) => format!("::proto::field::via::encode::<{r}, _>(value, w);"),
                    None => "::proto::Field::encode(value, w);".to_owned(),
                };
                let _ = write!(
                    optional,
                    "let ::core::option::Option::Some(value) = &self.{f} else {{ break 'optional; }}; {separate} {write}"
                );
            }
            (Shape::Nullable, Some(r)) => {
                let _ = write!(
                    encode,
                    "{separate} ::proto::field::via::encode_nullable::<{r}, _>(&self.{f}, w);"
                );
            }
            (_, Some(r)) => {
                let _ = write!(
                    encode,
                    "{separate} ::proto::field::via::encode::<{r}, _>(&self.{f}, w);"
                );
            }
            (_, None) => {
                let _ = write!(encode, "{separate} ::proto::Field::encode(&self.{f}, w);");
            }
        }
        let read = match (field.shape(), &field.via) {
            (Shape::Optional | Shape::OptionalRest, Some(r)) => format!(
                "if r.is_at_end() {{ ::core::result::Result::Ok(::core::option::Option::None) }} \
                 else {{ ::proto::field::via::decode::<{r}, _>(r).map(::core::option::Option::Some) }}"
            ),
            (Shape::Nullable, Some(r)) => format!("::proto::field::via::decode_nullable::<{r}, _>(r)"),
            (_, Some(r)) => format!("::proto::field::via::decode::<{r}, _>(r)"),
            (_, None) => format!("<{} as ::proto::Field<'{lifetime}>>::decode(r)", field.ty),
        };
        let _ = write!(
            decode,
            "let {f}: {} = {read}.map_err(|e| e.in_field({:?}))?;",
            field.ty,
            format!("{name}.{f}")
        );
    }
    if !optional.is_empty() {
        let _ = write!(encode, "'optional: {{ {optional} }}");
    }
    let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
    let construct = if unit {
        "Self".to_owned()
    } else {
        format!("Self {{ {} }}", names.join(", "))
    };
    let w = if fields.is_empty() { "_w" } else { "w" };
    let r = if fields.is_empty() { "_r" } else { "r" };
    format!(
        "{head} {{ \
            fn encode_fields(&self, {w}: &mut ::proto::Writer<'_>) {{ {encode} }} \
            fn decode_fields({r}: &mut ::proto::Reader<'{lifetime}>) \
                -> ::core::result::Result<Self, ::proto::DecodeError> {{ \
                {decode} ::core::result::Result::Ok({construct}) \
            }} \
        }}"
    )
}

fn sub_packet_impl(head: &str, lifetime: &str, separator: char) -> String {
    format!(
        "{head} {{ \
            fn encode(&self, w: &mut ::proto::Writer<'_>) {{ ::proto::Fields::encode_fields(self, w); }} \
            fn decode(r: &mut ::proto::Reader<'{lifetime}>) -> ::core::result::Result<Self, ::proto::DecodeError> {{ \
                let mut nested = ::proto::Reader::nested(r.token()?, b{separator:?}); \
                let value = <Self as ::proto::Fields<'{lifetime}>>::decode_fields(&mut nested)?; \
                nested.finish()?; \
                ::core::result::Result::Ok(value) \
            }} \
        }}"
    )
}

fn enum_impl<S>(head: &str, lifetime: &str, repr: &str, variants: &[Variant<S>]) -> String {
    let mut to_number = String::new();
    let mut from_number = String::new();
    for variant in variants {
        let (name, number) = (&variant.name, variant.discriminant.as_deref().unwrap_or("0"));
        let _ = write!(to_number, "Self::{name} => {number},");
        let _ = write!(from_number, "{number} => ::core::result::Result::Ok(Self::{name}),");
    }
    format!(
        "{head} {{ \
            fn encode(&self, w: &mut ::proto::Writer<'_>) {{ \
                let number: {repr} = match self {{ {to_number} }}; \
                ::proto::Field::encode(&number, w); \
            }} \
            fn decode(r: &mut ::proto::Reader<'{lifetime}>) -> ::core::result::Result<Self, ::proto::DecodeError> {{ \
                match <{repr} as ::proto::Field<'{lifetime}>>::decode(r)? {{ \
                    {from_number} \
                    _ => ::core::result::Result::Err(::proto::DecodeError::new(::proto::DecodeErrorKind::InvalidValue)), \
                }} \
            }} \
        }}"
    )
}

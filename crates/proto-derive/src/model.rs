//! What a `#[derive(Packet)]` input declares, and the compile-time rules it must follow.
//!
//! Pure data, no `proc_macro` types: the span type `S` is generic, so the rules are tested without a compiler
//! (`tests/main.rs` includes this file).

/// A type deriving `Packet`.
#[derive(Clone, Debug)]
pub struct Input<S> {
    /// The type's name.
    pub name: String,
    /// The type's lifetime parameter, if it has one (`a` for `<'a>`).
    pub lifetime: Option<String>,
    /// Generic parameters other than one lifetime: not supported.
    pub unsupported_generics: Option<S>,
    /// `#[packet(header = "...")]`: a packet with this header.
    pub header: Option<Attr<String, S>>,
    /// `#[packet(sep = '.')]`: a sub-packet whose fields are separated by this character, inside one field of its
    /// parent.
    pub separator: Option<Attr<char, S>>,
    /// The struct's fields or the enum's variants.
    pub body: Body<S>,
    /// Where errors about the type as a whole point.
    pub span: S,
}

/// An attribute value and where it was written.
#[derive(Clone, Debug)]
pub struct Attr<T, S> {
    /// The value.
    pub value: T,
    /// Where it was written.
    pub span: S,
}

/// The fields of a struct or the variants of an enum.
#[derive(Clone, Debug)]
pub enum Body<S> {
    /// A struct with named fields, or a unit struct (`struct X;`, no fields).
    Struct {
        /// The fields in declaration order: the order on the wire.
        fields: Vec<Field<S>>,
        /// `struct X;` rather than `struct X {}`.
        unit: bool,
    },
    /// A tuple struct: not supported.
    TupleStruct,
    /// A fieldless enum written as its number.
    Enum {
        /// The integer type of `#[repr(...)]`, if any.
        repr: Option<String>,
        /// The variants.
        variants: Vec<Variant<S>>,
    },
}

/// One field of a struct.
#[derive(Clone, Debug)]
pub struct Field<S> {
    /// The field's name.
    pub name: String,
    /// The field's type, as source text.
    pub ty: String,
    /// The last path segment of the type (`Option` for `core::option::Option<u8>`).
    pub outer: String,
    /// The last path segment of the type's first generic type argument, if any (`Rest` for `Option<Rest<'a>>`).
    pub inner: Option<String>,
    /// `#[packet(as = R)]`: the field travels as its representation `R`.
    pub via: Option<String>,
    /// `#[packet(rest)]`: the field reads to the end of its line or sub-packet.
    pub rest: bool,
    /// Where the field was declared.
    pub span: S,
}

/// How a field sits in its packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Always present.
    Required,
    /// Always present, `-1` when empty (`Nullable<T>`).
    Nullable,
    /// Present only when the line goes on (`Option<T>`).
    Optional,
    /// Reads to the end (`Rest`, or `#[packet(rest)]`).
    Rest,
    /// Reads to the end, when the line goes on (`Option<Rest>`).
    OptionalRest,
}

impl<S> Field<S> {
    /// How the field sits in its packet, from its type and attributes.
    pub fn shape(&self) -> Shape {
        match (self.outer.as_str(), self.inner.as_deref()) {
            ("Option", Some("Rest")) => Shape::OptionalRest,
            ("Option", _) if self.rest => Shape::OptionalRest,
            ("Option", _) => Shape::Optional,
            ("Rest", _) => Shape::Rest,
            _ if self.rest => Shape::Rest,
            ("Nullable", _) => Shape::Nullable,
            _ => Shape::Required,
        }
    }
}

/// One variant of an enum.
#[derive(Clone, Debug)]
pub struct Variant<S> {
    /// The variant's name.
    pub name: String,
    /// The explicit discriminant, as source text (`3`, `-1`).
    pub discriminant: Option<String>,
    /// Whether the variant has fields (not supported).
    pub has_fields: bool,
    /// Where the variant was declared.
    pub span: S,
}

/// A broken rule, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error<S> {
    /// What is wrong, for the compiler error.
    pub message: String,
    /// Where the compiler error points.
    pub span: S,
}

fn error<S: Clone>(span: &S, message: impl Into<String>) -> Error<S> {
    Error {
        message: message.into(),
        span: span.clone(),
    }
}

/// The integer types an enum may be written as.
pub const REPRS: [&str; 8] = ["u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64"];

/// Checks every compile-time rule; the first broken one is the error.
///
/// Field order is declaration order, so fields can have neither gaps nor duplicate positions.
pub fn check<S: Clone>(input: &Input<S>) -> Result<(), Error<S>> {
    if let Some(span) = &input.unsupported_generics {
        return Err(error(
            span,
            "`Packet` supports at most one lifetime parameter, and no type, const or bounded parameters",
        ));
    }
    match &input.body {
        Body::TupleStruct => Err(error(
            &input.span,
            "`Packet` needs named fields: the field names appear in decode errors",
        )),
        Body::Enum { repr, variants } => check_enum(input, repr.as_deref(), variants),
        Body::Struct { fields, .. } => {
            check_container(input)?;
            check_fields(fields)
        }
    }
}

fn check_container<S: Clone>(input: &Input<S>) -> Result<(), Error<S>> {
    if let (Some(_), Some(separator)) = (&input.header, &input.separator) {
        return Err(error(
            &separator.span,
            "a packet (`header`) is separated by spaces; `sep` is for sub-packets",
        ));
    }
    if let Some(header) = &input.header
        && (header.value.is_empty()
            || header
                .value
                .chars()
                .any(|c| c.is_whitespace() || c == '^' || c.is_control()))
    {
        return Err(error(
            &header.span,
            "a header is one non-empty word, without spaces or `^`",
        ));
    }
    if let Some(separator) = &input.separator {
        let c = separator.value;
        if !c.is_ascii_punctuation() || c == '^' {
            return Err(error(
                &separator.span,
                "a sub-packet separator is one ASCII punctuation character other than `^` (`.`, `:`, `|`, ...)",
            ));
        }
    }
    Ok(())
}

fn check_fields<S: Clone>(fields: &[Field<S>]) -> Result<(), Error<S>> {
    let mut optional_since: Option<&Field<S>> = None;
    for (index, field) in fields.iter().enumerate() {
        let shape = field.shape();
        let is_last = index + 1 == fields.len();
        if matches!(shape, Shape::Rest | Shape::OptionalRest) && !is_last {
            return Err(error(
                &field.span,
                format!(
                    "`{}` reads to the end of the line: it must be the last field",
                    field.name
                ),
            ));
        }
        if matches!(shape, Shape::Optional | Shape::OptionalRest) {
            optional_since.get_or_insert(field);
        } else if let Some(optional) = optional_since {
            return Err(error(
                &field.span,
                format!(
                    "`{}` is required but follows the optional field `{}`: optional fields come last",
                    field.name, optional.name
                ),
            ));
        }
        if field.via.is_some() && matches!(shape, Shape::Rest | Shape::OptionalRest) {
            return Err(error(
                &field.span,
                format!(
                    "`{}` reads to the end of the line and cannot travel `as` another type",
                    field.name
                ),
            ));
        }
    }
    Ok(())
}

fn check_enum<S: Clone>(input: &Input<S>, repr: Option<&str>, variants: &[Variant<S>]) -> Result<(), Error<S>> {
    if let Some(attr) = &input.header {
        return Err(error(&attr.span, "an enum is one field of a packet: it has no header"));
    }
    if let Some(attr) = &input.separator {
        return Err(error(
            &attr.span,
            "an enum is written as one number: it has no separator",
        ));
    }
    if !repr.is_some_and(|r| REPRS.contains(&r)) {
        return Err(error(
            &input.span,
            "an enum deriving `Packet` needs `#[repr(u8)]` (or another integer type): it is written as that number",
        ));
    }
    if variants.is_empty() {
        return Err(error(&input.span, "an enum deriving `Packet` needs variants"));
    }
    for variant in variants {
        if variant.has_fields {
            return Err(error(
                &variant.span,
                format!("`{}` has fields: only fieldless enums derive `Packet`", variant.name),
            ));
        }
        if variant.discriminant.is_none() {
            return Err(error(
                &variant.span,
                format!(
                    "`{}` needs an explicit number (`{} = 0`): the wire value is part of the protocol",
                    variant.name, variant.name
                ),
            ));
        }
    }
    Ok(())
}

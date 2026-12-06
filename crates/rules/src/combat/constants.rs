//! The pipeline's constants: the content's `formula.toml` (kind `Formula`, read at use; plan §8.3, D91).
//!
//! The tables, the switches and their defaults live in [`content::Formula`]; this names it for the pipeline and maps
//! an element to its row and column of the advantage matrix.

use content::Element;

/// The constants a hit reads.
pub type Constants = content::Formula;

/// An element's row and column in the advantage matrix: neutral 0, fire 1, water 2, light 3, shadow 4.
#[must_use]
pub const fn matrix_index(element: Element) -> usize {
    match element {
        Element::Neutral => 0,
        Element::Fire => 1,
        Element::Water => 2,
        Element::Light => 3,
        Element::Shadow => 4,
    }
}
